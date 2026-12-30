// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded bus-zero controller inventory. The transport exposes config reads
//! only. No BAR probing, bridge traversal, command writes or device activation.

#[derive(Default, Debug, Eq, PartialEq)]
pub(crate) struct Controllers {
    pub(crate) count: u16,
    pub(crate) first: Option<(u8, u8, u32)>,
}

#[derive(Default, Debug, Eq, PartialEq)]
pub(crate) struct Inventory {
    pub(crate) ahci: Controllers,
    pub(crate) nvme: Controllers,
    pub(crate) xhci: Controllers,
}

fn present(id: u32) -> bool {
    // Skip absent, invalid and Configuration Request Retry responses.
    id != 0xffff_0001 && !matches!(id as u16, 0 | 0xffff)
}

pub(crate) fn scan(mut read: impl FnMut(u64, u64, u64) -> u32) -> Inventory {
    let mut found = Inventory::default();
    for slot in 0..32 {
        let id0 = read(slot, 0, 0);
        if !present(id0) {
            continue;
        }
        let header0 = read(slot, 0, 0x0c);
        if header0 == u32::MAX {
            continue;
        }
        let functions = if header0 & (1 << 23) == 0 { 1 } else { 8 };
        for function in 0..functions {
            let (id, header) = if function == 0 {
                (id0, header0)
            } else {
                let id = read(slot, function, 0);
                if !present(id) {
                    continue;
                }
                (id, read(slot, function, 0x0c))
            };
            // Only a type-zero endpoint can be one of these controllers.
            if header & (0x7f << 16) != 0 {
                continue;
            }
            let group = match read(slot, function, 8) >> 8 {
                0x01_06_01 => &mut found.ahci,
                0x01_08_02 => &mut found.nvme,
                0x0c_03_30 => &mut found.xhci,
                _ => continue,
            };
            // At most 32 * 8 functions, including multifunction slot zero.
            group.count += 1;
            group.first.get_or_insert((slot as u8, function as u8, id));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absence_invalid_vendor_and_retry_do_not_trigger_more_reads() {
        let mut reads = 0;
        let result = scan(|slot, function, offset| {
            assert_eq!((function, offset), (0, 0));
            reads += 1;
            [0, 0xabcd_ffff, 0xffff_0001, u32::MAX][slot as usize % 4]
        });
        assert_eq!(reads, 32);
        assert_eq!(result, Inventory::default());
    }

    #[test]
    fn sparse_functions_and_unsupported_programming_interfaces() {
        let result = scan(|slot, function, offset| {
            assert!(matches!(offset, 0 | 8 | 12));
            assert!(slot == 31 || function == 0);
            match (slot, function, offset) {
                (31, 0, 12) => 0x0081_0000, // multifunction bridge
                (31, 0, 8) => panic!("bridge class read"),
                (31, 1..=5, 0) => u32::MAX,
                (31, 6, 8) => 0x0106_01ff,
                (31, 7, 8) => 0x0108_0201,
                (1, 0, 8) => 0x0c03_3000,
                (2, 0, 8) => 0x0c03_2000, // EHCI
                (3, 0, 8) => 0x0108_0100, // NVMHCI
                (4, 0, 8) => 0x0106_0000, // vendor-specific SATA
                (5, 0, 8) => 0x0106_0100,
                (6, 0, 12) => u32::MAX,
                (6, 0, 8) => panic!("invalid header"),
                (_, _, 0) => 0x1234_8086,
                _ => 0,
            }
        });
        assert_eq!(result.ahci.count, 2);
        assert_eq!(result.ahci.first, Some((5, 0, 0x1234_8086)));
        assert_eq!(result.nvme.count, 1);
        assert_eq!(result.nvme.first, Some((31, 7, 0x1234_8086)));
        assert_eq!(result.xhci.count, 1);
        assert_eq!(result.xhci.first, Some((1, 0, 0x1234_8086)));
    }

    #[test]
    fn all_256_endpoints_fit_and_only_identity_registers_are_read() {
        let mut reads = 0;
        let result = scan(|slot, function, offset| {
            assert!(slot < 32 && function < 8);
            reads += 1;
            match offset {
                0 => 0x1234_8086,
                12 => 0x0080_0000,
                8 => 0x0108_0200,
                _ => panic!("unexpected register"),
            }
        });
        assert_eq!(reads, 768);
        assert_eq!(result.nvme.count, 256);
        assert_eq!(result.nvme.first, Some((0, 0, 0x1234_8086)));
    }
}
