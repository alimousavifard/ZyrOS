// SPDX-License-Identifier: MIT OR Apache-2.0
//! Translate boot-time virtual objects into physical reservation records.

use crate::{arch, memory};

/// Translate a virtual byte range through the active page tables and add
/// one reservation record for every physical 4 KiB page it touches.
pub(crate) fn reserve_virtual_range(
    inspector: &arch::x86_64::paging_inspect::PageTableInspector<'_>,
    registry: &mut memory::MemoryReservationRegistry<'_>,
    virtual_start: u64,
    byte_length: u64,
    kind: memory::MemoryReservationKind,
    owner: memory::MemoryReservationOwner,
    lifetime: memory::ReservationLifetime,
) -> Result<u64, &'static str> {
    const PAGE_BYTES: u64 = 4096;
    const PAGE_MASK: u64 = PAGE_BYTES - 1;

    if byte_length == 0 {
        return Err("reservation virtual range is empty");
    }
    let virtual_end = virtual_start
        .checked_add(byte_length)
        .ok_or("reservation virtual range overflows")?;
    let first_page = virtual_start & !PAGE_MASK;
    let end_page = virtual_end
        .checked_add(PAGE_MASK)
        .map(|value| value & !PAGE_MASK)
        .ok_or("reservation virtual range rounding overflows")?;
    if end_page <= first_page {
        return Err("reservation virtual range is invalid");
    }

    let mut page = first_page;
    let mut reserved_pages = 0u64;
    while page < end_page {
        let translation = inspector
            .translate(memory::VirtualAddress::new(page))
            .map_err(|error| error.as_str())?
            .ok_or("reservation virtual page is not mapped")?;
        let physical = translation.physical_address().value();
        if physical & PAGE_MASK != 0 {
            return Err("reservation translation is not physically page-aligned");
        }
        registry
            .reserve(physical, PAGE_BYTES, kind, owner, lifetime)
            .map_err(|error| error.as_str())?;
        reserved_pages = reserved_pages
            .checked_add(1)
            .ok_or("reservation page counter overflows")?;
        page = page
            .checked_add(PAGE_BYTES)
            .ok_or("reservation page iteration overflows")?;
    }

    Ok(reserved_pages)
}

/// Reserve the physical pages backing a live runtime object such as IDT, GDT,
/// or TSS. Existing claims determine the owner for nested pages; otherwise
/// ownership is inferred from the normalized boot memory map.
pub(crate) fn reserve_runtime_object_range(
    inspector: &arch::x86_64::paging_inspect::PageTableInspector<'_>,
    registry: &mut memory::MemoryReservationRegistry<'_>,
    memory_map: &impl memory::MemoryRegionSource,
    virtual_start: u64,
    byte_length: u64,
    kind: memory::MemoryReservationKind,
    lifetime: memory::ReservationLifetime,
) -> Result<u64, &'static str> {
    const PAGE_BYTES: u64 = 4096;
    const PAGE_MASK: u64 = PAGE_BYTES - 1;

    if virtual_start == 0 || byte_length == 0 {
        return Err("runtime-object range is empty");
    }
    let virtual_end = virtual_start
        .checked_add(byte_length)
        .ok_or("runtime-object range overflows")?;
    let mut virtual_page = virtual_start & !PAGE_MASK;
    let virtual_end_page = virtual_end
        .checked_add(PAGE_MASK)
        .map(|value| value & !PAGE_MASK)
        .ok_or("runtime-object range rounding overflows")?;
    if virtual_end_page <= virtual_page {
        return Err("runtime-object range is invalid");
    }

    let mut reserved_pages = 0u64;
    while virtual_page < virtual_end_page {
        let translation = inspector
            .translate(memory::VirtualAddress::new(virtual_page))
            .map_err(|error| error.as_str())?
            .ok_or("runtime-object page is not mapped")?;
        let physical_page = translation.physical_address().value();
        if physical_page & PAGE_MASK != 0 {
            return Err("runtime-object translation is not page-aligned");
        }

        let owner = match registry.owner_for_overlapping_range(physical_page, PAGE_BYTES) {
            Some(owner) => owner,
            None => arch::x86_64::memory_inventory::owner_for_physical_range(
                memory_map,
                physical_page,
                PAGE_BYTES,
            )
            .map_err(|error| error.as_str())?,
        };
        registry
            .reserve(physical_page, PAGE_BYTES, kind, owner, lifetime)
            .map_err(|error| error.as_str())?;
        reserved_pages = reserved_pages
            .checked_add(1)
            .ok_or("runtime-object page counter overflows")?;
        virtual_page = virtual_page
            .checked_add(PAGE_BYTES)
            .ok_or("runtime-object page iteration overflows")?;
    }

    Ok(reserved_pages)
}
