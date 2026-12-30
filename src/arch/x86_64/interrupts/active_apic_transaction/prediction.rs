// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-11. Check one independent masked window against WP06-10.
//!
//! The calibration phase fits the rate interval. The prediction phase
//! then loads the timer once more, still masked, and compares the
//! elapsed counts in a window that played no part in that fit. This
//! module never unmasks LVTT, waits for expiry, or issues an EOI.
#[cfg(test)]
use super::pm_clock::{Clock, HZ};
use super::{
    calibration::{self, Measurement, Sample, LOAD},
    isr, timer,
};
#[cfg(not(test))]
use crate::arch::x86_64::pm_clock::{Clock, HZ};

// One sixteen-millisecond PM gap, matching each calibration gap. The
// upper bound is the ADR-068 rejection limit for a single window.
const MIN_GAP: u32 = 57_280;
const MAX_GAP: u32 = 357_954;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Prediction {
    calibration: Measurement,
    samples: [Sample; 2],
    observed: u64,
    pred_min: u64,
    pred_max: u64,
}

// Invert the ADR-069 integer-bin model. The PM elapsed ticks between
// the two count reads lie in [gap - 1, gap + left + right + 1]; expand
// the predicted counts by one count of quantization at either end and
// round outwards. Checked arithmetic rejects absurd rate intervals
// instead of wrapping in either debug or release builds.
fn predict(lower: u64, upper: u64, samples: [Sample; 2], mask: u32) -> Option<(u64, u64, u64)> {
    let delta = |a: u32, b: u32| b.wrapping_sub(a) & mask;
    let (a, b) = (samples[0], samples[1]);
    let observed = u64::from(a.count.checked_sub(b.count)?);
    let gap = delta(a.after, b.before);
    let left = delta(a.before, a.after);
    let right = delta(b.before, b.after);
    if observed < 2
        || b.count == 0
        || !(MIN_GAP..=MAX_GAP).contains(&gap)
        || left > gap / 20
        || right > gap / 20
        || lower == 0
        || upper < lower
        || (upper - lower).checked_mul(100)? > lower.checked_mul(3)?
    {
        return None;
    }
    let hz = u64::from(HZ);
    let pred_min = lower
        .checked_mul(u64::from(gap - 1))?
        .checked_div(hz)?
        .checked_sub(1)?;
    let pred_max = upper
        .checked_mul(u64::from(gap) + u64::from(left) + u64::from(right) + 1)?
        .div_ceil(hz)
        .checked_add(1)?;
    // A prediction wider than 15% of its lower endpoint is vacuous
    // evidence even if the observed count happens to fall inside it.
    if pred_min == 0
        || pred_max < pred_min
        || (pred_max - pred_min).checked_mul(100)? > pred_min.checked_mul(15)?
        || observed < pred_min
        || observed > pred_max
    {
        return None;
    }
    Some((observed, pred_min, pred_max))
}

#[inline(never)]
pub(super) fn probe(
    clock: Clock,
    mut pm: impl FnMut(Clock) -> u32,
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write_count: impl FnMut(u32),
) -> Option<Prediction> {
    // A failed calibration must not start the prediction load. The
    // calibration probe has already stopped its timer and compared
    // the full baseline before returning the rate interval.
    let calibration =
        calibration::probe(clock, &mut pm, initial, banks, &mut read, &mut write_count)?;
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
        || read(0x320) != initial[0]
    {
        return None;
    }
    // Keep the stop unconditional, including failed load and PM
    // timeout. Do no division, logging, or error propagation while
    // the second load is armed.
    write_count(LOAD);
    let samples = if read(0x380) == LOAD {
        calibration::capture::<2>(clock, &mut pm, &mut read)
    } else {
        None
    };
    write_count(0);
    let restored = timer::OFFSETS.map(&mut read);
    let after = isr::OFFSETS.map(read);
    if restored != *initial || after != *banks {
        return None;
    }
    let samples = samples?;
    let (observed, pred_min, pred_max) =
        predict(calibration.lower, calibration.upper, samples, clock.mask())?;
    Some(Prediction {
        calibration,
        samples,
        observed,
        pred_min,
        pred_max,
    })
}

#[cfg(not(test))]
impl Prediction {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        self.calibration.report();
        for (i, s) in self.samples.iter().enumerate() {
            serial::write_str("[APIC-LIVE-PRED-SAMPLE] index=");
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
        serial::write_str(
            "[APIC-LIVE-PRED-RESULT] masked=1 initial=2147483647 reference_hz=3579545 observed=",
        );
        serial::write_dec_u64(self.observed);
        serial::write_str(" pred_min=");
        serial::write_dec_u64(self.pred_min);
        serial::write_str(" pred_max=");
        serial::write_dec_u64(self.pred_max);
        serial::write_str(" phase_writes=2 total_writes=4 stopped=1 restored=1 hardware_eoi=0\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::super::pm_clock::tests::clock;
    use super::*;
    const IDLE: [u32; 12] = [0x10000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    const CAL_PM: [u32; 7] = [0, 57282, 57284, 114564, 114566, 171846, 171848];
    const CAL_COUNTS: [u32; 3] = [LOAD, LOAD - 16_002_000, LOAD - 32_004_000];
    const PRED_PM: [u32; 5] = [171848, 229130, 229132, 286412, 286414];
    const PRED_COUNTS: [u32; 2] = [LOAD, LOAD - 16_002_000];

    // An explicit device transcript catches register reordering, a
    // second load after a failed calibration, and a missing stop in
    // either phase even if the measurement was already known bad.
    fn exercise(
        width: u8,
        cal_counts: &[u32],
        cal_pm: &[u32],
        pred_load: Option<u32>,
        pred_counts: &[u32],
        pred_pm: &[u32],
        fault: Option<usize>,
    ) -> Option<Prediction> {
        let mut reads = vec![(0x320, IDLE[0]), (0x380, LOAD)];
        reads.extend(cal_counts.iter().map(|&v| (0x390, v)));
        let restoration = |fault: Option<usize>| {
            timer::OFFSETS
                .into_iter()
                .zip(IDLE)
                .chain(isr::OFFSETS.into_iter().zip([0; 8]))
                .enumerate()
                .map(move |(i, (off, v))| (off, v ^ u32::from(Some(i) == fault)))
        };
        reads.extend(restoration(None));
        let mut writes = vec![LOAD, 0];
        if let Some(load) = pred_load {
            reads.push((0x320, IDLE[0]));
            reads.push((0x380, load));
            reads.extend(pred_counts.iter().map(|&v| (0x390, v)));
            reads.extend(restoration(fault));
            writes.extend([LOAD, 0]);
        }
        let mut io = reads.into_iter();
        let mut stream = cal_pm.iter().chain(pred_pm).copied();
        let mut expected_writes = writes.into_iter();
        let value = probe(
            clock(width),
            |_| stream.next().unwrap(),
            &IDLE,
            &[0; 8],
            |off| {
                let (expected, v) = io.next().unwrap();
                assert_eq!(off, expected);
                v
            },
            |v| assert_eq!(Some(v), expected_writes.next()),
        );
        assert!(io.next().is_none() && stream.next().is_none());
        assert!(expected_writes.next().is_none());
        value
    }

    fn good(width: u8, offset: u32) -> Option<Prediction> {
        let cal_pm = CAL_PM.map(|x| x.wrapping_sub(offset));
        let pred_pm = PRED_PM.map(|x| x.wrapping_sub(offset));
        exercise(
            width,
            &CAL_COUNTS,
            &cal_pm,
            Some(LOAD),
            &PRED_COUNTS,
            &pred_pm,
            None,
        )
    }

    #[test]
    fn holdout_window_matches_prediction_across_pm_wrap() {
        for width in [24, 32] {
            for offset in [0, 1, 2, 57282, 171848, 286413, 286414] {
                let p = good(width, offset).unwrap();
                assert_eq!(p.observed, 16_002_000);
                assert!(p.pred_min <= p.observed && p.observed <= p.pred_max);
                assert_eq!(p.samples[1].polls, 1);
                assert!(p.calibration.lower <= 1_000_000_000);
                assert!(p.calibration.upper >= 1_000_000_000);
            }
        }
    }

    #[test]
    fn prediction_rounding_is_outward_and_exact() {
        let samples = [
            Sample {
                before: 0,
                count: LOAD,
                after: 2,
                polls: 0,
            },
            Sample {
                before: 57282,
                count: LOAD - 16_002_000,
                after: 57284,
                polls: 1,
            },
        ];
        assert_eq!(
            predict(999_773_540, 1_000_192_970, samples, 0x00ff_ffff),
            Some((16_002_000, 15_998_129, 16_006_520))
        );
        // One count outside either endpoint rejects, even though the
        // bracket and gap are otherwise unchanged.
        for observed in [15_998_128, 16_006_521] {
            let mut outside = samples;
            outside[1].count = LOAD - observed;
            assert_eq!(
                predict(999_773_540, 1_000_192_970, outside, 0x00ff_ffff),
                None
            );
        }
    }

    #[test]
    fn failed_calibration_never_starts_prediction_load() {
        // Disjoint calibration windows: no second load may follow.
        assert!(exercise(
            24,
            &[LOAD, CAL_COUNTS[1], LOAD - 28_000_000],
            &CAL_PM,
            None,
            &[],
            &[],
            None,
        )
        .is_none());
    }

    #[test]
    fn stop_on_bad_load_timeout_reversal_expiry_or_fault() {
        assert!(exercise(24, &CAL_COUNTS, &CAL_PM, Some(0), &[], &[], None).is_none());
        assert!(exercise(
            24,
            &CAL_COUNTS,
            &CAL_PM,
            Some(LOAD),
            &[0],
            &[171848, 229130, 229132],
            None,
        )
        .is_none());
        assert!(exercise(
            24,
            &CAL_COUNTS,
            &CAL_PM,
            Some(LOAD),
            &[LOAD],
            &[171848, 229130, 229132, 229131],
            None,
        )
        .is_none());
        let mut stalled = vec![171848, 229130, 229132];
        stalled.extend(std::iter::repeat_n(229132, 524288));
        assert!(exercise(
            24,
            &CAL_COUNTS,
            &CAL_PM,
            Some(LOAD),
            &[LOAD],
            &stalled,
            None,
        )
        .is_none());
        for i in 0..20 {
            assert!(exercise(
                32,
                &CAL_COUNTS,
                &CAL_PM,
                Some(LOAD),
                &PRED_COUNTS,
                &PRED_PM,
                Some(i),
            )
            .is_none());
        }
    }

    #[test]
    fn reject_observed_counts_outside_prediction() {
        for observed in [4_000_000, 28_000_000] {
            assert!(exercise(
                24,
                &CAL_COUNTS,
                &CAL_PM,
                Some(LOAD),
                &[LOAD, LOAD - observed],
                &PRED_PM,
                None,
            )
            .is_none());
        }
    }
}
