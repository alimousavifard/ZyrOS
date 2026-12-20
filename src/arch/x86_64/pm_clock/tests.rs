// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;

const GAS: Gas = Gas {
    space: 1,
    bits: 32,
    offset: 0,
    access: 0,
    address: 0x608,
};

pub(crate) fn clock(width: u8) -> Clock {
    Clock::select(false, width, 0x608, 4, Some(GAS)).unwrap()
}

#[test]
fn require_an_exact_io_resource_before_sampling() {
    for width in [24, 32] {
        let valid = clock(width);
        assert_eq!(valid.port, 0x608);
        assert_eq!(Clock::select(false, width, 0x608, 4, None), Some(valid));
        assert_eq!(
            Clock::select(false, width, 0x608, 4, Some(Gas { access: 3, ..GAS })),
            Some(valid)
        );
        assert_eq!(Clock::select(true, width, 0x608, 4, None), None);
    }
    for value in 0..=255u8 {
        assert_eq!(
            Clock::select(false, value, 0x608, 4, None).is_some(),
            matches!(value, 24 | 32)
        );
        assert_eq!(
            Clock::select(false, 24, 0x608, value, None).is_some(),
            value == 4
        );
        for (gas, ok) in [
            (
                Gas {
                    space: value,
                    ..GAS
                },
                value == 1,
            ),
            (Gas { bits: value, ..GAS }, value == 32),
            (
                Gas {
                    access: value,
                    ..GAS
                },
                matches!(value, 0 | 3),
            ),
            (
                Gas {
                    offset: value,
                    ..GAS
                },
                value == 0,
            ),
        ] {
            assert_eq!(Clock::select(false, 24, 0x608, 4, Some(gas)).is_some(), ok);
        }
    }
    for bit in 0..64 {
        let bad = Gas {
            address: GAS.address ^ (1 << bit),
            ..GAS
        };
        assert_eq!(Clock::select(false, 24, 0x608, 4, Some(bad)), None);
        if bit < 32 {
            assert_eq!(Clock::select(false, 24, bad.address as u32, 4, None), None);
        }
    }
}

#[test]
fn every_wrap_position_in_both_windows() {
    // Includes wrap on the boundary and on either side of the middle sample.
    for width in [24, 32] {
        let clock = clock(width);
        let modulus = 1u64 << width;
        for distance in 1..=7160 {
            let start = modulus - distance;
            let mut next = start;
            let (a, b, c) = clock
                .sample(|resource| {
                    assert_eq!(resource.port, 0x608);
                    let raw = next % modulus;
                    next += 3580;
                    raw as u32
                })
                .unwrap();
            assert_eq!(a, start as u32);
            assert_eq!(u64::from(b.end), (start + 3580) % modulus);
            assert_eq!(u64::from(c.end), (start + 7160) % modulus);
            assert_eq!((b.ticks, c.ticks, b.polls, c.polls), (3580, 3580, 1, 1));
        }
    }
}

#[test]
fn ignores_only_unused_high_bits_and_accumulates_short_steps() {
    let raw = [0xaa000000, 0xff000000, 0x01000001, 0x88000dfc, 0x10001bf8];
    let mut stream = raw.into_iter();
    let (a, b, c) = clock(24).sample(|_| stream.next().unwrap()).unwrap();
    assert_eq!((a, b.end, c.end, b.polls, c.polls), (0, 3580, 7160, 3, 1));
    assert!(clock(32).sample(|_| 0).is_none());
    assert!(clock(32).window(0, &mut |_| 0xff000000).is_none());
}

#[test]
fn stalled_first_or_second_window_has_a_finite_read_budget() {
    for width in [24, 32] {
        let mut calls = 0;
        let sample = clock(width).sample(|_| {
            calls += 1;
            if calls <= MAX_POLLS {
                0
            } else {
                3580
            }
        });
        assert_eq!(sample, None);
        assert_eq!(calls, 1 + 2 * MAX_POLLS);
        let mut n = 0;
        let w = clock(width)
            .window(0, &mut |_| {
                n += 1;
                if n == MAX_POLLS {
                    3580
                } else {
                    0
                }
            })
            .unwrap();
        assert_eq!(w.polls, MAX_POLLS);
    }
}

#[test]
fn reject_reversal_recovery_and_oversized_jumps() {
    for width in [24, 32] {
        for bad in [
            [100, 200, 199, 3800],
            [0, 1, 357955, 357956],
            [0, 3580, 3579, 7160],
        ] {
            let mut stream = bad.into_iter();
            assert!(clock(width).sample(|_| stream.next().unwrap()).is_none());
            assert_eq!(stream.len(), 1);
        }
        assert_eq!(
            clock(width).window(0, &mut |_| 357954).unwrap().ticks,
            357954
        );
    }
}
