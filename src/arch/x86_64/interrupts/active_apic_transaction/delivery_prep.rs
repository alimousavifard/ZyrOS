// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-12. Prepare for live delivery without enabling it.
//!
//! The calibration phase repeats WP06-10 unchanged. The preparation
//! phase then audits, read-only, the delivery-relevant registers no
//! earlier profile observed (SVR, TPR and the non-timer LVT entries),
//! installs and removes the timer and spurious IDT gates inside the
//! APIC transaction lifetime, and re-reads the whole register set to
//! prove nothing drifted. LVTT stays masked and IF stays clear
//! throughout: no SVR write, no unmask, no STI and no EOI is
//! authorized here. Exact register values are recorded rather than
//! required, because this package measures what q35 and Limine leave
//! behind; WP06-13 may then require the recorded baseline exactly.
//! Architecturally reserved bits, an unmasked LVT entry carrying a
//! non-deliverable vector, any IRR/ISR activity or any drift reject
//! the run and the caller retains the mapping and tokens.
#[cfg(test)]
use super::pm_clock::Clock;
#[cfg(not(any(
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-user-preempt-test"
)))]
use super::{calibration, isr, timer};
#[cfg(all(
    not(test),
    not(any(
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test"
    ))
))]
use crate::arch::x86_64::pm_clock::Clock;

// SVR (0xF0), TPR (0x80), then LVT thermal, performance, LINT0,
// LINT1 and error (0x330..=0x370).
pub(crate) const OFFSETS: [usize; 7] = [0xf0, 0x80, 0x330, 0x340, 0x350, 0x360, 0x370];
const MASK: u32 = 1 << 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Audit {
    pub(crate) words: [u32; 7],
    pub(crate) unmasked_lvt: u8,
}

// SVR: vector, software enable, focus-checking disable and EOI
// broadcast suppression are the only defined bits. TPR defines only
// the low priority byte. LVT entries define vector, delivery mode,
// delivery status and mask; LINT entries also define polarity,
// remote IRR and trigger mode. Anything else is reserved and an
// implausible baseline for a delivery experiment. An unmasked entry
// is recorded, not rejected, unless its vector could never be
// delivered (below the external range); WP06-13 decides how to
// treat a recorded unmasked entry before any STI.
pub(crate) fn decode(words: [u32; 7]) -> Option<Audit> {
    let [svr, tpr, thermal, perf, lint0, lint1, error] = words;
    if svr & !0x1bff != 0 || tpr & !0xff != 0 {
        return None;
    }
    let mut unmasked_lvt = 0u8;
    for (index, entry) in [thermal, perf, lint0, lint1, error].into_iter().enumerate() {
        let lint = matches!(index, 2 | 3);
        let defined = if lint { 0x1_f7ff } else { 0x1_17ff };
        if entry & !defined != 0 {
            return None;
        }
        if entry & MASK == 0 {
            if entry & 0xff < 0x10 {
                return None;
            }
            unmasked_lvt += 1;
        }
    }
    Some(Audit {
        words,
        unmasked_lvt,
    })
}

/// Host-side ownership model for one armed delivery (ADR-034/066).
///
/// Exactly one timer entry and exactly one EOI are legal, in that
/// order, between arming and closure. A spurious entry is counted
/// and never acknowledged. Every other transition retains ownership:
/// ambiguity is never resolved by guessing.
// Exercised by the host model in this package; the guest arms it in WP06-13.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnerState {
    Idle,
    Armed,
    InService,
    Acked,
    Closed,
    Retained,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ownership {
    pub(crate) state: OwnerState,
    pub(crate) ticks: u8,
    pub(crate) eois: u8,
    pub(crate) spurious: u8,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Ownership {
    pub(crate) const fn new() -> Self {
        Self {
            state: OwnerState::Idle,
            ticks: 0,
            eois: 0,
            spurious: 0,
        }
    }

    fn retain(&mut self) -> Option<()> {
        self.state = OwnerState::Retained;
        None
    }

    pub(crate) fn arm(&mut self) -> Option<()> {
        if self.state != OwnerState::Idle {
            return self.retain();
        }
        self.state = OwnerState::Armed;
        Some(())
    }

    // The timer handler entry. A duplicate or out-of-window entry is
    // retained without a tick and without an EOI.
    pub(crate) fn entry(&mut self, vector: u8) -> Option<()> {
        if self.state != OwnerState::Armed || vector != 0x40 || self.ticks != 0 {
            return self.retain();
        }
        self.ticks = 1;
        self.state = OwnerState::InService;
        Some(())
    }

    // The spurious handler entry. Counted in any live state, never
    // acknowledged, and fatal to acceptance if it ever happens.
    pub(crate) fn spurious_entry(&mut self, vector: u8) -> Option<()> {
        if vector != 0xff
            || matches!(self.state, OwnerState::Closed | OwnerState::Retained)
            || self.spurious == u8::MAX
        {
            return self.retain();
        }
        self.spurious += 1;
        Some(())
    }

    pub(crate) fn eoi(&mut self) -> Option<()> {
        if self.state != OwnerState::InService || self.eois != 0 {
            return self.retain();
        }
        self.eois = 1;
        self.state = OwnerState::Acked;
        Some(())
    }

    // Closure requires the resolved single request: one tick, one
    // EOI and no spurious entry (ADR-066).
    pub(crate) fn close(&mut self) -> Option<()> {
        if self.state != OwnerState::Acked
            || self.ticks != 1
            || self.eois != 1
            || self.spurious != 0
        {
            return self.retain();
        }
        self.state = OwnerState::Closed;
        Some(())
    }
}

#[cfg(not(any(
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-user-preempt-test"
)))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Prep {
    calibration: calibration::Measurement,
    audit: Audit,
}

#[cfg(not(any(
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-user-preempt-test"
)))]
#[inline(never)]
pub(crate) fn probe(
    clock: Clock,
    mut pm: impl FnMut(Clock) -> u32,
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write_count: impl FnMut(u32),
    mut gates: impl FnMut() -> bool,
) -> Option<Prep> {
    // A failed calibration must not audit or touch the IDT. The
    // calibration probe has already stopped its timer and compared
    // the full baseline before returning.
    let calibration =
        calibration::probe(clock, &mut pm, initial, banks, &mut read, &mut write_count)?;
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
    {
        return None;
    }
    let audit = decode(OFFSETS.map(&mut read))?;
    // Install, verify and remove both gates with IF clear. The gate
    // helper restores the vacant slots on every path; a false return
    // retains ownership in the caller.
    if !gates() {
        return None;
    }
    // Nothing may have drifted: the audited set, all 12 timer/IRR
    // words and all eight ISR banks must equal the baseline exactly.
    let audited = OFFSETS.map(&mut read);
    let restored = timer::OFFSETS.map(&mut read);
    let after = isr::OFFSETS.map(read);
    if audited != audit.words || restored != *initial || after != *banks {
        return None;
    }
    Some(Prep { calibration, audit })
}

#[cfg(all(
    not(test),
    not(any(
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test"
    ))
))]
impl Prep {
    pub(crate) fn report(&self) {
        use crate::arch::x86_64::serial;
        self.calibration.report();
        serial::write_str("[APIC-LIVE-PREP-BASE]");
        for (key, value) in [
            (" svr=", self.audit.words[0]),
            (" tpr=", self.audit.words[1]),
            (" lvt_thermal=", self.audit.words[2]),
            (" lvt_perf=", self.audit.words[3]),
            (" lvt_lint0=", self.audit.words[4]),
            (" lvt_lint1=", self.audit.words[5]),
            (" lvt_error=", self.audit.words[6]),
        ] {
            serial::write_str(key);
            serial::write_hex_u64(u64::from(value));
        }
        serial::write_str(" lvtt=65536 unmasked_lvt=");
        serial::write_dec_u64(u64::from(self.audit.unmasked_lvt));
        serial::write_str(" irr_idle=1 isr_idle=1\r\n");
        serial::write_str(
            "[APIC-LIVE-PREP-RESULT] masked=1 vector=64 gates_installed=2 \
             gates_restored=1 audit_equal=1 svr_writes=0 unmasked=0 sti=0 \
             hardware_eoi=0\r\n",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::pm_clock::tests::clock;
    use super::*;
    const IDLE: [u32; 12] = [0x10000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    const CAL_PM: [u32; 7] = [0, 57282, 57284, 114564, 114566, 171846, 171848];
    const CAL_COUNTS: [u32; 3] = [
        calibration::LOAD,
        calibration::LOAD - 16_002_000,
        calibration::LOAD - 32_004_000,
    ];
    // SVR enabled with spurious vector 0xff, TPR zero, every LVT
    // masked. Recorded values, not required ones.
    const AUDIT: [u32; 7] = [0x1ff, 0, 0x10000, 0x10000, 0x10000, 0x10000, 0x10000];

    fn exercise(audit: [u32; 7], gates: bool, fault: Option<usize>) -> (Option<Prep>, usize) {
        let mut reads = vec![(0x320, IDLE[0]), (0x380, calibration::LOAD)];
        reads.extend(CAL_COUNTS.iter().map(|&v| (0x390, v)));
        let restoration = timer::OFFSETS
            .into_iter()
            .zip(IDLE)
            .chain(isr::OFFSETS.into_iter().zip([0; 8]));
        reads.extend(restoration.clone());
        reads.extend(OFFSETS.into_iter().zip(audit));
        // The gate step runs only after a plausible audit.
        let audited = decode(audit).is_some();
        if audited && gates {
            reads.extend(OFFSETS.into_iter().zip(audit));
            reads.extend(
                restoration
                    .enumerate()
                    .map(|(i, (off, v))| (off, v ^ u32::from(Some(i) == fault))),
            );
        }
        let mut io = reads.into_iter();
        let mut stream = CAL_PM.into_iter();
        let mut gate_calls = 0;
        let value = probe(
            clock(24),
            |_| stream.next().unwrap(),
            &IDLE,
            &[0; 8],
            |off| {
                let (expected, v) = io.next().unwrap();
                assert_eq!(off, expected);
                v
            },
            |_| {},
            || {
                gate_calls += 1;
                gates
            },
        );
        assert!(io.next().is_none() && stream.next().is_none());
        (value, gate_calls)
    }

    #[test]
    fn audit_records_exact_values_and_counts_unmasked() {
        let (prep, calls) = exercise(AUDIT, true, None);
        let prep = prep.unwrap();
        assert_eq!(calls, 1);
        assert_eq!(prep.audit.words, AUDIT);
        assert_eq!(prep.audit.unmasked_lvt, 0);
        // SVR disabled and one unmasked LINT entry are recorded
        // facts for WP06-13, not failures of this package.
        let mut words = AUDIT;
        words[0] = 0xff;
        words[4] = 0x40;
        let (prep, _) = exercise(words, true, None);
        assert_eq!(prep.unwrap().audit.unmasked_lvt, 1);
    }

    #[test]
    fn reserved_bits_and_undeliverable_vectors_reject_before_gates() {
        for index in 0..7 {
            for bit in 0..32 {
                let mut words = AUDIT;
                words[index] |= 1 << bit;
                if decode(words).is_none() {
                    let (prep, calls) = exercise(words, true, None);
                    assert!(prep.is_none() && calls == 0, "index {index} bit {bit}");
                }
            }
        }
        // Unmasked with a vector below the external range.
        let mut words = AUDIT;
        words[6] = 0x0f;
        assert!(decode(words).is_none());
    }

    #[test]
    fn gate_failure_and_any_drift_retain() {
        let (prep, calls) = exercise(AUDIT, false, None);
        assert!(prep.is_none() && calls == 1);
        for i in 0..20 {
            let (prep, _) = exercise(AUDIT, true, Some(i));
            assert!(prep.is_none(), "drift at {i}");
        }
    }

    #[test]
    fn ownership_exactly_once_tick_and_eoi() {
        let mut owner = Ownership::new();
        assert_eq!(owner.state, OwnerState::Idle);
        assert!(owner.entry(0x40).is_none());
        assert_eq!(owner.state, OwnerState::Retained);

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.eoi().is_none(), "EOI without entry retains");
        assert_eq!(owner.state, OwnerState::Retained);
        assert_eq!((owner.ticks, owner.eois), (0, 0));

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x41).is_none(), "wrong vector retains");
        assert_eq!(owner.ticks, 0);

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x40).is_some());
        assert!(owner.entry(0x40).is_none(), "duplicate entry retains");
        assert_eq!((owner.ticks, owner.eois), (1, 0));

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x40).is_some());
        assert!(owner.close().is_none(), "close before EOI retains");

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.spurious_entry(0xff).is_some());
        assert_eq!(owner.eois, 0, "spurious never acknowledges");
        assert!(owner.entry(0x40).is_some());
        assert!(owner.eoi().is_some());
        assert!(owner.close().is_none(), "spurious blocks closure");

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x40).is_some());
        assert!(owner.eoi().is_some());
        assert!(owner.eoi().is_none(), "second EOI retains");

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x40).is_some());
        assert!(owner.eoi().is_some());
        assert!(owner.close().is_some());
        assert_eq!(owner.state, OwnerState::Closed);
        assert_eq!((owner.ticks, owner.eois, owner.spurious), (1, 1, 0));
        assert!(owner.arm().is_none(), "closed is terminal");
    }
}
