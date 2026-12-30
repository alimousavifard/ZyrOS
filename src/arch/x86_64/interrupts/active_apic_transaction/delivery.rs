// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-13. One live unmasked one-shot delivery with a real EOI.
//!
//! The calibration phase repeats WP06-10 unchanged and the audit
//! phase repeats the WP06-12 read-only register audit in this boot;
//! no baseline value is hardcoded, because the WP06-12 values live
//! in CI logs, so this profile re-audits and requires its own
//! baseline equality at closure. The delivery phase then installs
//! the timer (0x40) and spurious (0xff) gates, masks any unmasked
//! non-timer LVT entry for the armed window, enables the APIC
//! software-enable bit only if the audit found it clear, stages and
//! loads the timer masked, unmasks it, and opens one bounded STI
//! window polling the tick cell. The handler may only claim
//! ownership exactly once, tick exactly once, read ISR bank 2 as
//! in-service evidence and write exactly one EOI; the spurious
//! handler counts and never acknowledges.
//!
//! Closure follows ADR-066: stop the producer, mask LVTT, restore
//! every register written, and require the single armed request
//! resolved exactly once with IRR and ISR idle and the full
//! baseline equal before the gates are removed. Any ambiguity
//! retains the mapping, frames and gates in the caller: there is
//! no drain-by-unmask, no blind re-EOI and no retry. A failure
//! record carries the class and the offending snapshot so CI can
//! distinguish the sub-cases without sign-in-only logs.
#[cfg(test)]
use super::pm_clock::Clock;
use super::{calibration, delivery_prep, isr, timer};
#[cfg(not(test))]
use crate::arch::x86_64::pm_clock::Clock;

const MASKED: u32 = 1 << 16;
const STAGED: u32 = MASKED | 0x40;
const UNMASKED: u32 = 0x40;
const SVR_ENABLE: u32 = 0x1ff;
#[cfg(test)]
const MAX_POLLS: u32 = 131_072;
// One nominal millisecond of PM ticks beyond the predicted expiry
// bounds the STI window, mirroring the ADR-070 budget style.
const WINDOW_SLACK: u64 = 3_580;
// The calibrated prediction bounds timer expiry, not interrupt
// entry: delivery, handler entry and host scheduling under TCG
// add latency the masked profiles never observe. Local QEMU
// reproduction of the CI failure measured the tick landing
// 8..=190 PM ticks past pred_max with ticks/EOI/ISR evidence
// exact, while pred_max - pred_min was only ~13 ticks. Allow a
// bounded 200 us (716 PM ticks, 20% of the nominal millisecond)
// of entry latency past pred_max; anything beyond is still
// `late`, and the early bound is unchanged.
const ENTRY_LATENCY_PM: u64 = 716;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) ticks: u32,
    pub(super) eois: u32,
    pub(super) spurious: u32,
    pub(super) isr_evidence: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) polls: u32,
    pub(super) tick_seen: bool,
    pub(super) if_clear: bool,
    // PM tick of the last poll that still observed tick == 0, and
    // of the first observation after `cli`. Together with the load
    // bracket they bound the delivery instant.
    pub(super) last_zero_pm: u32,
    pub(super) end_pm: u32,
}

/// The gate and handler lifetime, implemented by the exceptions
/// module in the guest and by a scripted mock in host tests. The
/// EOI target cell is published by `install` and zeroed by
/// `remove`; outside that window a stray entry cannot reach the
/// device. `window` is the only operation that may set IF, and it
/// must clear IF on every path before returning.
pub(super) trait Gates {
    fn install(&mut self) -> bool;
    fn arm(&mut self) -> bool;
    fn window(&mut self, pm: &mut dyn FnMut() -> u32, budget_pm: u64, mask: u32) -> Window;
    fn snapshot(&mut self) -> Snapshot;
    fn remove(&mut self) -> bool;
    fn retain(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Calibration,
    Audit,
    TprBlocks,
    SvrVector,
    Plan,
    Gates,
    Arm,
    MaskLvt,
    SvrEnable,
    Stage,
    Load,
    Unmask,
    NoDelivery,
    Duplicate,
    Spurious,
    IsrEvidence,
    Early,
    Late,
    IfLeftSet,
    Baseline,
    Remove,
}

impl Class {
    #[cfg(not(test))]
    fn name(self) -> &'static str {
        match self {
            Class::Calibration => "calibration",
            Class::Audit => "audit",
            Class::TprBlocks => "tpr-blocks",
            Class::SvrVector => "svr-vector",
            Class::Plan => "plan",
            Class::Gates => "gates",
            Class::Arm => "arm",
            Class::MaskLvt => "mask-lvt",
            Class::SvrEnable => "svr-enable",
            Class::Stage => "stage",
            Class::Load => "load",
            Class::Unmask => "unmask",
            Class::NoDelivery => "no-delivery",
            Class::Duplicate => "duplicate",
            Class::Spurious => "spurious",
            Class::IsrEvidence => "isr-evidence",
            Class::Early => "early",
            Class::Late => "late",
            Class::IfLeftSet => "if-left-set",
            Class::Baseline => "baseline",
            Class::Remove => "remove",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failure {
    class: Class,
    audit: [u32; 7],
    timer: [u32; 12],
    isr: [u32; 8],
    snapshot: Snapshot,
    polls: u32,
    timing: [u64; 4],
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Delivery {
    calibration: calibration::Measurement,
    audit: delivery_prep::Audit,
    initial: u32,
    load_before: u32,
    load_after: u32,
    pred_min: u64,
    pred_max: u64,
    elapsed_min: u64,
    elapsed_max: u64,
    polls: u32,
    masked_lvt: u8,
    svr_writes: u32,
}

struct State<'a, R, W> {
    read: &'a mut R,
    write: &'a mut W,
    audit: [u32; 7],
    initial: [u32; 12],
    banks: [u32; 8],
    masked_lvt: [bool; 5],
    svr_written: bool,
    svr_writes: u32,
    timing: [u64; 4],
}

impl<R: FnMut(usize) -> u32, W: FnMut(usize, u32)> State<'_, R, W> {
    fn failure(&mut self, class: Class, snapshot: Snapshot, polls: u32) -> Failure {
        Failure {
            class,
            audit: delivery_prep::OFFSETS.map(&mut *self.read),
            timer: timer::OFFSETS.map(&mut *self.read),
            isr: isr::OFFSETS.map(&mut *self.read),
            snapshot,
            polls,
            timing: self.timing,
        }
    }

    // Best-effort stop, mask and restore. These writes are always
    // safe; ownership is retained by the caller regardless of the
    // outcome, and no EOI is ever attempted here.
    fn cleanup(&mut self) {
        (self.write)(0x380, 0);
        (self.write)(0x320, MASKED);
        for (index, &masked) in self.masked_lvt.iter().enumerate() {
            if masked {
                (self.write)(delivery_prep::OFFSETS[2 + index], self.audit[2 + index]);
            }
        }
        if self.svr_written {
            (self.write)(0xf0, self.audit[0]);
            self.svr_writes += 1;
        }
    }

    fn baseline_equal(&mut self) -> bool {
        delivery_prep::OFFSETS.map(&mut *self.read) == self.audit
            && timer::OFFSETS.map(&mut *self.read) == self.initial
            && isr::OFFSETS.map(&mut *self.read) == self.banks
    }
}

#[inline(never)]
pub(super) fn probe(
    clock: Clock,
    mut pm: impl FnMut(Clock) -> u32,
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write: impl FnMut(usize, u32),
    gates: &mut dyn Gates,
) -> Result<Delivery, Failure> {
    let mut state = State {
        read: &mut read,
        write: &mut write,
        audit: [0; 7],
        initial: *initial,
        banks: *banks,
        masked_lvt: [false; 5],
        svr_written: false,
        svr_writes: 0,
        timing: [0; 4],
    };
    let zero = Snapshot::default();
    // A failed calibration must not audit, arm or touch the IDT.
    let calibration =
        match calibration::probe(clock, &mut pm, initial, banks, &mut *state.read, |value| {
            (state.write)(0x380, value)
        }) {
            Some(measurement) => measurement,
            None => return Err(state.failure(Class::Calibration, zero, 0)),
        };
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
        || (state.read)(0x320) != initial[0]
    {
        return Err(state.failure(Class::Audit, zero, 0));
    }
    state.audit = delivery_prep::OFFSETS.map(&mut *state.read);
    let audit = match delivery_prep::decode(state.audit) {
        Some(audit) => audit,
        None => return Err(state.failure(Class::Audit, zero, 0)),
    };
    // Vector 0x40 has priority class 4; a TPR at or above it would
    // block delivery outright, so reject before arming rather than
    // discover it as a no-delivery timeout.
    if state.audit[1] >= 0x40 {
        return Err(state.failure(Class::TprBlocks, zero, 0));
    }
    // The spurious gate is installed for 0xff only. An already
    // enabled APIC naming another spurious vector is a baseline
    // this package does not accept.
    let svr_enabled = state.audit[0] & 0x100 != 0;
    if svr_enabled && state.audit[0] & 0xff != 0xff {
        return Err(state.failure(Class::SvrVector, zero, 0));
    }
    let (count, pred_min, pred_max) =
        match calibration::plan_one_ms(calibration.lower, calibration.upper) {
            Some(plan) => plan,
            None => return Err(state.failure(Class::Plan, zero, 0)),
        };

    // Arm. Gates first, so any delivery from the SVR-enable or
    // unmask writes below already has a handler; the EOI cell is
    // published by install and zeroed only by remove.
    if !gates.install() {
        gates.retain();
        return Err(state.failure(Class::Gates, gates.snapshot(), 0));
    }
    if !gates.arm() {
        gates.retain();
        return Err(state.failure(Class::Arm, gates.snapshot(), 0));
    }
    // Mask any unmasked non-timer LVT entry for the armed window
    // and restore it at closure, the same ownership pattern as
    // LVTT. A source left unmasked could otherwise deliver a
    // vector with no gate during the STI window.
    for index in 0..5 {
        let entry = state.audit[2 + index];
        if entry & MASKED == 0 {
            let offset = delivery_prep::OFFSETS[2 + index];
            (state.write)(offset, entry | MASKED);
            state.masked_lvt[index] = true;
            if (state.read)(offset) != entry | MASKED {
                state.cleanup();
                gates.retain();
                return Err(state.failure(Class::MaskLvt, gates.snapshot(), 0));
            }
        }
    }
    if !svr_enabled {
        (state.write)(0xf0, SVR_ENABLE);
        state.svr_written = true;
        state.svr_writes += 1;
        if (state.read)(0xf0) != SVR_ENABLE {
            state.cleanup();
            gates.retain();
            return Err(state.failure(Class::SvrEnable, gates.snapshot(), 0));
        }
    }
    (state.write)(0x320, STAGED);
    if (state.read)(0x320) != STAGED {
        state.cleanup();
        gates.retain();
        return Err(state.failure(Class::Stage, gates.snapshot(), 0));
    }
    let load_before = clock.read(&mut pm);
    (state.write)(0x380, count);
    let readback = (state.read)(0x380);
    let load_after = clock.read(&mut pm);
    if readback != count {
        state.cleanup();
        gates.retain();
        return Err(state.failure(Class::Load, gates.snapshot(), 0));
    }
    (state.write)(0x320, UNMASKED);
    if (state.read)(0x320) != UNMASKED {
        state.cleanup();
        gates.retain();
        return Err(state.failure(Class::Unmask, gates.snapshot(), 0));
    }

    // The one bounded STI window. The budget is PM time from the
    // load bracket; the poll cap is the second bound. IF is clear
    // again before any cleanup write below.
    let mask = clock.mask();
    let budget = pred_max + WINDOW_SLACK;
    let window = gates.window(&mut || clock.read(&mut pm), budget, mask);
    let snapshot = gates.snapshot();

    // Closure writes are unconditional from here: stop, mask and
    // restore every register written, then compare the baseline.
    state.cleanup();
    let svr_writes = state.svr_writes;
    let equal = state.baseline_equal();

    let delta = |a: u32, b: u32| u64::from(b.wrapping_sub(a) & mask);
    let elapsed_min = delta(load_after, window.last_zero_pm).saturating_sub(1);
    let elapsed_max = delta(load_before, window.end_pm) + 1;
    state.timing = [elapsed_min, elapsed_max, pred_min, pred_max];
    let class = if !window.if_clear {
        Some(Class::IfLeftSet)
    } else if snapshot.spurious != 0 {
        Some(Class::Spurious)
    } else if snapshot.ticks > 1 || snapshot.eois > 1 {
        Some(Class::Duplicate)
    } else if !window.tick_seen || snapshot.ticks == 0 || snapshot.eois == 0 {
        Some(Class::NoDelivery)
    } else if snapshot.isr_evidence != 1 {
        Some(Class::IsrEvidence)
    } else if elapsed_max < pred_min {
        Some(Class::Early)
    } else if elapsed_min > pred_max + ENTRY_LATENCY_PM || elapsed_max > budget + 64 {
        Some(Class::Late)
    } else if !equal {
        Some(Class::Baseline)
    } else {
        None
    };
    if let Some(class) = class {
        gates.retain();
        return Err(state.failure(class, snapshot, window.polls));
    }
    // The host ownership model must accept exactly this history:
    // one arm, one entry, one EOI, no spurious, then closure.
    let mut owner = delivery_prep::Ownership::new();
    let owned = owner.arm().is_some()
        && owner.entry(0x40).is_some()
        && owner.eoi().is_some()
        && owner.close().is_some();
    if !owned || !gates.remove() {
        gates.retain();
        return Err(state.failure(Class::Remove, snapshot, window.polls));
    }
    Ok(Delivery {
        calibration,
        audit,
        initial: count,
        load_before,
        load_after,
        pred_min,
        pred_max,
        elapsed_min,
        elapsed_max,
        polls: window.polls,
        masked_lvt: state.masked_lvt.iter().filter(|&&m| m).count() as u8,
        svr_writes,
    })
}

#[cfg(not(test))]
impl Delivery {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        self.calibration.report();
        serial::write_str("[APIC-LIVE-DELIVERY-BASE]");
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
        serial::write_str("[APIC-LIVE-DELIVERY-LOAD] lvtt=64 initial=");
        serial::write_dec_u64(u64::from(self.initial));
        for (key, value) in [(" before=", self.load_before), (" after=", self.load_after)] {
            serial::write_str(key);
            serial::write_dec_u64(u64::from(value));
        }
        serial::write_str(" pred_min_pm=");
        serial::write_dec_u64(self.pred_min);
        serial::write_str(" pred_max_pm=");
        serial::write_dec_u64(self.pred_max);
        serial::write_str("\r\n");
        serial::write_str("[APIC-LIVE-DELIVERY-RESULT] masked=0 vector=64 ticks=1 hardware_eoi=1 spurious=0 isr_evidence=1 irr_pending=0 isr_active=0 if=0 gates_restored=1 initial=");
        serial::write_dec_u64(u64::from(self.initial));
        serial::write_str(" elapsed_min_pm=");
        serial::write_dec_u64(self.elapsed_min);
        serial::write_str(" elapsed_max_pm=");
        serial::write_dec_u64(self.elapsed_max);
        serial::write_str(" pred_min_pm=");
        serial::write_dec_u64(self.pred_min);
        serial::write_str(" pred_max_pm=");
        serial::write_dec_u64(self.pred_max);
        serial::write_str(" polls=");
        serial::write_dec_u64(u64::from(self.polls));
        serial::write_str(" masked_lvt=");
        serial::write_dec_u64(u64::from(self.masked_lvt));
        serial::write_str(" svr_writes=");
        serial::write_dec_u64(u64::from(self.svr_writes));
        serial::write_str(" count_writes=4 lvtt_writes=3 stopped=1 restored=1\r\n");
    }
}

#[cfg(not(test))]
impl Failure {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        serial::write_str("[APIC-LIVE-DELIVERY-FAIL] class=");
        serial::write_str(self.class.name());
        for (key, value) in [
            (" svr=", self.audit[0]),
            (" tpr=", self.audit[1]),
            (" lvt_thermal=", self.audit[2]),
            (" lvt_perf=", self.audit[3]),
            (" lvt_lint0=", self.audit[4]),
            (" lvt_lint1=", self.audit[5]),
            (" lvt_error=", self.audit[6]),
            (" lvtt=", self.timer[0]),
            (" initial=", self.timer[1]),
            (" current=", self.timer[2]),
            (" irr2=", self.timer[6]),
            (" isr2=", self.isr[2]),
        ] {
            serial::write_str(key);
            serial::write_hex_u64(u64::from(value));
        }
        for (key, value) in [
            (" ticks=", self.snapshot.ticks),
            (" eois=", self.snapshot.eois),
            (" spurious=", self.snapshot.spurious),
            (" isr_evidence=", self.snapshot.isr_evidence),
            (" polls=", self.polls),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(u64::from(value));
        }
        for (key, value) in [
            (" elapsed_min_pm=", self.timing[0]),
            (" elapsed_max_pm=", self.timing[1]),
            (" pred_min_pm=", self.timing[2]),
            (" pred_max_pm=", self.timing[3]),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" retained=1\r\n");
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
    const AUDIT: [u32; 7] = [0x1ff, 0, 0x10000, 0x10000, 0x10000, 0x10000, 0x10000];
    const INITIAL: u32 = 1_000_037;

    #[derive(Default)]
    struct Mock {
        snapshot: Snapshot,
        install: bool,
        remove: bool,
        retained: bool,
        // PM tick at which the simulated delivery lands.
        deliver_at: Option<u32>,
    }

    impl Gates for Mock {
        fn install(&mut self) -> bool {
            self.install
        }
        fn arm(&mut self) -> bool {
            true
        }
        fn window(&mut self, pm: &mut dyn FnMut() -> u32, budget: u64, mask: u32) -> Window {
            let start = pm();
            let mut polls = 0;
            let mut last_zero = start;
            loop {
                polls += 1;
                let now = pm();
                if let Some(at) = self.deliver_at {
                    if now.wrapping_sub(at) & mask < 1 << 20 && now >= at {
                        if self.snapshot.ticks == 0 {
                            self.snapshot = Snapshot {
                                ticks: 1,
                                eois: 1,
                                spurious: self.snapshot.spurious,
                                isr_evidence: 1,
                            };
                        }
                        return Window {
                            polls,
                            tick_seen: true,
                            if_clear: true,
                            last_zero_pm: last_zero,
                            end_pm: now,
                        };
                    }
                }
                last_zero = now;
                if u64::from(now.wrapping_sub(start) & mask) > budget || polls >= MAX_POLLS {
                    return Window {
                        polls,
                        tick_seen: false,
                        if_clear: true,
                        last_zero_pm: last_zero,
                        end_pm: now,
                    };
                }
            }
        }
        fn snapshot(&mut self) -> Snapshot {
            self.snapshot
        }
        fn remove(&mut self) -> bool {
            self.remove
        }
        fn retain(&mut self) {
            self.retained = true;
        }
    }

    // Scripted device: a register file the probe reads and writes,
    // so write order and restoration are exercised exactly.
    fn exercise(
        audit: [u32; 7],
        mock: Mock,
        pm_tail: &[u32],
    ) -> (Result<Delivery, Failure>, Mock, Vec<(usize, u32)>) {
        let mut regs: std::collections::HashMap<usize, u32> = Default::default();
        for (off, v) in timer::OFFSETS.into_iter().zip(IDLE) {
            regs.insert(off, v);
        }
        for off in isr::OFFSETS {
            regs.insert(off, 0);
        }
        for (off, v) in delivery_prep::OFFSETS.into_iter().zip(audit) {
            regs.insert(off, v);
        }
        // Calibration current-count reads are scripted, not stored.
        let mut counts = CAL_COUNTS.into_iter();
        let mut writes = Vec::new();
        let mut stream = CAL_PM.iter().chain(pm_tail).copied();
        let mut mock = mock;
        let regs = std::cell::RefCell::new(regs);
        let value = {
            let regs = &regs;
            let writes = &mut writes;
            probe(
                clock(24),
                |_| stream.next().unwrap(),
                &IDLE,
                &[0; 8],
                |off| {
                    if off == 0x390 {
                        if let Some(count) = counts.next() {
                            return count;
                        }
                    }
                    regs.borrow()[&off]
                },
                |off, v| {
                    writes.push((off, v));
                    regs.borrow_mut().insert(off, v);
                },
                &mut mock,
            )
        };
        (value, mock, writes)
    }

    fn good_mock() -> Mock {
        Mock {
            install: true,
            remove: true,
            deliver_at: Some(28648 + 3579),
            ..Default::default()
        }
    }

    // Load bracket at 28648..28650, then one PM read per window
    // poll advancing one tick, delivery at load + 3579.
    fn pm_tail() -> Vec<u32> {
        let mut pm = vec![28648, 28650];
        pm.extend(28651..=28648 + 3579);
        pm
    }

    #[test]
    fn live_delivery_exactly_once_and_baseline_restored() {
        let (value, mock, writes) = exercise(AUDIT, good_mock(), &pm_tail());
        let delivery = value.unwrap();
        assert_eq!(delivery.initial, INITIAL);
        assert_eq!((delivery.pred_min, delivery.pred_max), (3579, 3580));
        assert!(!mock.retained);
        // Calibration load/stop, stage, load, unmask, stop, mask.
        assert_eq!(
            writes,
            [
                (0x380, calibration::LOAD),
                (0x380, 0),
                (0x320, STAGED),
                (0x380, INITIAL),
                (0x320, UNMASKED),
                (0x380, 0),
                (0x320, MASKED),
            ]
        );
        assert_eq!(delivery.svr_writes, 0, "SVR already enabled");
    }

    #[test]
    fn svr_disabled_writes_enable_and_restores() {
        let mut audit = AUDIT;
        audit[0] = 0xff;
        let (value, _, writes) = exercise(audit, good_mock(), &pm_tail());
        let delivery = value.unwrap();
        assert_eq!(delivery.svr_writes, 2);
        assert!(writes.contains(&(0xf0, SVR_ENABLE)));
        assert_eq!(writes.last(), Some(&(0xf0, 0xff)));
    }

    #[test]
    fn unmasked_lvt_masked_for_window_and_restored() {
        let mut audit = AUDIT;
        audit[4] = 0x40;
        let (value, _, writes) = exercise(audit, good_mock(), &pm_tail());
        let delivery = value.unwrap();
        assert_eq!(delivery.masked_lvt, 1);
        assert!(writes.contains(&(0x350, 0x10040)));
        assert!(writes.contains(&(0x350, 0x40)));
    }

    #[test]
    fn tpr_and_svr_vector_reject_before_arming() {
        let mut audit = AUDIT;
        audit[1] = 0x40;
        let (value, mock, writes) = exercise(audit, good_mock(), &[28648, 28650]);
        assert_eq!(value.unwrap_err().class, Class::TprBlocks);
        assert!(!mock.retained && writes.len() == 2);
        let mut audit = AUDIT;
        audit[0] = 0x1fe;
        let (value, _, _) = exercise(audit, good_mock(), &[28648, 28650]);
        assert_eq!(value.unwrap_err().class, Class::SvrVector);
    }

    #[test]
    fn no_delivery_and_spurious_retain_with_snapshot() {
        let mut mock = good_mock();
        mock.deliver_at = None;
        // Window polls until the PM budget (pred_max + slack) ends.
        let mut pm = vec![28648, 28650];
        pm.extend(28651..=28648 + 3580 + 3580 + 12);
        let (value, mock, _) = exercise(AUDIT, mock, &pm);
        let failure = value.unwrap_err();
        assert_eq!(failure.class, Class::NoDelivery);
        assert!(mock.retained);
        assert_eq!(failure.snapshot.ticks, 0);

        let mut mock = good_mock();
        mock.snapshot.spurious = 1;
        let (value, mock, _) = exercise(AUDIT, mock, &pm_tail());
        assert_eq!(value.unwrap_err().class, Class::Spurious);
        assert!(mock.retained);
    }

    #[test]
    fn entry_latency_within_allowance_passes() {
        let mut mock = good_mock();
        mock.deliver_at = Some(28648 + 3579 + 500);
        let mut pm = vec![28648, 28650];
        pm.extend(28651..=28648 + 3579 + 500);
        let (value, mock, _) = exercise(AUDIT, mock, &pm);
        assert!(value.is_ok());
        assert!(!mock.retained);
    }

    #[test]
    fn late_delivery_beyond_allowance_rejects() {
        let mut mock = good_mock();
        mock.deliver_at = Some(28648 + 3579 + 1000);
        let mut pm = vec![28648, 28650];
        pm.extend(28651..=28648 + 3579 + 1000);
        let (value, mock, _) = exercise(AUDIT, mock, &pm);
        assert_eq!(value.unwrap_err().class, Class::Late);
        assert!(mock.retained);
    }

    #[test]
    fn early_delivery_rejects() {
        let mut mock = good_mock();
        mock.deliver_at = Some(28648 + 100);
        let mut pm = vec![28648, 28650];
        pm.extend(28651..=28648 + 100);
        let (value, mock, _) = exercise(AUDIT, mock, &pm);
        assert_eq!(value.unwrap_err().class, Class::Early);
        assert!(mock.retained);
    }
}
