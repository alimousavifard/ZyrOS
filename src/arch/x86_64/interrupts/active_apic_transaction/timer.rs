// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-04. Pure decoding of an idle q35 timer and its pending requests.

pub(crate) const OFFSETS: [usize; 12] = [
    0x320, 0x380, 0x390, 0x3e0, // LVTT, initial count, current count, divider
    0x200, 0x210, 0x220, 0x230, 0x240, 0x250, 0x260, 0x270, // IRR
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum State {
    Idle(u8),
    UnexpectedLvt,
    Running,
    InvalidDivider,
    Pending,
}

pub(crate) fn decode(words: &[u32; 12]) -> State {
    // Check the entire q35 reset value, including mode, delivery and vector.
    if words[0] != 1 << 16 {
        return State::UnexpectedLvt;
    }
    if words[1] != 0 || words[2] != 0 {
        return State::Running;
    }
    // TDCR uses bits 3, 1 and 0. Encoding 0b1011 selects divide by one.
    let divisor = match words[3] {
        0 => 2,
        1 => 4,
        2 => 8,
        3 => 16,
        8 => 32,
        9 => 64,
        10 => 128,
        11 => 1,
        _ => return State::InvalidDivider,
    };
    if words[4..].iter().any(|&word| word != 0) {
        return State::Pending;
    }
    State::Idle(divisor)
}

#[cfg(test)]
mod tests {
    use super::*;
    const IDLE: [u32; 12] = [0x10000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    #[test]
    fn exact_register_order_and_all_divisors() {
        assert_eq!(&OFFSETS[..4], &[0x320, 0x380, 0x390, 0x3e0]);
        for bank in 0..8 {
            assert_eq!(OFFSETS[bank + 4], 0x200 + 16 * bank);
        }
        for (i, divisor) in [2, 4, 8, 16, 32, 64, 128, 1].into_iter().enumerate() {
            let mut words = IDLE;
            words[3] = ((i & 3) | ((i & 4) << 1)) as u32;
            assert_eq!(decode(&words), State::Idle(divisor));
            for bit in 0..32 {
                if (1 << bit) & 0xb == 0 {
                    let mut bad = words;
                    bad[3] |= 1 << bit;
                    assert_eq!(decode(&bad), State::InvalidDivider);
                }
            }
        }
    }

    #[test]
    fn reject_lvt_drift_and_nonzero_counts() {
        for slot in 0..3 {
            for bit in 0..32 {
                let mut words = IDLE;
                words[slot] ^= 1 << bit;
                assert_eq!(
                    decode(&words),
                    if slot == 0 {
                        State::UnexpectedLvt
                    } else {
                        State::Running
                    }
                );
            }
        }
    }

    #[test]
    fn every_pending_vector_blocks_the_probe() {
        for vector in 0..256 {
            let mut words = IDLE;
            words[4 + vector / 32] = 1 << (vector % 32);
            assert_eq!(decode(&words), State::Pending);
        }
    }
}
