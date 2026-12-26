// SPDX-License-Identifier: MIT OR Apache-2.0
const PAGE_BYTES: u64 = 4096;
pub fn ring_slot(index: u16, size: u16) -> u64 {
    u64::from(index % size)
}
pub fn avail_offset(queue_size: u16) -> u64 {
    u64::from(queue_size) * 16
}

pub fn used_offset(queue_size: u16) -> u64 {
    let after_avail = avail_offset(queue_size) + 6 + u64::from(queue_size) * 2;
    (after_avail + PAGE_BYTES - 1) & !(PAGE_BYTES - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_layout() {
        for n in [8, 16, 32, 64, 128, 256] {
            assert!(avail_offset(n) + 6 + 2 * u64::from(n) <= used_offset(n));
            assert!(used_offset(n) + 6 + 8 * u64::from(n) <= 4 * PAGE_BYTES);
            assert_eq!(ring_slot(u16::MAX, n), u64::from(n - 1));
            assert_eq!(ring_slot(u16::MAX.wrapping_add(1), n), 0);
        }
        assert_eq!((avail_offset(256), used_offset(256)), (4096, 8192));
    }
}
