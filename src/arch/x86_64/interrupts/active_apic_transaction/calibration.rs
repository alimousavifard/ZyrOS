// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-10. Bound the observed current-count rate while LVTT remains masked.
#[cfg(test)]
use super::pm_clock::{Clock, HZ};
use super::{isr, timer};
#[cfg(not(test))]
use crate::arch::x86_64::pm_clock::{Clock, HZ};

pub(crate) const LOAD: u32 = 0x7fff_ffff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sample {
    pub(crate) before: u32,
    pub(crate) count: u32,
    pub(crate) after: u32,
    pub(crate) polls: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Measurement {
    pub(crate) samples: [Sample; 3],
    pub(crate) lower: u64,
    pub(crate) upper: u64,
}

fn bounds(samples: [Sample; 3], mask: u32) -> Option<Measurement> {
    let delta = |a: u32, b: u32| b.wrapping_sub(a) & mask;
    let mut lower = 0;
    let mut upper = u64::MAX;
    for pair in samples.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let n = u64::from(a.count.checked_sub(b.count)?);
        let gap = delta(a.after, b.before);
        let left = delta(a.before, a.after);
        let right = delta(b.before, b.after);
        if n < 2 || b.count == 0 || gap < 2 || left > gap / 20 || right > gap / 20 {
            return None;
        }
        // Both clocks report integer bins. Expand each elapsed interval
        // by one tick at either end, then round the ratio outwards.
        let slow =
            (n - 1) * u64::from(HZ) / (u64::from(gap) + u64::from(left) + u64::from(right) + 1);
        let fast = ((n + 1) * u64::from(HZ)).div_ceil(u64::from(gap - 1));
        lower = lower.max(slow);
        upper = upper.min(fast);
    }
    // Both windows must admit the same rate. The common interval may
    // span at most 3% of its lower endpoint, including quantization.
    if lower == 0 || upper < lower || (upper - lower) * 100 > lower * 3 {
        return None;
    }
    Some(Measurement {
        samples,
        lower,
        upper,
    })
}

// Derive a one-shot load predicted to expire after about one nominal
// millisecond (3,580 PM ticks) from the calibrated rate interval.
// The load comes from the lower endpoint; the predicted interval
// inverts the rate interval with outward integer rounding and one PM
// tick of quantization at either end. Shared by masked expiry
// (WP06-11) and live delivery (WP06-13) so both use identical math.
pub(crate) fn plan_one_ms(lower: u64, upper: u64) -> Option<(u32, u64, u64)> {
    const TARGET_TICKS: u64 = 3_580;
    if lower == 0 || upper < lower || (upper - lower).checked_mul(100)? > lower.checked_mul(3)? {
        return None;
    }
    let hz = u64::from(HZ);
    let initial = lower.checked_mul(TARGET_TICKS)?.checked_div(hz)?;
    if !(100_000..=10_000_000).contains(&initial) {
        return None;
    }
    let pred_min = hz.checked_mul(initial)?.div_ceil(upper).checked_sub(1)?;
    let pred_max = hz
        .checked_mul(initial)?
        .checked_div(lower)?
        .checked_add(1)?;
    if pred_min == 0
        || pred_max < pred_min
        || (pred_max - pred_min).checked_mul(100)? > pred_min.checked_mul(15)?
    {
        return None;
    }
    Some((u32::try_from(initial).ok()?, pred_min, pred_max))
}

#[inline(never)]
pub(crate) fn capture<const N: usize>(
    clock: Clock,
    mut pm: impl FnMut(Clock) -> u32,
    mut read: impl FnMut(usize) -> u32,
) -> Option<[Sample; N]> {
    let mut samples = [Sample::default(); N];
    // Discard one 16 ms warmup window after the load so a rate
    // transient while the emulated timer settles cannot disjoint
    // the two measured windows. The measured gaps are also 16 ms:
    // four times the original 4 ms observation at the same 3%
    // interval and 5% bracket requirements, so a host scheduling
    // pause inside a bracket is four times less likely to reject
    // an otherwise consistent rate. No retry hides a failure.
    let start = clock.read(&mut pm);
    let mut previous = clock.wait::<16>(start, &mut pm)?.end;
    for (i, sample) in samples.iter_mut().enumerate() {
        if i != 0 {
            let window = clock.wait::<16>(previous, &mut pm)?;
            previous = window.end;
            sample.polls = window.polls;
        }
        sample.before = previous;
        sample.count = read(0x390);
        sample.after = clock.read(&mut pm);
        previous = sample.after;
        if sample.count == 0 || sample.count > LOAD {
            return None;
        }
    }
    Some(samples)
}

#[inline(never)]
pub(crate) fn probe(
    clock: Clock,
    pm: impl FnMut(Clock) -> u32,
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write_count: impl FnMut(u32),
) -> Option<Measurement> {
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
        || read(0x320) != initial[0]
    {
        return None;
    }
    // Keep the stop unconditional, including failed load and PM timeout.
    // Do no division, logging, or error propagation while armed.
    write_count(LOAD);
    let samples = if read(0x380) == LOAD {
        capture::<3>(clock, pm, &mut read)
    } else {
        None
    };
    write_count(0);
    let restored = timer::OFFSETS.map(&mut read);
    let after = isr::OFFSETS.map(read);
    if restored != *initial || after != *banks {
        return None;
    }
    // Failure evidence: report the raw samples and class so a
    // hosted-runner rejection is diagnosable from the serial log
    // alone. Success records are unchanged.
    let Some(samples) = samples else {
        #[cfg(not(test))]
        crate::arch::x86_64::serial::write_str("[APIC-LIVE-CAL-FAIL] class=capture\r\n");
        return None;
    };
    let measurement = bounds(samples, clock.mask());
    #[cfg(not(test))]
    if measurement.is_none() {
        Measurement {
            samples,
            lower: 0,
            upper: 0,
        }
        .report_samples();
        crate::arch::x86_64::serial::write_str("[APIC-LIVE-CAL-FAIL] class=bounds\r\n");
    }
    measurement
}

#[cfg(not(test))]
impl Measurement {
    fn report_samples(&self) {
        use crate::arch::x86_64::serial;
        for (i, s) in self.samples.iter().enumerate() {
            serial::write_str("[APIC-LIVE-CAL-SAMPLE] index=");
            serial::write_dec_u64(i as u64);
            for (key, value) in [
                (" before=", s.before),
                (" count=", s.count),
                (" after=", s.after),
                (" polls=", s.polls),
            ] {
                serial::write_str(key);
                serial::write_dec_u64(u64::from(value));
            }
            serial::write_str("\r\n");
        }
    }

    pub(crate) fn report(&self) {
        use crate::arch::x86_64::serial;
        self.report_samples();
        serial::write_str(
            "[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 reference_hz=3579545 min_hz=",
        );
        serial::write_dec_u64(self.lower);
        serial::write_str(" max_hz=");
        serial::write_dec_u64(self.upper);
        serial::write_str(" writes=2 stopped=1 restored=1 hardware_eoi=0\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::super::pm_clock::tests::clock;
    use super::*;
    use std::cell::Cell;
    const IDLE: [u32; 12] = [0x10000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    // An explicit device transcript catches register reordering and a
    // missing stop even if the measurement was already known to be bad.
    fn exercise(
        width: u8,
        load: u32,
        counts: &[u32],
        pm: &[u32],
        fault: Option<usize>,
    ) -> Option<Measurement> {
        let state = Cell::new(0);
        let mut reads = vec![(0x320, IDLE[0]), (0x380, load)];
        reads.extend(counts.iter().map(|&v| (0x390, v)));
        for (i, (off, v)) in timer::OFFSETS
            .into_iter()
            .zip(IDLE)
            .chain(isr::OFFSETS.into_iter().zip([0; 8]))
            .enumerate()
        {
            reads.push((off, v ^ u32::from(Some(i) == fault)));
        }
        let mut io = reads.into_iter();
        let mut stream = pm.iter().copied();
        let mut index = 0;
        let value = probe(
            clock(width),
            |_| {
                assert_eq!(state.get(), 1);
                stream.next().unwrap()
            },
            &IDLE,
            &[0; 8],
            |off| {
                assert_eq!(
                    state.get(),
                    if index == 0 {
                        0
                    } else if index < 2 + counts.len() {
                        1
                    } else {
                        2
                    }
                );
                index += 1;
                let (expected, v) = io.next().unwrap();
                assert_eq!(off, expected);
                v
            },
            |v| {
                match state.get() {
                    0 => assert_eq!(v, LOAD),
                    1 => assert_eq!(v, 0),
                    _ => panic!(),
                };
                state.set(state.get() + 1)
            },
        );
        assert_eq!(state.get(), 2);
        assert!(io.next().is_none() && stream.next().is_none());
        value
    }

    const PM: [u32; 7] = [0, 57282, 57284, 114564, 114566, 171846, 171848];
    const COUNTS: [u32; 3] = [LOAD, LOAD - 16_002_000, LOAD - 32_004_000];

    #[test]
    fn reference_rate_survives_overflow_at_every_endpoint() {
        for width in [24, 32] {
            for offset in [
                0, 1, 2, 3, 57281, 57282, 57283, 57284, 57285, 114564, 114566, 171848,
            ] {
                let pm = PM.map(|x| x.wrapping_sub(offset));
                let m = exercise(width, LOAD, &COUNTS, &pm, None).unwrap();
                assert!(m.lower <= 1_000_000_000 && m.upper >= 1_000_000_000);
                assert_eq!(m.samples[2].polls, 1);
            }
        }
    }

    #[test]
    fn no_writes_on_nonidle_state_or_mask_change() {
        for i in 0..20 {
            let mut words = IDLE;
            let mut banks = [0; 8];
            if i < 12 {
                words[i] ^= 1 << 31;
            } else {
                banks[i - 12] = 1;
            }
            assert!(probe(
                clock(24),
                |_| panic!(),
                &words,
                &banks,
                |_| panic!(),
                |_| panic!()
            )
            .is_none());
        }
        assert!(probe(
            clock(24),
            |_| panic!(),
            &IDLE,
            &[0; 8],
            |o| {
                assert_eq!(o, 0x320);
                0
            },
            |_| panic!()
        )
        .is_none());
    }

    #[test]
    fn stop_on_timeout_reversal_expiry_or_bad_load() {
        assert!(exercise(24, 0, &[], &[], None).is_none());
        assert!(exercise(24, LOAD, &[0], &[0, 57282, 57284], None).is_none());
        assert!(exercise(24, LOAD, &[LOAD], &[0, 57282, 57284, 57283], None).is_none());
        for i in 0..2 {
            let mut stalled = PM[..3 + 2 * i].to_vec();
            stalled.extend(std::iter::repeat_n(stalled[2 + 2 * i], 524288));
            assert!(exercise(24, LOAD, &COUNTS[..=i], &stalled, None).is_none());
        }
        for i in 0..20 {
            assert!(exercise(32, LOAD, &COUNTS, &PM, Some(i)).is_none());
        }
    }

    #[test]
    fn reject_wide_disjoint_or_invalid_intervals() {
        for pm in [
            [0, 57282, 58162, 115442, 116322, 173602, 174482],
            [0, 57282, 60882, 118162, 118163, 175443, 175444],
            [0, 57282, 57280, 114560, 114562, 171842, 171844],
        ] {
            assert!(exercise(24, LOAD, &COUNTS, &pm, None).is_none());
        }
        for n in [1, 16_002_000, 16_002_001, 28_000_000] {
            assert!(exercise(24, LOAD, &[LOAD, COUNTS[1], LOAD - n], &PM, None).is_none());
        }
    }
}
