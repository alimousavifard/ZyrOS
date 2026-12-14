// SPDX-License-Identifier: MIT OR Apache-2.0
//! Focused, allocation-free APIC resource-registry contract cases.

use super::*;

/// Bounded, allocation-free regression contract for APIC resource planning.
pub(crate) fn test_resource_registry_contract() -> bool {
    const RESERVED: [MemoryRegion; 1] = [MemoryRegion {
        base: 0xfec0_0000,
        length: 0x2000,
        kind: MemoryRegionKind::Reserved,
    }];
    const USABLE_LAPIC: [MemoryRegion; 1] = [MemoryRegion {
        base: 0xfee0_0000,
        length: PAGE_BYTES,
        kind: MemoryRegionKind::Usable,
    }];
    const RESERVED_MAPPED_IOAPIC: [MemoryRegion; 1] = [MemoryRegion {
        base: 0xfec0_0000,
        length: PAGE_BYTES,
        kind: MemoryRegionKind::ReservedMapped,
    }];
    const OVERLAPPING_MEMORY_REGIONS: [MemoryRegion; 2] = [
        MemoryRegion {
            base: 0x1000,
            length: 0x2000,
            kind: MemoryRegionKind::Reserved,
        },
        MemoryRegion {
            base: 0x2000,
            length: 0x1000,
            kind: MemoryRegionKind::Reserved,
        },
    ];
    const OVERFLOW_MEMORY_REGION: [MemoryRegion; 1] = [MemoryRegion {
        base: u64::MAX - 0x7ff,
        length: 0x1000,
        kind: MemoryRegionKind::Reserved,
    }];
    const EMPTY_MEMORY_REGION: [MemoryRegion; 1] = [MemoryRegion {
        base: 0x1000,
        length: 0,
        kind: MemoryRegionKind::Reserved,
    }];

    let candidates = [IoApicCandidate {
        id: 2,
        physical_address: 0xfec0_0000,
        gsi_base: 0,
    }];
    let valid = match ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        40,
        &RESERVED,
    ) {
        Ok(registry) => registry,
        Err(_) => return false,
    };
    if valid.local_apic_page().physical_base() != 0xfee0_0000
        || valid.io_apic_count() != 1
        || valid.io_apic(0).map(|entry| entry.id()) != Some(2)
        || valid.io_apic(0).map(|entry| entry.gsi_base()) != Some(0)
        || valid.io_apic(1).is_some()
        || !valid.is_candidate_only()
    {
        return false;
    }

    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        false,
        true,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::CpuApicUnsupported)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        false,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::BootProcessorMissingFromMadt)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        53,
        &RESERVED,
    ) != Err(ApicResourceError::InvalidPhysicalAddressWidth)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        40,
        &USABLE_LAPIC,
    ) != Err(ApicResourceError::ResourceOverlapsNonReservedMemory)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        40,
        &RESERVED_MAPPED_IOAPIC,
    ) != Err(ApicResourceError::ResourceOverlapsNonReservedMemory)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0001,
        &candidates,
        true,
        true,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::InvalidMmioAddress)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(0x1_0000_0000, &[], true, true, 32, &RESERVED)
        != Err(ApicResourceError::AddressOutsidePhysicalWidth)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &[IoApicCandidate {
            id: 2,
            physical_address: 0xfee0_0000,
            gsi_base: 0,
        }],
        true,
        true,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::OverlappingApicResources)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &[
            IoApicCandidate {
                id: 2,
                physical_address: 0xfec0_0000,
                gsi_base: 0,
            },
            IoApicCandidate {
                id: 2,
                physical_address: 0xfec0_1000,
                gsi_base: 24,
            },
        ],
        true,
        true,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::DuplicateIoApicId)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &[
            IoApicCandidate {
                id: 2,
                physical_address: 0xfec0_0000,
                gsi_base: 0,
            },
            IoApicCandidate {
                id: 3,
                physical_address: 0xfec0_1000,
                gsi_base: 0,
            },
        ],
        true,
        true,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::DuplicateGsiBase)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &[
            IoApicCandidate {
                id: 2,
                physical_address: 0xfec0_0000,
                gsi_base: 0,
            },
            IoApicCandidate {
                id: 3,
                physical_address: 0xfec0_0000,
                gsi_base: 24,
            },
        ],
        true,
        true,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::DuplicateOrOverlappingIoApicAddress)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(0xfee0_0000, &candidates, true, true, 40, &[])
        != Err(ApicResourceError::InvalidMemoryMap)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        40,
        &OVERLAPPING_MEMORY_REGIONS,
    ) != Err(ApicResourceError::InvalidMemoryMap)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        40,
        &OVERFLOW_MEMORY_REGION,
    ) != Err(ApicResourceError::InvalidMemoryMap)
    {
        return false;
    }
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        40,
        &EMPTY_MEMORY_REGION,
    ) != Err(ApicResourceError::InvalidMemoryMap)
    {
        return false;
    }
    let too_many_io_apics = [IoApicCandidate::EMPTY; MAX_IO_APICS + 1];
    if ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &too_many_io_apics,
        true,
        true,
        40,
        &RESERVED,
    ) != Err(ApicResourceError::TooManyIoApics)
    {
        return false;
    }

    true
}

/// Verify that APIC alias reconciliation requires exact UC and safe permissions.
pub(crate) fn test_apic_alias_policy_contract() -> bool {
    let pat = PatSnapshot::from_raw(0x0007_0406_0007_0406);
    let empty = match audit_alias_records(0xfee0_0000, pat, &[]) {
        Ok(audit) => audit,
        Err(_) => return false,
    };
    if empty.physical_start() != 0xfee0_0000 || empty.pat_index().value() != 3 {
        return false;
    }

    let uc_alias = [PageTableLeafRecord::contract_fixture(
        0xfee0_0000,
        PAGE_BYTES,
        3,
        true,
        false,
        false,
    )];
    let uc = match audit_alias_records(0xfee0_0000, pat, &uc_alias) {
        Ok(audit) => audit,
        Err(_) => return false,
    };
    if uc.physical_start() != 0xfee0_0000 || uc.pat_index().value() != 3 {
        return false;
    }

    let write_back_alias = [PageTableLeafRecord::contract_fixture(
        0xfee0_0000,
        PAGE_BYTES,
        0,
        true,
        false,
        false,
    )];
    if audit_alias_records(0xfee0_0000, pat, &write_back_alias)
        != Err(ApicAliasAuditError::Pat(
            PatError::ConflictingAliasMemoryType,
        ))
    {
        return false;
    }

    let executable_alias = [PageTableLeafRecord::contract_fixture(
        0xfee0_0000,
        PAGE_BYTES,
        3,
        true,
        true,
        false,
    )];
    if audit_alias_records(0xfee0_0000, pat, &executable_alias)
        != Err(ApicAliasAuditError::Pat(
            PatError::ConflictingAliasPermissions,
        ))
    {
        return false;
    }

    let user_alias = [PageTableLeafRecord::contract_fixture(
        0xfee0_0000,
        PAGE_BYTES,
        3,
        true,
        false,
        true,
    )];
    if audit_alias_records(0xfee0_0000, pat, &user_alias)
        != Err(ApicAliasAuditError::Pat(
            PatError::ConflictingAliasPermissions,
        ))
    {
        return false;
    }

    true
}
