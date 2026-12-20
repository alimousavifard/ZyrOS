// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-08. Only the initial count can be written. LVTT stays masked.
use super::{isr, timer};

pub(super) const LOAD: u32 = 0x7fff_ffff;
const LIMIT: u8 = 64;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Progress {
    pub first: u32,
    pub last: u32,
    pub samples: u8,
}

// A bound on MMIO operations, independent of any clock rate.
#[inline(never)]
pub(super) fn probe(
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write_count: impl FnMut(u32),
) -> Option<Progress> {
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
        || read(0x320) != initial[0]
    {
        return None;
    }

    // No early return, logging or allocation between load and stop. A
    // failed load, stalled counter or unexpected expiry still gets a zero.
    write_count(LOAD);
    let loaded = read(0x380);
    let first = read(0x390);
    let mut last = first;
    let mut samples = 1;
    while loaded == LOAD && first > 0 && first <= LOAD && last == first && samples < LIMIT {
        last = read(0x390);
        samples += 1;
    }
    write_count(0);
    let restored = timer::OFFSETS.map(&mut read);
    let after = isr::OFFSETS.map(read);
    if loaded != LOAD
        || last == 0
        || last >= first
        || first > LOAD
        || restored != *initial
        || after != *banks
    {
        return None;
    }
    Some(Progress {
        first,
        last,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    const BASE: [u32; 12] = [0x10000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    fn run(
        divider: u32,
        loaded: u32,
        counts: &[u32],
        fault: Option<(usize, u32)>,
    ) -> Option<Progress> {
        let mut words = BASE;
        words[3] = divider;
        let mut reads = vec![(0x320, BASE[0]), (0x380, loaded)];
        reads.extend(counts.iter().map(|&v| (0x390, v)));
        for (i, (offset, value)) in timer::OFFSETS
            .into_iter()
            .zip(words)
            .chain(isr::OFFSETS.into_iter().zip([0; 8]))
            .enumerate()
        {
            let delta = fault.filter(|&(index, _)| index == i).map_or(0, |(_, d)| d);
            reads.push((offset, value ^ delta));
        }
        let mut expected = reads
            .iter()
            .map(|&(offset, _)| (offset, None))
            .collect::<Vec<_>>();
        expected.insert(1, (0x380, Some(LOAD)));
        expected.insert(3 + counts.len(), (0x380, Some(0)));
        let actual = RefCell::new(Vec::new());
        let mut iter = reads.into_iter();
        let result = probe(
            &words,
            &[0; 8],
            |o| {
                actual.borrow_mut().push((o, None));
                let (expected, value) = iter.next().unwrap();
                assert_eq!(o, expected);
                value
            },
            |v| actual.borrow_mut().push((0x380, Some(v))),
        );
        assert_eq!(actual.into_inner(), expected);
        result
    }

    #[test]
    fn reject_without_writing_on_invalid_baseline_or_mask_change() {
        for index in 0..20 {
            let mut words = BASE;
            let mut banks = [0; 8];
            if index < 12 {
                words[index] ^= 1 << 31;
            } else {
                banks[index - 12] = 1;
            }
            assert!(probe(&words, &banks, |_| panic!(), |_| panic!()).is_none());
        }
        for bit in 0..32 {
            assert!(probe(
                &BASE,
                &[0; 8],
                |o| {
                    assert_eq!(o, 0x320);
                    BASE[0] ^ (1 << bit)
                },
                |_| panic!()
            )
            .is_none());
        }
    }

    #[test]
    fn progress_must_be_strict_and_bounded() {
        for divider in [0, 1, 2, 3, 8, 9, 10, 11] {
            for n in 2..=64 {
                let mut samples = vec![LOAD; n];
                samples[n - 1] = LOAD - 1;
                assert_eq!(
                    run(divider, LOAD, &samples, None),
                    Some(Progress {
                        first: LOAD,
                        last: LOAD - 1,
                        samples: n as u8
                    })
                );
            }
        }
        for counts in [&[0][..], &[LOAD + 1], &[5, 6], &[1, 0], &[LOAD; 64]] {
            assert_eq!(run(0, LOAD, counts, None), None);
        }
    }

    #[test]
    fn stop_before_rejecting_bad_load_or_final_words() {
        for bit in 0..32 {
            assert!(run(0, LOAD ^ (1 << bit), &[8], None).is_none());
            for i in 0..20 {
                assert!(run(0, LOAD, &[8, 7], Some((i, 1 << bit))).is_none());
            }
        }
    }
}
