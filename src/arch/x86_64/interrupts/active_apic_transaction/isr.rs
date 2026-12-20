// SPDX-License-Identifier: MIT OR Apache-2.0
//! Decode the xAPIC ISR without retaining a mapping or granting EOI authority.

pub(crate) const OFFSETS: [usize; 8] = [0x100, 0x110, 0x120, 0x130, 0x140, 0x150, 0x160, 0x170];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InService {
    Idle,
    Single(u8),
    Multiple,
}

impl InService {
    pub(crate) fn decode(words: &[u32; 8]) -> Self {
        let mut state = Self::Idle;
        for (bank, &word) in words.iter().enumerate() {
            if word == 0 {
                continue;
            }
            // Even a lower-priority second bit disqualifies the idle baseline.
            if state != Self::Idle || !word.is_power_of_two() {
                return Self::Multiple;
            }
            state = Self::Single((bank * 32 + word.trailing_zeros() as usize) as u8);
        }
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banks_are_aligned_and_cover_all_vectors() {
        assert_eq!(InService::decode(&[0; 8]), InService::Idle);
        for vector in 0..=255usize {
            let mut words = [0; 8];
            assert_eq!(OFFSETS[vector / 32], 0x100 + 16 * (vector / 32));
            words[vector / 32] = 1 << (vector % 32);
            assert_eq!(InService::decode(&words), InService::Single(vector as u8));
        }
    }

    #[test]
    fn two_active_vectors_never_look_like_a_single_timer() {
        for first in 0..256 {
            for second in first + 1..256 {
                let mut words = [0; 8];
                for bit in [first, second] {
                    words[bit / 32] |= 1 << (bit % 32);
                }
                assert_eq!(InService::decode(&words), InService::Multiple);
            }
        }
        assert_eq!(InService::decode(&[u32::MAX; 8]), InService::Multiple);
    }
}
