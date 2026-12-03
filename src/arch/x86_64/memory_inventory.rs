//! Read-only inventory of physical memory that the current kernel still needs.
//!
//! This module does not reclaim bootloader memory, modify page tables, or
//! activate a detached address space. It records the current page-table tree,
//! audits HHDM coverage for memory classes used by the kernel, and verifies
//! that allocator metadata remains inside the owned bootstrap stack.

use crate::memory::{MemoryRegionKind, MemoryRegionSource, VirtualAddress};

use super::kernel_image::KernelImageSegment;
use super::paging_inspect::{PageTableFrameRecord, PageTableInspectError, PageTableInspector};

const BASE_PAGE_BYTES: u64 = 4096;
const PAGE_MASK: u64 = BASE_PAGE_BYTES - 1;

/// Errors found while auditing the kernel's current runtime memory dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryInventoryError {
    InvalidRange,
    AddressOverflow,
    OutsideBootstrapStack,
    UnmappedRuntimePage,
    UnexpectedRuntimePagePermissions,
    UnalignedPhysicalPage,
    InvalidMemoryRegion,
    PageTableFrameMissingFromMap,
    PageTableFrameInUsableMemory,
    MissingDirectMapMapping,
    DirectMapTranslationMismatch,
    DirectMapUserAccessible,
    UsableDirectMapNotWritable,
    InvalidDirectMapPageSize,
    Translation(PageTableInspectError),
}

impl MemoryInventoryError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRange => "runtime memory range is empty or invalid",
            Self::AddressOverflow => "runtime memory range overflows the address space",
            Self::OutsideBootstrapStack => "allocator metadata is outside the owned bootstrap stack",
            Self::UnmappedRuntimePage => "allocator metadata page is not mapped",
            Self::UnexpectedRuntimePagePermissions => {
                "allocator metadata page is not supervisor RW/NX"
            }
            Self::UnalignedPhysicalPage => "translated physical page is not 4 KiB aligned",
            Self::InvalidMemoryRegion => "memory-map source returned an invalid region",
            Self::PageTableFrameMissingFromMap => {
                "active page-table frame is not contained in the boot memory map"
            }
            Self::PageTableFrameInUsableMemory => {
                "active page-table frame is marked usable and could be reallocated"
            }
            Self::MissingDirectMapMapping => "required physical memory is absent from the HHDM",
            Self::DirectMapTranslationMismatch => {
                "HHDM virtual address does not translate to its expected physical address"
            }
            Self::DirectMapUserAccessible => "HHDM mapping is accessible from user mode",
            Self::UsableDirectMapNotWritable => "usable HHDM mapping is not writable",
            Self::InvalidDirectMapPageSize => "HHDM translation reports an invalid page size",
            Self::Translation(error) => error.as_str(),
        }
    }
}

/// Result of checking a kernel-owned object stored in the bootstrap stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeObjectAudit {
    page_count: u64,
    first_physical_page: u64,
    last_physical_page: u64,
}

impl RuntimeObjectAudit {
    pub const fn page_count(self) -> u64 {
        self.page_count
    }

    pub const fn first_physical_page(self) -> u64 {
        self.first_physical_page
    }

    pub const fn last_physical_page(self) -> u64 {
        self.last_physical_page
    }
}

/// Summary of the HHDM coverage audit for usable and bootloader-reclaimable RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectMapAuditReport {
    region_count: u64,
    mapping_span_count: u64,
    bytes_audited: u64,
}

impl DirectMapAuditReport {
    pub const fn region_count(self) -> u64 {
        self.region_count
    }

    pub const fn mapping_span_count(self) -> u64 {
        self.mapping_span_count
    }

    pub const fn bytes_audited(self) -> u64 {
        self.bytes_audited
    }
}

/// Summary of the memory-map classification of active page-table frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageTableOwnershipReport {
    total_frames: u64,
    bootloader_reclaimable_frames: u64,
    other_protected_frames: u64,
}

impl PageTableOwnershipReport {
    pub const fn total_frames(self) -> u64 {
        self.total_frames
    }

    pub const fn bootloader_reclaimable_frames(self) -> u64 {
        self.bootloader_reclaimable_frames
    }

    pub const fn other_protected_frames(self) -> u64 {
        self.other_protected_frames
    }
}

/// Verify that a runtime object is fully backed by supervisor RW/NX pages
/// inside the linker-defined ZyrOS bootstrap stack.
///
/// The audit walks each 4 KiB virtual page touched by the object. Physical
/// contiguity is not assumed or required.
pub fn audit_bootstrap_stack_object(
    inspector: &PageTableInspector<'_>,
    stack: KernelImageSegment,
    virtual_start: u64,
    byte_length: u64,
) -> Result<RuntimeObjectAudit, MemoryInventoryError> {
    if byte_length == 0 {
        return Err(MemoryInventoryError::InvalidRange);
    }
    let virtual_end = virtual_start
        .checked_add(byte_length)
        .ok_or(MemoryInventoryError::AddressOverflow)?;
    if virtual_start < stack.start() || virtual_end > stack.end() {
        return Err(MemoryInventoryError::OutsideBootstrapStack);
    }

    let first_page = align_down(virtual_start, BASE_PAGE_BYTES);
    let end_page = align_up(virtual_end, BASE_PAGE_BYTES)
        .ok_or(MemoryInventoryError::AddressOverflow)?;
    if end_page <= first_page {
        return Err(MemoryInventoryError::InvalidRange);
    }

    let mut page = first_page;
    let mut page_count = 0u64;
    let mut first_physical_page = 0u64;
    let mut last_physical_page = 0u64;

    while page < end_page {
        let translation = inspector
            .translate(VirtualAddress::new(page))
            .map_err(MemoryInventoryError::Translation)?
            .ok_or(MemoryInventoryError::UnmappedRuntimePage)?;
        let physical_page = translation.physical_address().value();
        if physical_page & PAGE_MASK != 0 {
            return Err(MemoryInventoryError::UnalignedPhysicalPage);
        }
        let permissions = translation.permissions();
        if !permissions.is_writable()
            || permissions.is_executable()
            || permissions.is_user_accessible()
        {
            return Err(MemoryInventoryError::UnexpectedRuntimePagePermissions);
        }

        if page_count == 0 {
            first_physical_page = physical_page;
        }
        last_physical_page = physical_page;
        page_count = page_count
            .checked_add(1)
            .ok_or(MemoryInventoryError::AddressOverflow)?;
        page = page
            .checked_add(BASE_PAGE_BYTES)
            .ok_or(MemoryInventoryError::AddressOverflow)?;
    }

    Ok(RuntimeObjectAudit {
        page_count,
        first_physical_page,
        last_physical_page,
    })
}

/// Confirm every active page-table frame is protected by the boot memory map.
///
/// A frame classified as `Usable` is rejected because the physical frame
/// allocator may issue it. Bootloader-reclaimable frames are counted separately
/// so a future transition can retain them until the old page tables are no
/// longer active. Other non-usable classes remain protected but are not marked
/// as reclaimable.
pub fn audit_page_table_frame_ownership<S: MemoryRegionSource + ?Sized>(
    source: &S,
    frames: &[PageTableFrameRecord],
) -> Result<PageTableOwnershipReport, MemoryInventoryError> {
    if frames.is_empty() {
        return Err(MemoryInventoryError::InvalidRange);
    }

    let mut bootloader_reclaimable_frames = 0u64;
    let mut other_protected_frames = 0u64;

    for frame in frames {
        let physical = frame.physical_address();
        if physical == 0 || physical & PAGE_MASK != 0 {
            return Err(MemoryInventoryError::UnalignedPhysicalPage);
        }
        let physical_end = physical
            .checked_add(BASE_PAGE_BYTES)
            .ok_or(MemoryInventoryError::AddressOverflow)?;

        let mut found_kind = None;
        for index in 0..source.region_count() {
            let region = source
                .region_at(index)
                .ok_or(MemoryInventoryError::InvalidMemoryRegion)?;
            if region.length == 0 {
                return Err(MemoryInventoryError::InvalidMemoryRegion);
            }
            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(MemoryInventoryError::AddressOverflow)?;
            if physical >= region.base && physical_end <= region_end {
                found_kind = Some(region.kind);
                break;
            }
        }

        match found_kind.ok_or(MemoryInventoryError::PageTableFrameMissingFromMap)? {
            MemoryRegionKind::Usable => {
                return Err(MemoryInventoryError::PageTableFrameInUsableMemory);
            }
            MemoryRegionKind::BootloaderReclaimable => {
                bootloader_reclaimable_frames = bootloader_reclaimable_frames
                    .checked_add(1)
                    .ok_or(MemoryInventoryError::AddressOverflow)?;
            }
            _ => {
                other_protected_frames = other_protected_frames
                    .checked_add(1)
                    .ok_or(MemoryInventoryError::AddressOverflow)?;
            }
        }
    }

    let total_frames = (frames.len() as u64);
    Ok(PageTableOwnershipReport {
        total_frames,
        bootloader_reclaimable_frames,
        other_protected_frames,
    })
}

/// Verify that every inventoried page-table frame has an exact, supervisor-only
/// HHDM translation. These pages must remain accessible while the current root
/// is active and while a future transition is being evaluated.
pub fn audit_page_table_frame_hhdm(
    inspector: &PageTableInspector<'_>,
    frames: &[PageTableFrameRecord],
    hhdm_offset: u64,
) -> Result<(), MemoryInventoryError> {
    if frames.is_empty() {
        return Err(MemoryInventoryError::InvalidRange);
    }

    for frame in frames {
        let physical = frame.physical_address();
        let virtual_address = hhdm_offset
            .checked_add(physical)
            .ok_or(MemoryInventoryError::AddressOverflow)?;
        let translation = inspector
            .translate(VirtualAddress::new(virtual_address))
            .map_err(MemoryInventoryError::Translation)?
            .ok_or(MemoryInventoryError::MissingDirectMapMapping)?;
        if translation.physical_address().value() != physical {
            return Err(MemoryInventoryError::DirectMapTranslationMismatch);
        }
        if translation.permissions().is_user_accessible() {
            return Err(MemoryInventoryError::DirectMapUserAccessible);
        }
    }

    Ok(())
}

/// Audit HHDM coverage for every `Usable` and `BootloaderReclaimable` region.
///
/// The walk advances by the active mapping's actual page size (4 KiB, 2 MiB,
/// or 1 GiB), so large mappings are checked without iterating every 4 KiB
/// sub-page. Physical page zero is excluded because the frame allocator also
/// excludes it from allocation.
pub fn audit_boot_direct_map<S: MemoryRegionSource + ?Sized>(
    inspector: &PageTableInspector<'_>,
    source: &S,
    hhdm_offset: u64,
) -> Result<DirectMapAuditReport, MemoryInventoryError> {
    let mut report = DirectMapAuditReport {
        region_count: 0,
        mapping_span_count: 0,
        bytes_audited: 0,
    };

    for index in 0..source.region_count() {
        let region = source
            .region_at(index)
            .ok_or(MemoryInventoryError::InvalidMemoryRegion)?;
        if !region.kind.is_usable()
            && region.kind != MemoryRegionKind::BootloaderReclaimable
        {
            continue;
        }
        if region.length == 0
            || region.base & PAGE_MASK != 0
            || region.length & PAGE_MASK != 0
        {
            return Err(MemoryInventoryError::InvalidMemoryRegion);
        }

        let region_end = region
            .base
            .checked_add(region.length)
            .ok_or(MemoryInventoryError::AddressOverflow)?;
        let mut physical = region.base.max(BASE_PAGE_BYTES);
        if physical >= region_end {
            continue;
        }

        report.region_count = report
            .region_count
            .checked_add(1)
            .ok_or(MemoryInventoryError::AddressOverflow)?;
        report.bytes_audited = report
            .bytes_audited
            .checked_add(region_end - physical)
            .ok_or(MemoryInventoryError::AddressOverflow)?;

        while physical < region_end {
            let virtual_address = hhdm_offset
                .checked_add(physical)
                .ok_or(MemoryInventoryError::AddressOverflow)?;
            let translation = inspector
                .translate(VirtualAddress::new(virtual_address))
                .map_err(MemoryInventoryError::Translation)?
                .ok_or(MemoryInventoryError::MissingDirectMapMapping)?;

            if translation.physical_address().value() != physical {
                return Err(MemoryInventoryError::DirectMapTranslationMismatch);
            }
            let permissions = translation.permissions();
            if permissions.is_user_accessible() {
                return Err(MemoryInventoryError::DirectMapUserAccessible);
            }
            if region.kind.is_usable() && !permissions.is_writable() {
                return Err(MemoryInventoryError::UsableDirectMapNotWritable);
            }

            let page_size = translation.page_size_bytes();
            if page_size < BASE_PAGE_BYTES || !page_size.is_power_of_two() {
                return Err(MemoryInventoryError::InvalidDirectMapPageSize);
            }
            let offset_in_mapping = virtual_address & (page_size - 1);
            let bytes_to_next_mapping = page_size - offset_in_mapping;
            let next_physical = physical
                .checked_add(bytes_to_next_mapping)
                .ok_or(MemoryInventoryError::AddressOverflow)?;
            if next_physical <= physical {
                return Err(MemoryInventoryError::InvalidDirectMapPageSize);
            }
            physical = next_physical.min(region_end);
            report.mapping_span_count = report
                .mapping_span_count
                .checked_add(1)
                .ok_or(MemoryInventoryError::AddressOverflow)?;
        }
    }

    if report.region_count == 0 || report.mapping_span_count == 0 || report.bytes_audited == 0 {
        return Err(MemoryInventoryError::InvalidRange);
    }

    Ok(report)
}

fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    let mask = alignment - 1;
    value.checked_add(mask).map(|value| value & !mask)
}
