// SPDX-License-Identifier: MIT OR Apache-2.0
//! Single-BSP takeover of the specific masked OVMF timer handoff.
//! Use only after permanent APIC publication, before calibration and with IF=0.
//! No attempt to resume firmware or unmask a vector on failure.

const LVTT: usize = 0x320;
const INITIAL: usize = 0x380;
const CURRENT: usize = 0x390;
const DIVIDER: usize = 0x3e0;
const MASK: u32 = 1 << 16;
const OVMF_LVTT: u32 = MASK | (1 << 17) | 0x20;
const LOAD: u32 = 10_000_000;
const DIVIDE_BY_ONE: u32 = 0xb;
const OVMF_DELIVERY: [u32; 7] = [0x1ff, 0, MASK, MASK, 0x10700, 0x10400, MASK];

/// Only the current count may change between observations. All ISR and IRR
/// banks must be empty. The caller re-samples the complete timer and ISR for
/// the normal, strict calibration probe after a successful stop.
pub(crate) fn stop_masked_periodic(
    timer: &[u32; 12],
    isr: &[u32; 8],
    delivery: &[u32; 7],
    mut read: impl FnMut(usize) -> u32,
    mut write: impl FnMut(usize, u32),
) -> bool {
    if timer[0] != OVMF_LVTT
        || timer[1] != LOAD
        || timer[2] > LOAD
        || timer[3] != DIVIDE_BY_ONE
        || timer[4..] != [0; 8]
        || *isr != [0; 8]
        || *delivery != OVMF_DELIVERY
        || read(DIVIDER) != DIVIDE_BY_ONE
        || read(INITIAL) != LOAD
        || read(LVTT) != OVMF_LVTT
    {
        return false;
    }
    write(INITIAL, 0);
    if read(INITIAL) != 0 || read(CURRENT) != 0 || read(LVTT) != OVMF_LVTT {
        return false;
    }
    write(LVTT, MASK);
    read(LVTT) == MASK
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const HANDOFF: [u32; 12] = [OVMF_LVTT, LOAD, 42, DIVIDE_BY_ONE, 0, 0, 0, 0, 0, 0, 0, 0];

    #[test]
    fn rejects_unknown_or_pending_state_before_io() {
        let reject = |timer, isr, delivery| {
            assert!(!stop_masked_periodic(
                &timer,
                &isr,
                &delivery,
                |_| panic!("unexpected read"),
                |_, _| panic!("unexpected write"),
            ));
        };
        for i in 0..12 {
            let mut timer = HANDOFF;
            timer[i] = if i == 2 { LOAD + 1 } else { timer[i] ^ 1 };
            reject(timer, [0; 8], OVMF_DELIVERY);
        }
        let mut unmasked = HANDOFF;
        unmasked[0] &= !MASK;
        reject(unmasked, [0; 8], OVMF_DELIVERY);
        for i in 0..8 {
            let mut isr = [0; 8];
            isr[i] = 1;
            reject(HANDOFF, isr, OVMF_DELIVERY);
        }
        for i in 0..7 {
            let mut delivery = OVMF_DELIVERY;
            delivery[i] ^= 1;
            reject(HANDOFF, [0; 8], delivery);
        }
    }

    #[test]
    fn verify_every_read_and_never_unmask() {
        let reads = [
            (DIVIDER, DIVIDE_BY_ONE),
            (INITIAL, LOAD),
            (LVTT, OVMF_LVTT),
            (INITIAL, 0),
            (CURRENT, 0),
            (LVTT, OVMF_LVTT),
            (LVTT, MASK),
        ];
        for fault in 0..=reads.len() {
            let mut index = 0;
            let writes = RefCell::new(Vec::new());
            let result = stop_masked_periodic(
                &HANDOFF,
                &[0; 8],
                &OVMF_DELIVERY,
                |offset| {
                    let (expected, value) = reads[index];
                    assert_eq!(offset, expected);
                    assert_eq!(writes.borrow().len(), index / 3);
                    index += 1;
                    value ^ u32::from(index - 1 == fault)
                },
                |offset, value| writes.borrow_mut().push((offset, value)),
            );
            assert_eq!(result, fault == reads.len());
            assert_eq!(index, (fault + 1).min(reads.len()));
            assert_eq!(
                writes.into_inner(),
                [(INITIAL, 0), (LVTT, MASK)][..fault / 3]
            );
        }
    }
}
