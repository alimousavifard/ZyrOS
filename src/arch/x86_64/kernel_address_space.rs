// SPDX-License-Identifier: MIT OR Apache-2.0
//! Complete detached kernel-address-space construction for the current boot ABI.
//!
//! This module adds the HHDM mappings required by every allocatable physical
//! range. It deliberately does not activate the candidate root, change CR3,
//! invalidate TLB entries, or map firmware/MMIO ranges that the current kernel
//! does not consume.

use crate::memory::{
    FrameSize, MemoryMapZonePlanner, MemoryRegion, MemoryRegionKind, MemoryRegionSource,
    MemoryReservationSource, MemoryZoneClassPolicy, MemoryZonePlanError, MemoryZonePlanSummary,
    PageMapping, PagePermissions, PageSize, PhysicalAddress, VirtualAddress,
};

use super::activation::{CriticalMapping, CriticalMappingRole};
use super::borrowed_frame::BorrowedPhysicalFrame;
use super::paging_build::{DetachedPageTable, PageTableBuildError};
use super::paging_inspect::{HardwarePagePermissions, PageTableInspectError, PageTableInspector};

const PAGE_BYTES: u64 = 4096;
const LARGE_PAGE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelAddressSpaceError {
    PagingConfigurationMismatch,
    CandidateRootIsActive,
    InvalidHhdmOffset,
    InvalidMemoryRegion,
    AddressOverflow,
    PhysicalAddressOutOfRange,
    NonCanonicalVirtualAddress,
    ActivePageTable(PageTableInspectError),
    ActiveMappingMissing,
    ActiveMappingMismatch,
    ActiveMappingNotWritable,
    ActiveMappingUserAccessible,
    InvalidActivePageSize,
    CandidatePageTable(PageTableBuildError),
    CandidateMappingConflict,
    InvalidMappingDescriptor,
    EmptyAllocatableMap,
    MappingCountOverflow,
    MissingCandidateTableFrame,
    CandidateTableFrameNotMapped,
    LargePageLifecycleMismatch,
    WritableAliasOfProtectedPage,
    BuddyZonePlan(MemoryZonePlanError),
    BuddyPlanSummaryMismatch,
    BuddyPlanFrameSizeMismatch,
    BuddyPlanHhdmCoverageMismatch,
}

impl KernelAddressSpaceError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PagingConfigurationMismatch => "candidate and active roots use different paging configurations",
            Self::CandidateRootIsActive => "complete kernel address-space builder refuses to modify the active root",
            Self::InvalidHhdmOffset => "HHDM offset is invalid or not 4 KiB aligned",
            Self::InvalidMemoryRegion => "allocatable memory map contains an invalid or unaligned region",
            Self::AddressOverflow => "HHDM mapping range arithmetic overflows",
            Self::PhysicalAddressOutOfRange => "allocatable HHDM range exceeds the CPU physical-address width",
            Self::NonCanonicalVirtualAddress => "HHDM virtual range is not canonical for the active paging mode",
            Self::ActivePageTable(error) => error.as_str(),
            Self::ActiveMappingMissing => "an allocatable HHDM source page is missing from the active root",
            Self::ActiveMappingMismatch => "an active HHDM translation does not match its physical source range",
            Self::ActiveMappingNotWritable => "an allocatable active HHDM page is not writable",
            Self::ActiveMappingUserAccessible => "an allocatable active HHDM page is user-accessible",
            Self::InvalidActivePageSize => "active HHDM translation reported an invalid page size",
            Self::CandidatePageTable(error) => error.as_str(),
            Self::CandidateMappingConflict => "candidate HHDM mapping conflicts with an existing kernel mapping",
            Self::InvalidMappingDescriptor => "HHDM mapping could not be represented as a valid page mapping",
            Self::EmptyAllocatableMap => "memory map contains no allocatable HHDM ranges",
            Self::MappingCountOverflow => "complete kernel address-space mapping counter overflowed",
            Self::MissingCandidateTableFrame => "candidate page-table workspace contains a missing frame",
            Self::CandidateTableFrameNotMapped => "candidate page-table frame is not reachable through the candidate HHDM",
            Self::LargePageLifecycleMismatch => "2 MiB mapping unmap/remap lifecycle did not preserve its translation",
            Self::WritableAliasOfProtectedPage => "an allocatable HHDM range would create a writable alias of protected kernel or descriptor memory",
            Self::BuddyZonePlan(error) => error.as_str(),
            Self::BuddyPlanSummaryMismatch => "Buddy zone plan no longer matches the PMM-derived source summary",
            Self::BuddyPlanFrameSizeMismatch => "Buddy zone frame size does not match the x86-64 HHDM page size",
            Self::BuddyPlanHhdmCoverageMismatch => "audited HHDM coverage cannot contain the complete Buddy zone inventory",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelAddressSpaceBuildReport {
    allocatable_regions: u64,
    bytes_mapped: u64,
    two_mib_mappings: u64,
    four_kib_mappings: u64,
    reused_pages: u64,
    first_2m_virtual: Option<u64>,
    first_2m_physical: Option<u64>,
}

impl KernelAddressSpaceBuildReport {
    pub const fn allocatable_regions(self) -> u64 {
        self.allocatable_regions
    }
    pub const fn bytes_mapped(self) -> u64 {
        self.bytes_mapped
    }
    pub const fn two_mib_mappings(self) -> u64 {
        self.two_mib_mappings
    }
    pub const fn four_kib_mappings(self) -> u64 {
        self.four_kib_mappings
    }
    pub const fn reused_pages(self) -> u64 {
        self.reused_pages
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelAddressSpaceAuditReport {
    allocatable_regions: u64,
    pages_checked: u64,
    bytes_checked: u64,
}

impl KernelAddressSpaceAuditReport {
    pub const fn allocatable_regions(self) -> u64 {
        self.allocatable_regions
    }
    pub const fn pages_checked(self) -> u64 {
        self.pages_checked
    }
    pub const fn bytes_checked(self) -> u64 {
        self.bytes_checked
    }
}

/// Evidence that every source-derived Buddy-eligible frame lies inside the
/// allocatable physical ranges whose active and detached HHDM translations
/// were exhaustively audited. This is an admission audit only: it does not
/// claim zones, construct a Buddy allocator, or activate the detached root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuddyHhdmAdmissionReport {
    zone_count: usize,
    planned_frames: u64,
    frame_size_bytes: u64,
    hhdm: KernelAddressSpaceAuditReport,
}

impl BuddyHhdmAdmissionReport {
    pub const fn zone_count(self) -> usize {
        self.zone_count
    }
    pub const fn planned_frames(self) -> u64 {
        self.planned_frames
    }
    pub const fn frame_size_bytes(self) -> u64 {
        self.frame_size_bytes
    }
    pub const fn hhdm_audit(self) -> KernelAddressSpaceAuditReport {
        self.hhdm
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CandidateTableAuditReport {
    workspace_frames: u64,
    active_frames: u64,
}

impl CandidateTableAuditReport {
    pub const fn workspace_frames(self) -> u64 {
        self.workspace_frames
    }
    pub const fn active_frames(self) -> u64 {
        self.active_frames
    }
}

fn is_hhdm_allocatable(kind: MemoryRegionKind) -> bool {
    matches!(
        kind,
        MemoryRegionKind::Usable
            | MemoryRegionKind::BootloaderReclaimable
            | MemoryRegionKind::ReclaimedBootloader
    )
}

fn validate_region(
    region: MemoryRegion,
    physical_limit: u64,
) -> Result<(u64, u64), KernelAddressSpaceError> {
    if region.length == 0
        || !region.base.is_multiple_of(PAGE_BYTES)
        || !region.length.is_multiple_of(PAGE_BYTES)
    {
        return Err(KernelAddressSpaceError::InvalidMemoryRegion);
    }
    let end = region
        .base
        .checked_add(region.length)
        .ok_or(KernelAddressSpaceError::AddressOverflow)?;
    if end > physical_limit {
        return Err(KernelAddressSpaceError::PhysicalAddressOutOfRange);
    }
    Ok((region.base.max(PAGE_BYTES), end))
}

fn audit_active_span(
    active: &PageTableInspector<'_>,
    virtual_start: u64,
    physical_start: u64,
    byte_length: u64,
) -> Result<HardwarePagePermissions, KernelAddressSpaceError> {
    let virtual_end = virtual_start
        .checked_add(byte_length)
        .ok_or(KernelAddressSpaceError::AddressOverflow)?;
    let mut cursor = virtual_start;
    let mut first_permissions = None;

    while cursor < virtual_end {
        let translation = active
            .translate(VirtualAddress::new(cursor))
            .map_err(KernelAddressSpaceError::ActivePageTable)?
            .ok_or(KernelAddressSpaceError::ActiveMappingMissing)?;
        let expected_physical = physical_start
            .checked_add(cursor - virtual_start)
            .ok_or(KernelAddressSpaceError::AddressOverflow)?;
        if translation.physical_address().value() != expected_physical {
            return Err(KernelAddressSpaceError::ActiveMappingMismatch);
        }
        let permissions = translation.permissions();
        if permissions.is_user_accessible() {
            return Err(KernelAddressSpaceError::ActiveMappingUserAccessible);
        }
        if !permissions.is_writable() {
            return Err(KernelAddressSpaceError::ActiveMappingNotWritable);
        }
        first_permissions.get_or_insert(permissions);

        let page_size = translation.page_size_bytes();
        if page_size < PAGE_BYTES || !page_size.is_power_of_two() {
            return Err(KernelAddressSpaceError::InvalidActivePageSize);
        }
        let offset = cursor & (page_size - 1);
        let step = (page_size - offset).min(virtual_end - cursor);
        if step == 0 {
            return Err(KernelAddressSpaceError::InvalidActivePageSize);
        }
        cursor = cursor
            .checked_add(step)
            .ok_or(KernelAddressSpaceError::AddressOverflow)?;
    }

    first_permissions.ok_or(KernelAddressSpaceError::ActiveMappingMissing)
}

fn verify_existing_candidate_page(
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    virtual_address: u64,
    physical_address: u64,
) -> Result<bool, KernelAddressSpaceError> {
    let translation = candidate
        .translate(VirtualAddress::new(virtual_address))
        .map_err(KernelAddressSpaceError::CandidatePageTable)?;
    let Some(translation) = translation else {
        return Ok(false);
    };

    if translation.physical_address().value() != physical_address
        || !translation.is_writable()
        || translation.is_executable()
        || translation.is_user_accessible()
    {
        return Err(KernelAddressSpaceError::CandidateMappingConflict);
    }
    Ok(true)
}

fn map_hhdm_4k_page(
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    hhdm_virtual: u64,
    physical: u64,
) -> Result<bool, KernelAddressSpaceError> {
    // Validate the source even when a critical dependency already populated
    // the same candidate virtual page; reuse must not bypass source auditing.
    audit_active_span(active, hhdm_virtual, physical, PAGE_BYTES)?;
    if verify_existing_candidate_page(candidate, hhdm_virtual, physical)? {
        return Ok(true);
    }

    let borrowed =
        BorrowedPhysicalFrame::from_active_mapping(active, VirtualAddress::new(hhdm_virtual))
            .map_err(|error| match error {
                super::borrowed_frame::BorrowedPhysicalFrameError::ActivePageTable(inner) => {
                    KernelAddressSpaceError::ActivePageTable(inner)
                }
                _ => KernelAddressSpaceError::ActiveMappingMismatch,
            })?;
    if borrowed.physical_start().value() != physical {
        return Err(KernelAddressSpaceError::ActiveMappingMismatch);
    }
    if !borrowed.source_permissions().is_writable() {
        return Err(KernelAddressSpaceError::ActiveMappingNotWritable);
    }
    if borrowed.source_permissions().is_user_accessible() {
        return Err(KernelAddressSpaceError::ActiveMappingUserAccessible);
    }

    let page_size =
        PageSize::new(PAGE_BYTES).map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;
    let permissions = PagePermissions::new(true, true, false)
        .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;
    let mapping = PageMapping::new(
        VirtualAddress::new(hhdm_virtual),
        PhysicalAddress::new(physical),
        page_size,
        permissions,
    )
    .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;

    // SAFETY: the source is an audited ordinary-RAM HHDM page. The memory map
    // and active page tables remain immutable throughout detached construction.
    unsafe { candidate.map_borrowed_4k(mapping, &borrowed) }
        .map_err(KernelAddressSpaceError::CandidatePageTable)?;
    Ok(false)
}

/// Reject HHDM aliases that would make executable or intentionally read-only
/// critical pages writable through a second virtual address. This is checked
/// before candidate construction, so the HHDM policy cannot silently weaken
/// the segment policy established by the linker/descriptor audit.
pub fn audit_hhdm_alias_policy(
    active: &PageTableInspector<'_>,
    regions: &[MemoryRegion],
    critical: &[CriticalMapping],
) -> Result<u64, KernelAddressSpaceError> {
    let physical_limit = 1u64 << active.physical_address_bits();
    let mut checked = 0u64;

    for mapping in critical {
        let translation = active
            .translate(mapping.virtual_address())
            .map_err(KernelAddressSpaceError::ActivePageTable)?
            .ok_or(KernelAddressSpaceError::ActiveMappingMissing)?;
        let physical_page = translation.physical_address().value() & !(PAGE_BYTES - 1);
        let mut allocatable_alias = false;

        for region in regions.iter().copied() {
            if !is_hhdm_allocatable(region.kind) {
                continue;
            }
            let (start, end) = validate_region(region, physical_limit)?;
            if physical_page >= start && physical_page < end {
                allocatable_alias = true;
                break;
            }
        }

        if !allocatable_alias {
            continue;
        }
        checked = checked
            .checked_add(1)
            .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;

        let protected_read_only = matches!(
            mapping.role(),
            CriticalMappingRole::KernelCode
                | CriticalMappingRole::KernelBootRequests
                | CriticalMappingRole::KernelReadOnlyData
        );
        let descriptor_requires_write = matches!(
            mapping.role(),
            CriticalMappingRole::InterruptDescriptorTable
                | CriticalMappingRole::GlobalDescriptorTable
                | CriticalMappingRole::TaskStateSegment
        );
        if protected_read_only
            || (descriptor_requires_write && !translation.permissions().is_writable())
            || (!translation.permissions().is_writable() && !descriptor_requires_write)
        {
            return Err(KernelAddressSpaceError::WritableAliasOfProtectedPage);
        }
    }

    Ok(checked)
}

/// Add every allocatable physical-memory HHDM range to the detached candidate.
///
/// The source map must be the same validated ZyrOS-owned snapshot used by the
/// PMM. Only `Usable` and bootloader-reclaimable RAM is included; ACPI, firmware,
/// framebuffer, device, reserved, and unknown ranges remain unmapped unless a
/// separate explicit runtime dependency requires them.
///
/// # Safety
/// The caller must keep the active root and source memory map stable. Every
/// included HHDM range must be ordinary RAM, already mapped supervisor-only and
/// writable by the active root. The current boot path proves this with the
/// 0.0.29 direct-map readiness audit before calling this function.
pub unsafe fn populate_allocatable_hhdm(
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    regions: &[MemoryRegion],
    hhdm_offset: u64,
) -> Result<KernelAddressSpaceBuildReport, KernelAddressSpaceError> {
    if candidate.root_physical_address() == active.root_physical_address() {
        return Err(KernelAddressSpaceError::CandidateRootIsActive);
    }
    if candidate.levels() != active.levels()
        || candidate.physical_address_bits() != active.physical_address_bits()
    {
        return Err(KernelAddressSpaceError::PagingConfigurationMismatch);
    }
    if hhdm_offset == 0 || !hhdm_offset.is_multiple_of(PAGE_BYTES) {
        return Err(KernelAddressSpaceError::InvalidHhdmOffset);
    }

    let physical_limit = 1u64 << active.physical_address_bits();
    let linear_bits = if active.levels() == 5 { 57 } else { 48 };
    let direct_permissions = PagePermissions::new(true, true, false)
        .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;
    let page_2m = PageSize::new(LARGE_PAGE_BYTES)
        .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;

    let mut report = KernelAddressSpaceBuildReport {
        allocatable_regions: 0,
        bytes_mapped: 0,
        two_mib_mappings: 0,
        four_kib_mappings: 0,
        reused_pages: 0,
        first_2m_virtual: None,
        first_2m_physical: None,
    };

    for region in regions.iter().copied() {
        if !is_hhdm_allocatable(region.kind) {
            continue;
        }
        let (mut physical, end) = validate_region(region, physical_limit)?;
        if physical >= end {
            continue;
        }
        report.allocatable_regions = report
            .allocatable_regions
            .checked_add(1)
            .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;

        while physical < end {
            let virtual_address = hhdm_offset
                .checked_add(physical)
                .ok_or(KernelAddressSpaceError::AddressOverflow)?;
            let remaining = end - physical;
            let virtual_last = virtual_address
                .checked_add(remaining - 1)
                .ok_or(KernelAddressSpaceError::AddressOverflow)?;
            if !is_canonical(virtual_address, linear_bits)
                || !is_canonical(virtual_last, linear_bits)
            {
                return Err(KernelAddressSpaceError::NonCanonicalVirtualAddress);
            }

            let can_use_2m = physical % LARGE_PAGE_BYTES == 0
                && virtual_address % LARGE_PAGE_BYTES == 0
                && remaining >= LARGE_PAGE_BYTES;

            if can_use_2m {
                let source_permissions =
                    audit_active_span(active, virtual_address, physical, LARGE_PAGE_BYTES)?;
                let mapping = PageMapping::new(
                    VirtualAddress::new(virtual_address),
                    PhysicalAddress::new(physical),
                    page_2m,
                    direct_permissions,
                )
                .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;

                match unsafe { candidate.map_borrowed_2m(mapping, source_permissions) } {
                    Ok(()) => {
                        if report.first_2m_virtual.is_none() {
                            report.first_2m_virtual = Some(virtual_address);
                            report.first_2m_physical = Some(physical);
                        }
                        report.two_mib_mappings = report
                            .two_mib_mappings
                            .checked_add(1)
                            .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
                        report.bytes_mapped = report
                            .bytes_mapped
                            .checked_add(LARGE_PAGE_BYTES)
                            .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
                        physical = physical
                            .checked_add(LARGE_PAGE_BYTES)
                            .ok_or(KernelAddressSpaceError::AddressOverflow)?;
                        continue;
                    }
                    Err(PageTableBuildError::EntryAlreadyOccupied) => {
                        // A critical runtime mapping may already occupy one
                        // sub-page. Fall back to 4 KiB leaves and verify/reuse
                        // the existing page rather than replacing it.
                    }
                    Err(error) => {
                        return Err(KernelAddressSpaceError::CandidatePageTable(error));
                    }
                }
            }

            let virtual_page = hhdm_offset
                .checked_add(physical)
                .ok_or(KernelAddressSpaceError::AddressOverflow)?;
            if map_hhdm_4k_page(active, candidate, virtual_page, physical)? {
                report.reused_pages = report
                    .reused_pages
                    .checked_add(1)
                    .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
            } else {
                report.four_kib_mappings = report
                    .four_kib_mappings
                    .checked_add(1)
                    .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
            }
            report.bytes_mapped = report
                .bytes_mapped
                .checked_add(PAGE_BYTES)
                .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
            physical = physical
                .checked_add(PAGE_BYTES)
                .ok_or(KernelAddressSpaceError::AddressOverflow)?;
        }
    }

    if report.allocatable_regions == 0 || report.bytes_mapped == 0 {
        return Err(KernelAddressSpaceError::EmptyAllocatableMap);
    }
    Ok(report)
}

/// Exercise one real 2 MiB HHDM leaf through unmap, absence verification,
/// remap, and first/middle/last translation checks. This is a QEMU-backed
/// lifecycle test of the detached large-page builder; it never touches CR3.
pub fn verify_2m_mapping_lifecycle(
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    report: KernelAddressSpaceBuildReport,
) -> Result<(), KernelAddressSpaceError> {
    let virtual_start = report
        .first_2m_virtual
        .ok_or(KernelAddressSpaceError::LargePageLifecycleMismatch)?;
    let physical_start = report
        .first_2m_physical
        .ok_or(KernelAddressSpaceError::LargePageLifecycleMismatch)?;

    // The 4 KiB permission API must fail closed when it encounters a 2 MiB
    // leaf; silently treating a large mapping as a base page could corrupt its
    // range-wide policy. This probe does not alter the candidate.
    let read_only_nx = PagePermissions::new(true, false, false)
        .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;
    if candidate
        .protect_4k(VirtualAddress::new(virtual_start), read_only_nx)
        .err()
        != Some(PageTableBuildError::LargePageProtectionUnsupported)
    {
        return Err(KernelAddressSpaceError::LargePageLifecycleMismatch);
    }

    let removed = candidate
        .unmap_2m(VirtualAddress::new(virtual_start))
        .map_err(KernelAddressSpaceError::CandidatePageTable)?
        .ok_or(KernelAddressSpaceError::LargePageLifecycleMismatch)?;
    if removed.page_size_bytes() != LARGE_PAGE_BYTES
        || removed.physical_address().value() != physical_start
    {
        return Err(KernelAddressSpaceError::LargePageLifecycleMismatch);
    }
    if candidate
        .translate(VirtualAddress::new(virtual_start))
        .map_err(KernelAddressSpaceError::CandidatePageTable)?
        .is_some()
    {
        return Err(KernelAddressSpaceError::LargePageLifecycleMismatch);
    }

    let source_permissions =
        audit_active_span(active, virtual_start, physical_start, LARGE_PAGE_BYTES)?;
    let page_size = PageSize::new(LARGE_PAGE_BYTES)
        .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;
    let permissions = PagePermissions::new(true, true, false)
        .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;
    let mapping = PageMapping::new(
        VirtualAddress::new(virtual_start),
        PhysicalAddress::new(physical_start),
        page_size,
        permissions,
    )
    .map_err(|_| KernelAddressSpaceError::InvalidMappingDescriptor)?;
    // SAFETY: the same complete ordinary-RAM source span was re-audited above
    // and remains owned by the boot memory map throughout this detached test.
    unsafe { candidate.map_borrowed_2m(mapping, source_permissions) }
        .map_err(KernelAddressSpaceError::CandidatePageTable)?;

    let sample_offsets = [0, LARGE_PAGE_BYTES / 2, LARGE_PAGE_BYTES - PAGE_BYTES];
    for offset in sample_offsets {
        let virtual_address = virtual_start
            .checked_add(offset)
            .ok_or(KernelAddressSpaceError::AddressOverflow)?;
        let expected_physical = physical_start
            .checked_add(offset)
            .ok_or(KernelAddressSpaceError::AddressOverflow)?;
        let translation = candidate
            .translate(VirtualAddress::new(virtual_address))
            .map_err(KernelAddressSpaceError::CandidatePageTable)?
            .ok_or(KernelAddressSpaceError::LargePageLifecycleMismatch)?;
        if translation.physical_address().value() != expected_physical
            || translation.page_size_bytes() != LARGE_PAGE_BYTES
            || !translation.is_writable()
            || translation.is_executable()
            || translation.is_user_accessible()
        {
            return Err(KernelAddressSpaceError::LargePageLifecycleMismatch);
        }
    }
    Ok(())
}

/// Verify complete active-to-candidate coverage for every allocatable HHDM page.
pub fn audit_allocatable_hhdm(
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    regions: &dyn MemoryRegionSource,
    hhdm_offset: u64,
) -> Result<KernelAddressSpaceAuditReport, KernelAddressSpaceError> {
    let physical_limit = 1u64 << active.physical_address_bits();
    let mut report = KernelAddressSpaceAuditReport {
        allocatable_regions: 0,
        pages_checked: 0,
        bytes_checked: 0,
    };

    for index in 0..regions.region_count() {
        let region = regions
            .region_at(index)
            .ok_or(KernelAddressSpaceError::InvalidMemoryRegion)?;
        if !is_hhdm_allocatable(region.kind) {
            continue;
        }
        let (mut physical, end) = validate_region(region, physical_limit)?;
        if physical >= end {
            continue;
        }
        report.allocatable_regions = report
            .allocatable_regions
            .checked_add(1)
            .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;

        while physical < end {
            let virtual_address = hhdm_offset
                .checked_add(physical)
                .ok_or(KernelAddressSpaceError::AddressOverflow)?;
            let active_translation = active
                .translate(VirtualAddress::new(virtual_address))
                .map_err(KernelAddressSpaceError::ActivePageTable)?
                .ok_or(KernelAddressSpaceError::ActiveMappingMissing)?;
            if active_translation.physical_address().value() != physical {
                return Err(KernelAddressSpaceError::ActiveMappingMismatch);
            }
            if active_translation.permissions().is_user_accessible() {
                return Err(KernelAddressSpaceError::ActiveMappingUserAccessible);
            }
            if !active_translation.permissions().is_writable() {
                return Err(KernelAddressSpaceError::ActiveMappingNotWritable);
            }

            let candidate_translation = candidate
                .translate(VirtualAddress::new(virtual_address))
                .map_err(KernelAddressSpaceError::CandidatePageTable)?
                .ok_or(KernelAddressSpaceError::CandidateMappingConflict)?;
            if candidate_translation.physical_address().value() != physical
                || !candidate_translation.is_writable()
                || candidate_translation.is_executable()
                || candidate_translation.is_user_accessible()
            {
                return Err(KernelAddressSpaceError::CandidateMappingConflict);
            }

            report.pages_checked = report
                .pages_checked
                .checked_add(1)
                .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
            report.bytes_checked = report
                .bytes_checked
                .checked_add(PAGE_BYTES)
                .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
            physical = physical
                .checked_add(PAGE_BYTES)
                .ok_or(KernelAddressSpaceError::AddressOverflow)?;
        }
    }

    if report.allocatable_regions == 0 || report.pages_checked == 0 {
        return Err(KernelAddressSpaceError::EmptyAllocatableMap);
    }
    Ok(report)
}

/// Prove that the complete source-derived Buddy frame inventory is covered
/// by the same allocatable HHDM ranges audited in both the active and detached
/// page tables. The planner summary is recomputed from the exact memory-map and
/// reservation sources supplied here and compared with the earlier PMM parity
/// summary, preventing the admission check from silently using a different map.
///
/// Buddy plans contain only `Usable` and verified `ReclaimedBootloader` frames;
/// `audit_allocatable_hhdm` checks every page in those ranges (and may check a
/// safe superset). Thus every planned Buddy frame is proven reachable through
/// the candidate HHDM with writable, supervisor-only, non-executable mappings.
/// This does not claim zones, construct a Buddy manager, or activate CR3.
pub fn audit_buddy_hhdm_admission(
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    regions: &dyn MemoryRegionSource,
    reservations: Option<&dyn MemoryReservationSource>,
    frame_size: FrameSize,
    max_order: u8,
    classes: MemoryZoneClassPolicy,
    expected_summary: MemoryZonePlanSummary,
    hhdm_offset: u64,
) -> Result<BuddyHhdmAdmissionReport, KernelAddressSpaceError> {
    if frame_size.bytes() != PAGE_BYTES {
        return Err(KernelAddressSpaceError::BuddyPlanFrameSizeMismatch);
    }

    let summary =
        MemoryMapZonePlanner::summarize(regions, reservations, frame_size, max_order, classes)
            .map_err(KernelAddressSpaceError::BuddyZonePlan)?;

    if summary != expected_summary || summary.zone_count() == 0 || summary.frame_count() == 0 {
        return Err(KernelAddressSpaceError::BuddyPlanSummaryMismatch);
    }
    if summary.frame_size_bytes() != frame_size.bytes() {
        return Err(KernelAddressSpaceError::BuddyPlanFrameSizeMismatch);
    }

    let hhdm = audit_allocatable_hhdm(active, candidate, regions, hhdm_offset)?;
    let planned_bytes = summary
        .frame_count()
        .checked_mul(frame_size.bytes())
        .ok_or(KernelAddressSpaceError::AddressOverflow)?;
    if summary.frame_count() > hhdm.pages_checked() || planned_bytes > hhdm.bytes_checked() {
        return Err(KernelAddressSpaceError::BuddyPlanHhdmCoverageMismatch);
    }

    Ok(BuddyHhdmAdmissionReport {
        zone_count: summary.zone_count(),
        planned_frames: summary.frame_count(),
        frame_size_bytes: summary.frame_size_bytes(),
        hhdm,
    })
}

/// Ensure every allocated page-table workspace frame is reachable through the
/// candidate's own HHDM. This includes currently unused reserve frames because
/// they remain owned by the candidate workspace for later construction work.
pub fn audit_candidate_table_frames(
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    hhdm_offset: u64,
) -> Result<CandidateTableAuditReport, KernelAddressSpaceError> {
    let mut report = CandidateTableAuditReport {
        workspace_frames: 0,
        active_frames: 0,
    };
    for index in 0..candidate.table_frame_capacity() {
        let physical = candidate
            .table_frame_physical_address_at(index)
            .ok_or(KernelAddressSpaceError::MissingCandidateTableFrame)?;
        let virtual_address = hhdm_offset
            .checked_add(physical)
            .ok_or(KernelAddressSpaceError::AddressOverflow)?;
        let translation = candidate
            .translate(VirtualAddress::new(virtual_address))
            .map_err(KernelAddressSpaceError::CandidatePageTable)?
            .ok_or(KernelAddressSpaceError::CandidateTableFrameNotMapped)?;
        if translation.physical_address().value() != physical
            || !translation.is_writable()
            || translation.is_executable()
            || translation.is_user_accessible()
        {
            return Err(KernelAddressSpaceError::CandidateTableFrameNotMapped);
        }
        report.workspace_frames = report
            .workspace_frames
            .checked_add(1)
            .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
        if candidate.table_frame_is_active(index) == Some(true) {
            report.active_frames = report
                .active_frames
                .checked_add(1)
                .ok_or(KernelAddressSpaceError::MappingCountOverflow)?;
        }
    }
    if report.workspace_frames != candidate.table_frame_capacity() as u64
        || report.active_frames != candidate.used_table_frames() as u64
    {
        return Err(KernelAddressSpaceError::MissingCandidateTableFrame);
    }
    Ok(report)
}

fn is_canonical(address: u64, linear_address_bits: u8) -> bool {
    if !(48..=57).contains(&linear_address_bits) {
        return false;
    }
    let lower_mask = (1u64 << linear_address_bits) - 1;
    let upper_mask = !lower_mask;
    let sign_bit = 1u64 << (linear_address_bits - 1);
    let expected_upper = if address & sign_bit == 0 {
        0
    } else {
        upper_mask
    };
    address & upper_mask == expected_upper
}
