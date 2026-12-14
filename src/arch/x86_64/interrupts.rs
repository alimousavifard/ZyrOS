// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only APIC platform-resource discovery.
//!
//! This module converts validated ACPI MADT facts into a bounded, immutable
//! candidate-resource registry. It performs no MSR access, MMIO, port I/O,
//! page-table mutation, interrupt masking, or interrupt enablement. A registry
//! entry is descriptive metadata only and is not authority to map or access a
//! device.

use crate::boot::acpi::madt::MadtSnapshot;
use crate::memory::{MemoryRegion, MemoryRegionKind};

const PAGE_BYTES: u64 = 4096;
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

fn validate_mmio_page(
    physical_base: u64,
    physical_address_bits: u8,
) -> Result<MmioPage, ApicResourceError> {
    if physical_base == 0 || physical_base % PAGE_BYTES != 0 {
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
