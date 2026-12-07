// SPDX-License-Identifier: MIT OR Apache-2.0
//! Boot-time diagnostics for normalized, ZyrOS-owned boot information.

use crate::arch::x86_64::serial;
use crate::memory::{MemoryRegionKind, MemoryRegionSource};

/// Print normalized memory-region data without coupling the memory core to
/// COM1 or any particular hardware backend.
pub(crate) fn report_memory_map(source: &impl MemoryRegionSource) -> bool {
    serial::write_str("[ OK ] ZyrOS-owned boot memory map validated\r\n");
    serial::write_str("[MEM] provider=ZyrOS-owned snapshot source=Limine\r\n");
    serial::write_str("[MEM] entries=");
    serial::write_dec_u64(source.region_count() as u64);
    serial::write_str("\r\n");

    let mut usable_regions = 0u64;
    let mut usable_bytes = Some(0u64);

    for index in 0..source.region_count() {
        let region = match source.region_at(index) {
            Some(region) => region,
            None => return false,
        };

        serial::write_str("[MEM] #");
        serial::write_dec_u64(index as u64);
        serial::write_str(" base=");
        serial::write_hex_u64(region.base);
        serial::write_str(" length=");
        serial::write_hex_u64(region.length);
        serial::write_str(" type=");
        serial::write_str(region.kind.as_str());
        serial::write_str("\r\n");

        if region.kind == MemoryRegionKind::Usable {
            usable_regions += 1;
            usable_bytes = usable_bytes.and_then(|total| total.checked_add(region.length));
        }
    }

    serial::write_str("[MEM] usable_regions=");
    serial::write_dec_u64(usable_regions);
    serial::write_str(" usable_bytes=");
    match usable_bytes {
        Some(total) => serial::write_hex_u64(total),
        None => serial::write_str("OVERFLOW"),
    }
    serial::write_str("\r\n");

    true
}
