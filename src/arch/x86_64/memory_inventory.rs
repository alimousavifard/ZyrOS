//! Read-only inventory of physical memory that the current kernel still needs.
//!
//! This module does not reclaim bootloader memory, modify page tables, or
//! activate a detached address space. It records the current page-table tree,
//! audits HHDM coverage for memory classes used by the kernel, and verifies
//! that allocator metadata remains inside the owned bootstrap stack.

use crate::memory::{
    MemoryRegionKind, MemoryRegionSource, MemoryReservationOwner,
    MemoryReservationSource, VirtualAddress,
};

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
    InvalidReservation,
    ReservationMissingFromMap,
    ReservationInBadMemory,
    ConflictingReservationOwners,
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
            Self::InvalidReservation => "memory-reservation source returned an invalid or unordered record",
            Self::ReservationMissingFromMap => "reserved physical range is not contained in the boot memory map",
            Self::ReservationInBadMemory => "reserved physical range overlaps memory marked as bad",
            Self::ConflictingReservationOwners => "overlapping reservation claims have different owners",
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

/// Summary of reservation records validated against the normalized boot map.
/// `recorded_bytes` is the sum of claim lengths; overlapping sub-object claims
/// are intentionally counted more than once and are not a unique-RAM total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReservationAuditReport {
    record_count: u64,
    recorded_bytes: u64,
    kernel_owned_records: u64,
    bootloader_owned_records: u64,
    firmware_owned_records: u64,
    device_owned_records: u64,
    unknown_owned_records: u64,
}

impl ReservationAuditReport {
    pub const fn record_count(self) -> u64 {
        self.record_count
    }

    pub const fn recorded_bytes(self) -> u64 {
        self.recorded_bytes
    }

    pub const fn kernel_owned_records(self) -> u64 {
        self.kernel_owned_records
    }

    pub const fn bootloader_owned_records(self) -> u64 {
        self.bootloader_owned_records
    }

    pub const fn firmware_owned_records(self) -> u64 {
        self.firmware_owned_records
    }

    pub const fn device_owned_records(self) -> u64 {
        self.device_owned_records
    }

    pub const fn unknown_owned_records(self) -> u64 {
        self.unknown_owned_records
    }
}

/// Validate every reservation against the normalized boot memory map.
///
/// Same-owner nested reservation records may overlap, but they must be ordered
/// by base address, non-empty, non-overflowing, and fully contained in a single
/// memory-map region. Bad-memory ranges and conflicting-owner overlaps are
/// rejected. This audit records claims; it does not change region kinds or make
/// any memory allocatable.
pub fn audit_reservation_coverage<
    S: MemoryRegionSource + ?Sized,
    R: MemoryReservationSource + ?Sized,
>(
    source: &S,
    reservations: &R,
) -> Result<ReservationAuditReport, MemoryInventoryError> {
    let mut report = ReservationAuditReport {
        record_count: 0,
        recorded_bytes: 0,
        kernel_owned_records: 0,
        bootloader_owned_records: 0,
        firmware_owned_records: 0,
        device_owned_records: 0,
        unknown_owned_records: 0,
    };
    let mut previous_base = 0u64;

    for reservation_index in 0..reservations.reservation_count() {
        let reservation = reservations
            .reservation_at(reservation_index)
            .ok_or(MemoryInventoryError::InvalidReservation)?;
        if reservation.length() == 0
            || (reservation_index > 0 && reservation.base() < previous_base)
        {
            return Err(MemoryInventoryError::InvalidReservation);
        }
        let reservation_end = reservation
            .base()
            .checked_add(reservation.length())
            .ok_or(MemoryInventoryError::AddressOverflow)?;
        previous_base = reservation.base();

        for previous_index in 0..reservation_index {
            let previous = reservations
                .reservation_at(previous_index)
                .ok_or(MemoryInventoryError::InvalidReservation)?;
            let previous_end = previous
                .base()
                .checked_add(previous.length())
                .ok_or(MemoryInventoryError::AddressOverflow)?;
            if previous.base() < reservation_end
                && reservation.base() < previous_end
                && previous.owner() != reservation.owner()
            {
                return Err(MemoryInventoryError::ConflictingReservationOwners);
            }
        }

        let mut covered = false;
        for region_index in 0..source.region_count() {
            let region = source
                .region_at(region_index)
                .ok_or(MemoryInventoryError::InvalidMemoryRegion)?;
            if region.length == 0 {
                return Err(MemoryInventoryError::InvalidMemoryRegion);
            }
            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(MemoryInventoryError::AddressOverflow)?;
            if reservation.base() >= region.base && reservation_end <= region_end {
                if region.kind == MemoryRegionKind::BadMemory {
                    return Err(MemoryInventoryError::ReservationInBadMemory);
                }
                covered = true;
                break;
            }
        }
        if !covered {
            return Err(MemoryInventoryError::ReservationMissingFromMap);
        }

        report.record_count = report
            .record_count
            .checked_add(1)
            .ok_or(MemoryInventoryError::AddressOverflow)?;
        report.recorded_bytes = report
            .recorded_bytes
            .checked_add(reservation.length())
            .ok_or(MemoryInventoryError::AddressOverflow)?;
        match reservation.owner() {
            MemoryReservationOwner::Kernel => {
                report.kernel_owned_records = report
                    .kernel_owned_records
                    .checked_add(1)
                    .ok_or(MemoryInventoryError::AddressOverflow)?;
            }
            MemoryReservationOwner::Bootloader => {
                report.bootloader_owned_records = report
                    .bootloader_owned_records
                    .checked_add(1)
                    .ok_or(MemoryInventoryError::AddressOverflow)?;
            }
            MemoryReservationOwner::Firmware => {
                report.firmware_owned_records = report
                    .firmware_owned_records
                    .checked_add(1)
                    .ok_or(MemoryInventoryError::AddressOverflow)?;
            }
            MemoryReservationOwner::Device => {
                report.device_owned_records = report
                    .device_owned_records
                    .checked_add(1)
                    .ok_or(MemoryInventoryError::AddressOverflow)?;
            }
            MemoryReservationOwner::Unknown => {
                report.unknown_owned_records = report
                    .unknown_owned_records
                    .checked_add(1)
                    .ok_or(MemoryInventoryError::AddressOverflow)?;
            }
        }
    }

    if report.record_count == 0 {
        return Err(MemoryInventoryError::InvalidRange);
    }
    Ok(report)
}

/// Infer the logical owner of a physical range from the normalized boot map.
/// Existing, more specific reservation claims should take precedence over this
/// broad classification (for example, a kernel IDT page inside the kernel image).
pub fn owner_for_physical_range<S: MemoryRegionSource + ?Sized>(
    source: &S,
    physical_base: u64,
    byte_length: u64,
) -> Result<MemoryReservationOwner, MemoryInventoryError> {
    if byte_length == 0 {
        return Err(MemoryInventoryError::InvalidRange);
    }
    let physical_end = physical_base
        .checked_add(byte_length)
        .ok_or(MemoryInventoryError::AddressOverflow)?;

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
        if physical_base >= region.base && physical_end <= region_end {
            return match region.kind {
                MemoryRegionKind::BadMemory => Err(MemoryInventoryError::ReservationInBadMemory),
                MemoryRegionKind::BootloaderReclaimable
                | MemoryRegionKind::ExecutableAndModules => Ok(MemoryReservationOwner::Bootloader),
                MemoryRegionKind::AcpiReclaimable | MemoryRegionKind::AcpiNvs => {
                    Ok(MemoryReservationOwner::Firmware)
                }
                MemoryRegionKind::Framebuffer => Ok(MemoryReservationOwner::Device),
                MemoryRegionKind::Usable
                | MemoryRegionKind::Reserved
                | MemoryRegionKind::ReservedMapped
                | MemoryRegionKind::Unknown(_) => Ok(MemoryReservationOwner::Unknown),
            };
        }
    }

    Err(MemoryInventoryError::ReservationMissingFromMap)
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
