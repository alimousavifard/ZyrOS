// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-07. The caller owns the verified q35 UC page with IF clear.
use super::{isr, timer};

const MASKED: u32 = 1 << 16;
const STAGED: u32 = MASKED | 0x40;

// The only write capability supplied by the caller targets LVTT. Both
// writes keep the mask set. Never change the count or the divider.
#[inline(never)]
pub(super) fn probe(
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write_lvt: impl FnMut(u32),
) -> bool {
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
    {
        return false;
    }

    // No logging, branches or fallible checks before the restore. Even
    // a rejected staging read must be followed by a masked reset.
    write_lvt(STAGED);
    let staged = read(0x320);
    write_lvt(MASKED);
    let restored = timer::OFFSETS.map(&mut read);
    let final_isr = isr::OFFSETS.map(read);
    staged == STAGED && restored == *initial && final_isr == *banks
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn exercise(divider: u32, fault: Option<(usize, u32)>) -> bool {
        let mut words = [0; 12];
        words[0] = MASKED;
        words[3] = divider;
        let events = RefCell::new(Vec::new());
        let mut index = 0;
        let passed = probe(
            &words,
            &[0; 8],
            |offset| {
                events.borrow_mut().push((offset, None));
                let value = match index {
                    0 => STAGED,
                    1 => MASKED,
                    4 => divider,
                    _ => 0,
                };
                let delta = fault.filter(|&(i, _)| i == index).map_or(0, |(_, d)| d);
                index += 1;
                value ^ delta
            },
            |v| events.borrow_mut().push((0x320, Some(v))),
        );
        let mut expected = vec![
            (0x320, Some(0x10040)),
            (0x320, None),
            (0x320, Some(0x10000)),
        ];
        expected.extend(
            timer::OFFSETS
                .into_iter()
                .chain(isr::OFFSETS)
                .map(|o| (o, None)),
        );
        assert_eq!(events.into_inner(), expected);
        passed
    }

    #[test]
    fn masked_round_trip_preserves_each_divider() {
        for divider in [0, 1, 2, 3, 8, 9, 10, 11] {
            assert!(exercise(divider, None));
        }
    }

    #[test]
    fn always_restore_then_reject_any_readback_drift() {
        for i in 0..21 {
            for bit in 0..32 {
                assert!(!exercise(0, Some((i, 1 << bit))));
            }
        }
    }

    #[test]
    fn invalid_inputs_cannot_touch_the_device() {
        for i in 0..20 {
            let mut words = [0; 12];
            words[0] = MASKED;
            let mut banks = [0; 8];
            if i < 12 {
                words[i] ^= 1 << 31;
            } else {
                banks[i - 12] = 1;
            }
            assert!(!probe(&words, &banks, |_| panic!(), |_| panic!()));
        }
    }
}
