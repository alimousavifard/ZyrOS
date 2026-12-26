// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::arch::x86_64::port_io::{port_in32, port_out32};
/// PCI configuration mechanism #1 read (0xCF8/0xCFC),
/// bus 0 only, dword-aligned offsets.
fn pci_read(device: u64, function: u64, offset: u64) -> u32 {
    let address = 0x8000_0000u32
        | ((device as u32) << 11)
        | ((function as u32) << 8)
        | (offset as u32 & 0xfc);
    port_out32(0xcf8, address);
    port_in32(0xcfc)
}

fn pci_write(device: u64, function: u64, offset: u64, value: u32) {
    let address = 0x8000_0000u32
        | ((device as u32) << 11)
        | ((function as u32) << 8)
        | (offset as u32 & 0xfc);
    port_out32(0xcf8, address);
    port_out32(0xcfc, value);
}

/// Bounded scan for one legacy virtio function
/// (vendor 0x1af4, `wanted` legacy device id,
/// `modern` modern-only id). Returns the device
/// number and I/O BAR base with I/O space, bus mastering
/// and INTx-disable set and read back. `Err(detail)`
/// classes absence (0), modern-only (`modern`) and a bad
/// BAR/command readback (device number).
pub(crate) fn pci_find_virtio(wanted: u32, modern: u32) -> Result<(u64, u16), u64> {
    let mut modern_only = false;
    for device in 0..32u64 {
        let id = pci_read(device, 0, 0);
        if id == 0xffff_ffff {
            continue;
        }
        let header_type = (pci_read(device, 0, 0x0c) >> 16) & 0xff;
        let functions = if header_type & 0x80 != 0 { 8 } else { 1 };
        for function in 0..functions {
            let id = pci_read(device, function, 0);
            let vendor = id & 0xffff;
            let device_id = id >> 16;
            if vendor != 0x1af4 {
                continue;
            }
            if device_id == modern {
                modern_only = true;
                continue;
            }
            if device_id != wanted {
                continue;
            }
            let bar0 = pci_read(device, function, 0x10);
            if bar0 & 1 == 0 || bar0 & !3 == 0 {
                return Err(device);
            }
            let io_base = (bar0 & !3) as u16;
            // Command: I/O space + bus master + INTx
            // disable; memory space stays off (legacy
            // I/O interface only).
            let command = pci_read(device, function, 0x04);
            let wanted = (command & 0xffff_0000) | 0x0405;
            pci_write(device, function, 0x04, wanted);
            let readback = pci_read(device, function, 0x04) & 0xffff;
            if readback & 0x0405 != 0x0405 || readback & 0x0002 != 0 {
                return Err(device);
            }
            return Ok((device, io_base));
        }
    }
    Err(if modern_only { u64::from(modern) } else { 0 })
}

pub(crate) fn pci_find_virtio_blk() -> Result<(u64, u16), u64> {
    pci_find_virtio(0x1001, 0x1042)
}
