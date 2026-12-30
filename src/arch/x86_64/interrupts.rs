// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only APIC platform-resource discovery.
//!
//! This module converts validated ACPI MADT facts into a bounded, immutable
//! candidate-resource registry. It performs no MSR access, MMIO, port I/O,
//! page-table mutation, interrupt masking, or interrupt enablement. A registry
//! entry is descriptive metadata only and is not authority to map or access a
//! device.

use crate::boot::acpi::madt::MadtSnapshot;

#[cfg(any(
    feature = "qemu-buddy-page-table-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
// GATE-02a: compiled in normal boot for the calibration/audit
// submodules; the transaction body itself is isolated-profile
// machinery and is dead (LTO-stripped) in production.
#[cfg_attr(
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )),
    allow(dead_code)
)]
pub mod active_apic_mapping;
#[cfg(any(
    feature = "qemu-buddy-page-table-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
// GATE-02a: compiled in normal boot for the calibration/audit
// submodules; the transaction body itself is isolated-profile
// machinery and is dead (LTO-stripped) in production.
#[cfg_attr(
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )),
    allow(dead_code)
)]
pub mod active_apic_transaction;
pub mod apic_base;
#[cfg(feature = "qemu-buddy-page-table-test")]
pub mod apic_discovery;
#[cfg(any(
    feature = "qemu-buddy-page-table-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
// GATE-02a: compiled in normal boot for the calibration/audit
// submodules; the transaction body itself is isolated-profile
// machinery and is dead (LTO-stripped) in production.
#[cfg_attr(
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )),
    allow(dead_code)
)]
pub mod apic_mapping;
use crate::memory::{MemoryRegion, MemoryRegionKind};

use super::paging_inspect::{
    PageTableFrameRecord, PageTableInspectError, PageTableInspector, PageTableLeafRecord,
};
use super::pat::{MmioAliasAudit, PatError, PatSnapshot};

const PAGE_BYTES: u64 = 4096;
pub(crate) const APIC_ALIAS_RECORD_CAPACITY: usize = 32;
const MAX_IO_APICS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmioPage {
    physical_base: u64,
}

impl MmioPage {
    pub const fn physical_base(self) -> u64 {
        self.physical_base
    }

    pub const fn byte_length(self) -> u64 {
        PAGE_BYTES
    }

    pub const fn physical_end(self) -> u64 {
        self.physical_base + PAGE_BYTES
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoApicResource {
    id: u8,
    gsi_base: u32,
    page: MmioPage,
}

impl IoApicResource {
    pub const fn id(self) -> u8 {
        self.id
    }

    pub const fn gsi_base(self) -> u32 {
        self.gsi_base
    }

    pub const fn page(self) -> MmioPage {
        self.page
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApicResourceRegistry {
    local_apic_page: MmioPage,
    io_apics: [IoApicResource; MAX_IO_APICS],
    io_apic_count: u8,
}

impl ApicResourceRegistry {
    /// Build a candidate-only resource registry from an already validated MADT.
    ///
    /// The boot processor must be represented by an enabled MADT processor
    /// record. Candidate pages must be 4 KiB aligned, fit the CPU physical
    /// address width, and not overlap any non-`Reserved` boot memory-map range.
    /// Gaps in the normalized memory map are permitted because MADT is the
    /// firmware authority identifying these device resources; this method
    /// still grants no mapping or register-access authority.
    pub fn from_madt(
        madt: &MadtSnapshot,
        apic_supported: bool,
        boot_apic_id: u32,
        physical_address_bits: u8,
        memory_regions: &[MemoryRegion],
    ) -> Result<Self, ApicResourceError> {
        let boot_processor_enabled = madt
            .processors()
            .iter()
            .any(|processor| processor.apic_id() == boot_apic_id && processor.is_enabled());

        let mut candidates = [IoApicCandidate::EMPTY; MAX_IO_APICS];
        let io_apics = madt.io_apics();
        if io_apics.len() > MAX_IO_APICS {
            return Err(ApicResourceError::TooManyIoApics);
        }
        for (index, descriptor) in io_apics.iter().enumerate() {
            candidates[index] = IoApicCandidate {
                id: descriptor.id(),
                physical_address: descriptor.address() as u64,
                gsi_base: descriptor.gsi_base(),
            };
        }

        Self::build_from_candidates(
            madt.local_apic_address(),
            &candidates[..io_apics.len()],
            apic_supported,
            boot_processor_enabled,
            physical_address_bits,
            memory_regions,
        )
    }

    fn build_from_candidates(
        local_apic_address: u64,
        io_apics: &[IoApicCandidate],
        apic_supported: bool,
        boot_processor_enabled: bool,
        physical_address_bits: u8,
        memory_regions: &[MemoryRegion],
    ) -> Result<Self, ApicResourceError> {
        if !apic_supported {
            return Err(ApicResourceError::CpuApicUnsupported);
        }
        if !boot_processor_enabled {
            return Err(ApicResourceError::BootProcessorMissingFromMadt);
        }
        if !(32..=52).contains(&physical_address_bits) {
            return Err(ApicResourceError::InvalidPhysicalAddressWidth);
        }
        if io_apics.len() > MAX_IO_APICS {
            return Err(ApicResourceError::TooManyIoApics);
        }

        validate_memory_map(memory_regions)?;

        let local_apic_page = validate_mmio_page(local_apic_address, physical_address_bits)?;
        validate_page_memory_class(local_apic_page, memory_regions)?;

        let mut resources = [IoApicResource::EMPTY; MAX_IO_APICS];
        for (index, candidate) in io_apics.iter().copied().enumerate() {
            let page = validate_mmio_page(candidate.physical_address, physical_address_bits)?;
            validate_page_memory_class(page, memory_regions)?;

            if pages_overlap(local_apic_page, page) {
                return Err(ApicResourceError::OverlappingApicResources);
            }

            for existing in resources[..index].iter().copied() {
                if existing.id == candidate.id {
                    return Err(ApicResourceError::DuplicateIoApicId);
                }
                if existing.gsi_base == candidate.gsi_base {
                    return Err(ApicResourceError::DuplicateGsiBase);
                }
                if pages_overlap(existing.page, page) {
                    return Err(ApicResourceError::DuplicateOrOverlappingIoApicAddress);
                }
            }

            resources[index] = IoApicResource {
                id: candidate.id,
                gsi_base: candidate.gsi_base,
                page,
            };
        }

        Ok(Self {
            local_apic_page,
            io_apics: resources,
            io_apic_count: io_apics.len() as u8,
        })
    }

    /// Audit every active-root alias of the Local APIC and each IOAPIC page.
    ///
    /// If alias storage is exhausted, no audit set or token is returned; the
    /// written prefix must never be used.
    ///
    /// # Safety
    /// `active_page_table_frames` must be the complete successful result of
    /// `PageTableInspector::inventory_table_frames` for `inspector`. The caller
    /// must ensure no CPU or component mutates the active root or IA32_PAT
    /// between inventory, audit and the later mapping operation.
    pub(crate) unsafe fn audit_active_aliases(
        &self,
        inspector: &PageTableInspector<'_>,
        active_page_table_frames: &[PageTableFrameRecord],
        pat_snapshot: PatSnapshot,
        alias_storage: &mut [PageTableLeafRecord],
    ) -> Result<ApicAliasAuditSet, ApicAliasAuditError> {
        let root = active_page_table_frames
            .first()
            .ok_or(ApicAliasAuditError::MissingActivePageTableInventory)?;
        if root.physical_address() != inspector.root_physical_address()
            || root.level() != inspector.levels()
        {
            return Err(ApicAliasAuditError::ActivePageTableInventoryMismatch);
        }
        if alias_storage.is_empty() {
            return Err(ApicAliasAuditError::AliasStorageUnavailable);
        }

        let (local_apic, local_apic_alias_count) =
            audit_one_apic_page(inspector, pat_snapshot, self.local_apic_page, alias_storage)?;

        let mut io_apics = [None; MAX_IO_APICS];
        let mut io_apic_alias_counts = [0u16; MAX_IO_APICS];
        for index in 0..self.io_apic_count as usize {
            let resource = self
                .io_apic(index)
                .ok_or(ApicAliasAuditError::MissingIoApicResource)?;
            let (audit, alias_count) =
                audit_one_apic_page(inspector, pat_snapshot, resource.page, alias_storage)?;
            io_apics[index] = Some(audit);
            io_apic_alias_counts[index] = alias_count;
        }

        Ok(ApicAliasAuditSet {
            pat_snapshot,
            local_apic,
            local_apic_alias_count,
            io_apics,
            io_apic_alias_counts,
            io_apic_count: self.io_apic_count,
        })
    }

    pub const fn local_apic_page(&self) -> MmioPage {
        self.local_apic_page
    }

    pub const fn io_apic_count(&self) -> usize {
        self.io_apic_count as usize
    }

    pub fn io_apic(&self, index: usize) -> Option<IoApicResource> {
        if index < self.io_apic_count as usize {
            Some(self.io_apics[index])
        } else {
            None
        }
    }

    /// This registry is intentionally descriptive and never authorizes access.
    pub const fn is_candidate_only(&self) -> bool {
        true
    }
}

/// Complete, PAT-bound alias evidence for the candidate APIC pages.
///
/// Tokens are created only after the active-root collector completes each
/// page inventory and the PAT policy accepts every overlapping alias. The
/// set is descriptive until a later detached-mapping transaction consumes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApicAliasAuditSet {
    pat_snapshot: PatSnapshot,
    local_apic: MmioAliasAudit,
    local_apic_alias_count: u16,
    io_apics: [Option<MmioAliasAudit>; MAX_IO_APICS],
    io_apic_alias_counts: [u16; MAX_IO_APICS],
    io_apic_count: u8,
}

impl ApicAliasAuditSet {
    pub const fn pat_snapshot(self) -> PatSnapshot {
        self.pat_snapshot
    }

    pub const fn local_apic_audit(self) -> MmioAliasAudit {
        self.local_apic
    }

    pub const fn local_apic_alias_count(self) -> usize {
        self.local_apic_alias_count as usize
    }

    pub const fn io_apic_count(self) -> usize {
        self.io_apic_count as usize
    }

    pub fn io_apic_audit(self, index: usize) -> Option<MmioAliasAudit> {
        if index < self.io_apic_count as usize {
            self.io_apics[index]
        } else {
            None
        }
    }

    pub fn io_apic_alias_count(self, index: usize) -> Option<usize> {
        if index < self.io_apic_count as usize {
            Some(self.io_apic_alias_counts[index] as usize)
        } else {
            None
        }
    }
}

/// Fail-closed errors while auditing active aliases of candidate APIC pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApicAliasAuditError {
    MissingActivePageTableInventory,
    ActivePageTableInventoryMismatch,
    AliasStorageUnavailable,
    MissingIoApicResource,
    PageTable(PageTableInspectError),
    Pat(PatError),
}

impl ApicAliasAuditError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingActivePageTableInventory => "active page-table frame inventory is missing",
            Self::ActivePageTableInventoryMismatch => {
                "active page-table frame inventory does not match the inspected root"
            }
            Self::AliasStorageUnavailable => "APIC alias inventory storage is empty",
            Self::MissingIoApicResource => "APIC registry is missing an IOAPIC descriptor",
            Self::PageTable(error) => error.as_str(),
            Self::Pat(error) => error.as_str(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IoApicCandidate {
    id: u8,
    physical_address: u64,
    gsi_base: u32,
}

impl IoApicCandidate {
    const EMPTY: Self = Self {
        id: 0,
        physical_address: 0,
        gsi_base: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApicResourceError {
    CpuApicUnsupported,
    BootProcessorMissingFromMadt,
    InvalidPhysicalAddressWidth,
    InvalidMmioAddress,
    AddressOutsidePhysicalWidth,
    TooManyIoApics,
    DuplicateIoApicId,
    DuplicateGsiBase,
    DuplicateOrOverlappingIoApicAddress,
    OverlappingApicResources,
    InvalidMemoryMap,
    ResourceOverlapsNonReservedMemory,
}

impl ApicResourceError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CpuApicUnsupported => "CPUID reports no local APIC capability",
            Self::BootProcessorMissingFromMadt => {
                "the boot processor is not enabled in the validated MADT"
            }
            Self::InvalidPhysicalAddressWidth => "CPU physical-address width is unsupported",
            Self::InvalidMmioAddress => "APIC MMIO base is zero or not 4 KiB aligned",
            Self::AddressOutsidePhysicalWidth => {
                "APIC MMIO page exceeds the CPU physical-address width"
            }
            Self::TooManyIoApics => "MADT IOAPIC count exceeds the registry capacity",
            Self::DuplicateIoApicId => "MADT contains a duplicate IOAPIC identifier",
            Self::DuplicateGsiBase => "MADT contains duplicate IOAPIC GSI bases",
            Self::DuplicateOrOverlappingIoApicAddress => {
                "MADT IOAPIC pages are duplicate or overlap"
            }
            Self::OverlappingApicResources => "Local APIC and IOAPIC pages overlap",
            Self::InvalidMemoryMap => "normalized memory map is malformed",
            Self::ResourceOverlapsNonReservedMemory => {
                "APIC MMIO page overlaps a non-Reserved memory-map region"
            }
        }
    }
}

fn audit_one_apic_page(
    inspector: &PageTableInspector<'_>,
    pat_snapshot: PatSnapshot,
    page: MmioPage,
    alias_storage: &mut [PageTableLeafRecord],
) -> Result<(MmioAliasAudit, u16), ApicAliasAuditError> {
    let alias_count = inspector
        .collect_physical_aliases(page.physical_base(), page.byte_length(), alias_storage)
        .map_err(ApicAliasAuditError::PageTable)?;
    let alias_count_u16 =
        u16::try_from(alias_count).map_err(|_| ApicAliasAuditError::AliasStorageUnavailable)?;

    let audit = audit_alias_records(
        page.physical_base(),
        pat_snapshot,
        &alias_storage[..alias_count],
    )?;

    Ok((audit, alias_count_u16))
}

fn audit_alias_records(
    physical_base: u64,
    pat_snapshot: PatSnapshot,
    aliases: &[PageTableLeafRecord],
) -> Result<MmioAliasAudit, ApicAliasAuditError> {
    // SAFETY: the production caller passes the complete successful result of
    // collect_physical_aliases for this exact 4 KiB page. The contract test
    // passes a complete synthetic fixture. The caller also keeps the active
    // page tables and PAT snapshot stable throughout the audit.
    unsafe { pat_snapshot.audit_mmio_page_aliases(physical_base, aliases) }
        .map_err(ApicAliasAuditError::Pat)
}

fn validate_mmio_page(
    physical_base: u64,
    physical_address_bits: u8,
) -> Result<MmioPage, ApicResourceError> {
    if physical_base == 0 || !physical_base.is_multiple_of(PAGE_BYTES) {
        return Err(ApicResourceError::InvalidMmioAddress);
    }
    let physical_limit = 1u64
        .checked_shl(physical_address_bits as u32)
        .ok_or(ApicResourceError::InvalidPhysicalAddressWidth)?;
    let physical_end = physical_base
        .checked_add(PAGE_BYTES)
        .ok_or(ApicResourceError::AddressOutsidePhysicalWidth)?;
    if physical_end > physical_limit {
        return Err(ApicResourceError::AddressOutsidePhysicalWidth);
    }
    Ok(MmioPage { physical_base })
}

fn validate_memory_map(regions: &[MemoryRegion]) -> Result<(), ApicResourceError> {
    if regions.is_empty() {
        return Err(ApicResourceError::InvalidMemoryMap);
    }

    let mut previous_end = 0u64;
    for (index, region) in regions.iter().copied().enumerate() {
        if region.length == 0 {
            return Err(ApicResourceError::InvalidMemoryMap);
        }
        let end = region
            .base
            .checked_add(region.length)
            .ok_or(ApicResourceError::InvalidMemoryMap)?;
        if index != 0 && region.base < previous_end {
            return Err(ApicResourceError::InvalidMemoryMap);
        }
        previous_end = end;
    }
    Ok(())
}

fn validate_page_memory_class(
    page: MmioPage,
    regions: &[MemoryRegion],
) -> Result<(), ApicResourceError> {
    let page_end = page
        .physical_base
        .checked_add(PAGE_BYTES)
        .ok_or(ApicResourceError::InvalidMmioAddress)?;

    for region in regions.iter().copied() {
        let region_end = region
            .base
            .checked_add(region.length)
            .ok_or(ApicResourceError::InvalidMemoryMap)?;
        let overlaps = page.physical_base < region_end && region.base < page_end;
        if overlaps && !matches!(region.kind, MemoryRegionKind::Reserved) {
            return Err(ApicResourceError::ResourceOverlapsNonReservedMemory);
        }
    }
    Ok(())
}

fn pages_overlap(left: MmioPage, right: MmioPage) -> bool {
    left.physical_base < right.physical_end() && right.physical_base < left.physical_end()
}

impl IoApicResource {
    const EMPTY: Self = Self {
        id: 0,
        gsi_base: 0,
        page: MmioPage { physical_base: 0 },
    };
}

mod resource_contract;

/// Bounded, allocation-free regression contract for APIC resource planning.
pub(crate) fn test_resource_registry_contract() -> bool {
    resource_contract::test_resource_registry_contract()
}

pub(crate) fn test_apic_alias_policy_contract() -> bool {
    resource_contract::test_apic_alias_policy_contract()
}

#[cfg(feature = "qemu-buddy-page-table-test")]
pub(crate) fn test_apic_discovery_contract() -> bool {
    apic_discovery::test_contract()
}
