// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-11. Observe real masked one-shot expiry against WP06-10.
//!
//! The calibration phase fits the rate interval in this boot. The
//! expiry phase then stages the masked timer vector, loads a count
//! predicted to expire after about one millisecond, and polls the
//! current count to zero with PM-clock brackets. LVTT stays masked
//! and IF stays clear throughout: no delivery is enabled and no EOI
//! is issued. If expiry latches a pending IRR bit that does not
//! clear, the exact baseline comparison fails and the caller retains
//! the mapping and tokens; there is no attempt to clear IRR by
//! unmasking or acknowledging an interrupt that never entered.
#[cfg(test)]
use super::pm_clock::Clock;
use super::{
    calibration::{self, Measurement, Sample},
    isr, timer,
};
#[cfg(not(test))]
use crate::arch::x86_64::pm_clock::Clock;

const MASKED: u32 = 1 << 16;
const STAGED: u32 = MASKED | 0x40;
// One nominal millisecond of PM ticks, matching Clock::wait::<1>.
const TARGET_TICKS: u64 = 3_580;
const MAX_ELAPSED: u32 = 357_954;
const MAX_POLLS: u32 = 131_072;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Expiry {
    calibration: Measurement,
    initial: u32,
    load: Sample,
    // Last positive count, first zero count, confirmed zero count.
    samples: [Sample; 3],
    elapsed_min: u64,
    elapsed_max: u64,
    pred_min: u64,
    pred_max: u64,
    polls: u32,
}

// The expiry instant lies after the last positive count read and no
// later than the first zero count read. Relative to the bracketed
// load write that bounds the elapsed PM ticks; one tick of integer
// quantization is allowed at either end, as in ADR-069. The observed
// interval must overlap the prediction and neither interval may be
// wider than 15% of the predicted lower endpoint, so a coarse or
// preempted poll cannot produce vacuous evidence.
fn assess(
    load: Sample,
    samples: [Sample; 3],
    pred_min: u64,
    pred_max: u64,
    mask: u32,
) -> Option<(u64, u64)> {
    let delta = |a: u32, b: u32| u64::from(b.wrapping_sub(a) & mask);
    let (last, zero, confirm) = (samples[0], samples[1], samples[2]);
    if last.count == 0
        || last.count > load.count
        || zero.count != 0
        || confirm.count != 0
        || !(1..=MAX_POLLS).contains(&zero.polls)
        || last.polls >= zero.polls
        || !(1..=32_768).contains(&confirm.polls)
    {
        return None;
    }
    for sample in [load, last, zero, confirm] {
        if delta(sample.before, sample.after) > pred_min / 20 {
            return None;
        }
    }
    let elapsed_min = delta(load.after, last.before).checked_sub(1)?;
    let elapsed_max = delta(load.before, zero.after).checked_add(1)?;
    let confirm_gap = delta(zero.after, confirm.before);
    if elapsed_max > u64::from(MAX_ELAPSED)
        || elapsed_min >= elapsed_max
        || (elapsed_max - elapsed_min).checked_mul(100)? > pred_min.checked_mul(15)?
        || elapsed_min > pred_max
        || elapsed_max < pred_min
        || !(TARGET_TICKS..=u64::from(MAX_ELAPSED)).contains(&confirm_gap)
    {
        return None;
    }
    Some((elapsed_min, elapsed_max))
}

#[inline(never)]
pub(super) fn probe(
    clock: Clock,
    mut pm: impl FnMut(Clock) -> u32,
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write_count: impl FnMut(u32),
    mut write_lvtt: impl FnMut(u32),
) -> Option<Expiry> {
    // A failed calibration must not stage the vector or load the
    // expiry count. The calibration probe has already stopped its
    // timer and compared the full baseline before returning.
    let calibration =
        calibration::probe(clock, &mut pm, initial, banks, &mut read, &mut write_count)?;
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
        || read(0x320) != initial[0]
    {
        return None;
    }
    let (count, pred_min, pred_max) =
        calibration::plan_one_ms(calibration.lower, calibration.upper)?;

    // Stage the masked timer vector. Both LVTT values keep the mask
    // set, so neither write can enable delivery. From here the stop
    // and restore writes are unconditional, including a bad staging
    // readback, a bad load, a stall, a reversal and a latched IRR.
    write_lvtt(STAGED);
    let staged = read(0x320);
    let mut observed = None;
    if staged == STAGED {
        let load_before = clock.read(&mut pm);
        write_count(count);
        let readback = read(0x380);
        let load_after = clock.read(&mut pm);
        if readback == count {
            observed = poll(clock, &mut pm, &mut read, count, load_before, load_after);
        }
    }
    write_count(0);
    write_lvtt(MASKED);
    let restored = timer::OFFSETS.map(&mut read);
    let after = isr::OFFSETS.map(read);
    // Exact baseline equality is the cleanup proof. A pending IRR
    // bit latched by masked expiry, any ISR activity, a changed
    // divider or a nonzero count all fail here and retain ownership
    // in the caller. No EOI is attempted: EOI clears ISR state, and
    // no interrupt has entered.
    if restored != *initial || after != *banks {
        return None;
    }
    let (load, samples, polls) = observed?;
    let Some((elapsed_min, elapsed_max)) = assess(load, samples, pred_min, pred_max, clock.mask())
    else {
        #[cfg(not(test))]
        {
            use crate::arch::x86_64::serial;
            serial::write_str("[LAPIC-EXPIRY-REJECT] pred_min=");
            serial::write_dec_u64(pred_min);
            serial::write_str(" pred_max=");
            serial::write_dec_u64(pred_max);
            let delta = |a: u32, b: u32| u64::from(b.wrapping_sub(a) & clock.mask());
            for (key, ticks) in [
                (" load_width=", delta(load.before, load.after)),
                (
                    " positive_width=",
                    delta(samples[0].before, samples[0].after),
                ),
                (" zero_width=", delta(samples[1].before, samples[1].after)),
                (
                    " confirm_width=",
                    delta(samples[2].before, samples[2].after),
                ),
                (" inner_gap=", delta(load.after, samples[0].before)),
                (" outer_gap=", delta(load.before, samples[1].after)),
                (" confirm_gap=", delta(samples[1].after, samples[2].before)),
            ] {
                serial::write_str(key);
                serial::write_dec_u64(ticks);
            }
            serial::write_str("\r\n");
        }
        return None;
    };
    Some(Expiry {
        calibration,
        initial: count,
        load,
        samples,
        elapsed_min,
        elapsed_max,
        pred_min,
        pred_max,
        polls,
    })
}

// Use exactly the same PM bracket for the poll loop and the final check.
// A separate wait-loop exit must not count as part of the MMIO read.
#[inline(never)]
fn sample_count(
    clock: Clock,
    pm: &mut impl FnMut(Clock) -> u32,
    read: &mut impl FnMut(usize) -> u32,
    polls: u32,
) -> Sample {
    Sample {
        before: clock.read(pm),
        count: read(0x390),
        after: clock.read(pm),
        polls,
    }
}

// Poll the current count with a PM bracket around every read until
// it reaches zero, then confirm it is still zero after a further
// bounded one-millisecond PM wait. No division, logging or error
// propagation happens while the expiry load is armed; the caller
// stops the timer and restores LVTT on every path out of here.
#[inline(never)]
fn poll(
    clock: Clock,
    pm: &mut impl FnMut(Clock) -> u32,
    read: &mut impl FnMut(usize) -> u32,
    initial: u32,
    load_before: u32,
    load_after: u32,
) -> Option<(Sample, [Sample; 3], u32)> {
    let mask = clock.mask();
    let load = Sample {
        before: load_before,
        count: initial,
        after: load_after,
        polls: 0,
    };
    let mut previous = initial;
    let mut last_positive = None;
    let mut first_zero = None;
    let mut polls = 0;
    for poll in 1..=MAX_POLLS {
        let sample = sample_count(clock, pm, read, poll);
        let Sample { count, after, .. } = sample;
        polls = poll;
        if count > previous || after.wrapping_sub(load_before) & mask > MAX_ELAPSED {
            return None;
        }
        if count == 0 {
            first_zero = Some(sample);
            break;
        }
        last_positive = Some(sample);
        previous = count;
    }
    let last_positive = last_positive?;
    let first_zero = first_zero?;
    // One-shot expiry must not reload. Wait a further nominal
    // millisecond of PM time and require the count to stay at zero.
    let window = clock.wait::<1>(first_zero.after, pm)?;
    let confirm = sample_count(clock, pm, read, window.polls);
    // Keep the entire delay in the gap check. Explicitly reject a
    // backwards PM step between the wait endpoint and the fresh sample.
    if confirm.count != 0 || confirm.before.wrapping_sub(window.end) & mask > MAX_ELAPSED {
        return None;
    }
    Some((load, [last_positive, first_zero, confirm], polls))
}

#[cfg(not(test))]
impl Expiry {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        self.calibration.report();
        serial::write_str("[APIC-LIVE-EXPIRY-LOAD] lvtt=0x10040 initial=");
        serial::write_dec_u64(u64::from(self.initial));
        for (key, value) in [(" before=", self.load.before), (" after=", self.load.after)] {
            serial::write_str(key);
            serial::write_dec_u64(u64::from(value));
        }
        serial::write_str(" pred_min_pm=");
        serial::write_dec_u64(self.pred_min);
        serial::write_str(" pred_max_pm=");
        serial::write_dec_u64(self.pred_max);
        serial::write_str("\r\n");
        for (i, s) in self.samples.iter().enumerate() {
            serial::write_str("[APIC-LIVE-EXPIRY-SAMPLE] index=");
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
        serial::write_str("[APIC-LIVE-EXPIRY-RESULT] masked=1 vector=64 initial=");
        serial::write_dec_u64(u64::from(self.initial));
        serial::write_str(" reference_hz=3579545 elapsed_min_pm=");
        serial::write_dec_u64(self.elapsed_min);
        serial::write_str(" elapsed_max_pm=");
        serial::write_dec_u64(self.elapsed_max);
        serial::write_str(" pred_min_pm=");
        serial::write_dec_u64(self.pred_min);
        serial::write_str(" pred_max_pm=");
        serial::write_dec_u64(self.pred_max);
        serial::write_str(" polls=");
        serial::write_dec_u64(u64::from(self.polls));
        serial::write_str(
            " count_writes=4 lvtt_writes=2 stopped=1 restored=1 irr_pending=0 isr_active=0 hardware_eoi=0\r\n",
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
    // Synthetic calibration rate is about 1e9 counts/s, so the plan
    // load is 1,000,037 and the predicted expiry is 3,579..=3,580 PM
    // ticks after the load write.
    const INITIAL: u32 = 1_000_037;
    const EXP_PM: [u32; 11] = [
        28648, 28650, // load bracket
        28652, 28654, // positive poll
        32228, 32230, // last positive poll
        32232, 32234, // first zero poll
        35814, 35815, 35816, // wait end, confirm bracket start and end
    ];
    const EXP_COUNTS: [u32; 3] = [900_000, 100, 0];

    // An explicit device transcript catches register reordering, a
    // missing stop or LVTT restore, and an expiry load after a bad
    // staging readback even if the measurement was already bad.
    fn exercise(
        width: u8,
        staged: u32,
        readback: u32,
        counts: &[u32],
        pm: &[u32],
        fault: Option<usize>,
    ) -> Option<Expiry> {
        let mut reads = vec![(0x320, IDLE[0]), (0x380, calibration::LOAD)];
        reads.extend(CAL_COUNTS.iter().map(|&v| (0x390, v)));
        let restoration = |fault: Option<usize>| {
            timer::OFFSETS
                .into_iter()
                .zip(IDLE)
                .chain(isr::OFFSETS.into_iter().zip([0; 8]))
                .enumerate()
                .map(move |(i, (off, v))| (off, v ^ u32::from(Some(i) == fault)))
        };
        reads.extend(restoration(None));
        reads.push((0x320, IDLE[0]));
        reads.push((0x320, staged));
        let mut count_writes = vec![calibration::LOAD, 0];
        if staged == STAGED {
            reads.push((0x380, readback));
            if readback == INITIAL {
                reads.extend(counts.iter().map(|&v| (0x390, v)));
                if counts.last() == Some(&0) {
                    reads.push((0x390, 0));
                }
            }
            count_writes.extend([INITIAL, 0]);
        } else {
            count_writes.push(0);
        }
        reads.extend(restoration(fault));
        let mut io = reads.into_iter();
        let mut stream = CAL_PM.iter().chain(pm).copied();
        let mut expected_counts = count_writes.into_iter();
        let mut expected_lvtt = [STAGED, MASKED].into_iter();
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
            |v| assert_eq!(Some(v), expected_counts.next()),
            |v| assert_eq!(Some(v), expected_lvtt.next()),
        );
        assert!(io.next().is_none() && stream.next().is_none());
        assert!(expected_counts.next().is_none() && expected_lvtt.next().is_none());
        value
    }

    fn good(width: u8, offset: u32) -> Option<Expiry> {
        // Shift every PM value so the same transcript crosses the
        // counter wrap at either width. The clock masks on read.
        let pm: Vec<u32> = CAL_PM
            .iter()
            .chain(&EXP_PM)
            .map(|x| x.wrapping_sub(offset))
            .collect();
        // Reuse the transcript builder with pre-shifted PM values by
        // splitting the stream back into calibration and expiry.
        let mut reads = vec![(0x320, IDLE[0]), (0x380, calibration::LOAD)];
        reads.extend(CAL_COUNTS.iter().map(|&v| (0x390, v)));
        let restoration = |fault: Option<usize>| {
            timer::OFFSETS
                .into_iter()
                .zip(IDLE)
                .chain(isr::OFFSETS.into_iter().zip([0; 8]))
                .enumerate()
                .map(move |(i, (off, v))| (off, v ^ u32::from(Some(i) == fault)))
        };
        reads.extend(restoration(None));
        reads.push((0x320, IDLE[0]));
        reads.push((0x320, STAGED));
        reads.push((0x380, INITIAL));
        reads.extend(EXP_COUNTS.iter().map(|&v| (0x390, v)));
        reads.push((0x390, 0));
        reads.extend(restoration(None));
        let mut io = reads.into_iter();
        let mut stream = pm.into_iter();
        let mut expected_counts = [calibration::LOAD, 0, INITIAL, 0].into_iter();
        let mut expected_lvtt = [STAGED, MASKED].into_iter();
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
            |v| assert_eq!(Some(v), expected_counts.next()),
            |v| assert_eq!(Some(v), expected_lvtt.next()),
        );
        assert!(io.next().is_none() && stream.next().is_none());
        value
    }

    #[test]
    fn masked_expiry_matches_prediction_across_pm_wrap() {
        for width in [24, 32] {
            for offset in [0, 1, 2, 28646, 32234, 35816] {
                let e = good(width, offset).unwrap();
                assert_eq!(e.initial, INITIAL);
                assert_eq!((e.pred_min, e.pred_max), (3579, 3580));
                assert_eq!((e.elapsed_min, e.elapsed_max), (3577, 3587));
                assert_eq!(e.polls, 3);
                assert_eq!(e.samples[2].count, 0);
            }
        }
    }

    #[test]
    fn plan_and_assessment_round_outward() {
        assert_eq!(
            calibration::plan_one_ms(999_910_543, 1_000_015_411),
            Some((INITIAL, 3579, 3580))
        );
        assert_eq!(calibration::plan_one_ms(0, 1), None);
        assert_eq!(calibration::plan_one_ms(1_000_000_000, 1_100_000_000), None);
        let load = Sample {
            before: 100,
            count: INITIAL,
            after: 102,
            polls: 0,
        };
        let samples = [
            Sample {
                before: 3678,
                count: 100,
                after: 3680,
                polls: 2,
            },
            Sample {
                before: 3682,
                count: 0,
                after: 3684,
                polls: 3,
            },
            Sample {
                before: 7264,
                count: 0,
                after: 7266,
                polls: 1,
            },
        ];
        assert_eq!(
            assess(load, samples, 3578, 3580, 0x00ff_ffff),
            Some((3575, 3585))
        );
        // Expiry observed entirely before the prediction rejects.
        let mut early = samples;
        early[0].before -= 1000;
        early[0].after -= 1000;
        early[1].before -= 1000;
        early[1].after -= 1000;
        assert_eq!(assess(load, early, 3578, 3580, 0x00ff_ffff), None);
    }

    #[test]
    fn stop_and_restore_on_bad_stage_load_stall_reversal_or_fault() {
        // Bad staging readback: no expiry load, still stop + restore.
        assert!(exercise(24, MASKED, INITIAL, &[], &[], None).is_none());
        assert!(exercise(24, STAGED | 1, INITIAL, &[], &[], None).is_none());
        // Bad initial-count readback: stop + restore, no polling.
        assert!(exercise(24, STAGED, 0, &[], &EXP_PM[..2], None).is_none());
        // Count increases again: reversal rejects after cleanup.
        assert!(exercise(24, STAGED, INITIAL, &[900_000, 900_001], &EXP_PM[..6], None,).is_none());
        // Expiry far too early for the calibrated prediction.
        assert!(exercise(
            24,
            STAGED,
            INITIAL,
            &[100, 0],
            &[28648, 28650, 28748, 28750, 28752, 28754, 32334, 32335, 32336],
            None,
        )
        .is_none());
        // Any restoration drift, including a latched IRR bank
        // (timer words 4..12) or ISR activity, rejects.
        for i in 0..20 {
            assert!(exercise(32, STAGED, INITIAL, &EXP_COUNTS, &EXP_PM, Some(i)).is_none());
        }
    }

    #[test]
    fn confirmation_brackets_only_mmio_and_rejects_reversals_or_stalls() {
        let mut times = EXP_PM;
        times[9] += 500;
        times[10] += 500;
        let result = exercise(24, STAGED, INITIAL, &EXP_COUNTS, &times, None).unwrap();
        assert_eq!(result.samples[2].before, times[9]);
        times[10] += 200;
        assert!(exercise(24, STAGED, INITIAL, &EXP_COUNTS, &times, None).is_none());
        // A backwards jump can still leave the overall gap above the floor.
        times[8] = times[9] + 1;
        times[10] = times[9] + 1;
        assert!(exercise(24, STAGED, INITIAL, &EXP_COUNTS, &times, None).is_none());
        times[8] = EXP_PM[8];
        times[9] += MAX_ELAPSED;
        times[10] = times[9] + 1;
        assert!(exercise(32, STAGED, INITIAL, &EXP_COUNTS, &times, None).is_none());
    }

    #[test]
    fn stall_exhausts_poll_budget_and_still_cleans_up() {
        // PM time advances two ticks per poll bracket but the count
        // never reaches zero before the elapsed cap rejects it.
        let mut pm = vec![28648, 28650];
        let mut counts = Vec::new();
        for i in 0..MAX_POLLS {
            let before = 28652 + i;
            pm.extend([before, before]);
            counts.push(INITIAL - i);
        }
        assert!(exercise(32, STAGED, INITIAL, &counts, &pm, None).is_none());
    }
}
