// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure APIC register decoder and GSI topology contract cases.

use super::super::{IoApicCandidate, MemoryRegion, MemoryRegionKind};
use super::*;

const RESERVED_IO_APIC_PAGES: [MemoryRegion; 1] = [MemoryRegion {
    base: 0xfec0_0000,
    length: 0x2000,
    kind: MemoryRegionKind::Reserved,
}];

#[inline(never)]
fn registry_with_second_gsi_base(second_gsi_base: u32) -> Option<ApicResourceRegistry> {
    let candidates = [
        IoApicCandidate {
            id: 2,
            physical_address: 0xfec0_0000,
            gsi_base: 0,
        },
        IoApicCandidate {
            id: 3,
            physical_address: 0xfec0_1000,
            gsi_base: second_gsi_base,
        },
    ];
    ApicResourceRegistry::build_from_candidates(
        0xfee0_0000,
        &candidates,
        true,
        true,
        40,
        &RESERVED_IO_APIC_PAGES,
    )
    .ok()
}

#[inline(never)]
fn snapshots_with_23_entries() -> Option<[IoApicRegisterSnapshot; 2]> {
    Some([
        IoApicRegisterSnapshot::decode(0x0200_0000, 0x0017_0011).ok()?,
        IoApicRegisterSnapshot::decode(0x0300_0000, 0x0017_0011).ok()?,
    ])
}

#[inline(never)]
pub(crate) fn test_contract() -> bool {
    test_local_apic_version_decoder()
        && test_io_apic_id_decoder()
        && test_io_apic_version_decoder()
        && test_gsi_range_derivation()
}

#[inline(never)]
fn test_local_apic_version_decoder() -> bool {
    let decoded = match LocalApicVersion::decode(0x0106_0014) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if decoded.version() != 0x14
        || decoded.max_lvt_entry() != 6
        || decoded.lvt_entry_count() != 7
        || !decoded.eoi_broadcast_suppression_supported()
    {
        return false;
    }

    let minimum = match LocalApicVersion::decode(0x0000_0010) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let maximum = match LocalApicVersion::decode(0x0000_0015) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let bit_23_lvt = match LocalApicVersion::decode(0x0080_0010) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let maximum_lvt = match LocalApicVersion::decode(0x00ff_0010) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if minimum.version() != 0x10
        || minimum.eoi_broadcast_suppression_supported()
        || maximum.version() != 0x15
        || bit_23_lvt.max_lvt_entry() != 128
        || bit_23_lvt.lvt_entry_count() != 129
        || maximum_lvt.max_lvt_entry() != 255
        || maximum_lvt.lvt_entry_count() != 256
    {
        return false;
    }

    for reserved_bit in (8u32..=15).chain(25u32..=31) {
        if LocalApicVersion::decode((1u32 << reserved_bit) | 0x14)
            != Err(ApicDiscoveryError::ReservedLocalApicVersionBits)
        {
            return false;
        }
    }

    if LocalApicVersion::decode(0x0200_0010)
        != Err(ApicDiscoveryError::ReservedLocalApicVersionBits)
    {
        return false;
    }

    for version in 0u32..=0xff {
        let decoded = LocalApicVersion::decode(version);
        if (0x10..=0x15).contains(&version) {
            if decoded.is_err() {
                return false;
            }
        } else if decoded != Err(ApicDiscoveryError::UnsupportedLocalApicVersion) {
            return false;
        }
    }

    true
}

#[inline(never)]
fn test_io_apic_id_decoder() -> bool {
    for id in [0u8, 1, 2, 15] {
        let decoded = match IoApicId::decode((id as u32) << 24, 0x11) {
            Ok(value) => value,
            Err(_) => return false,
        };
        if decoded.id() != id || decoded.pch_scratchpad_flag() {
            return false;
        }
    }

    for reserved_bit in (0u32..=23).chain(28u32..=31) {
        if IoApicId::decode(1u32 << reserved_bit, 0x11)
            != Err(ApicDiscoveryError::ReservedIoApicIdBits)
        {
            return false;
        }
    }

    for reserved_bit in (0u32..=14).chain(16u32..=23).chain(28u32..=31) {
        if IoApicId::decode(1u32 << reserved_bit, 0x20)
            != Err(ApicDiscoveryError::ReservedIoApicIdBits)
        {
            return false;
        }
    }

    let pch_scratchpad = match IoApicId::decode(0x0200_8000, 0x20) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if pch_scratchpad.id() != 2 || !pch_scratchpad.pch_scratchpad_flag() {
        return false;
    }
    if IoApicId::decode(0x0200_8000, 0x11) != Err(ApicDiscoveryError::ReservedIoApicIdBits) {
        return false;
    }

    true
}

#[inline(never)]
fn test_io_apic_version_decoder() -> bool {
    let legacy = match IoApicVersion::decode(0x0017_0011) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let current = match IoApicVersion::decode(0x0077_0020) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if legacy.version() != 0x11
        || legacy.max_redirection_entry() != 23
        || legacy.redirection_entry_count() != 24
        || current.version() != 0x20
        || current.max_redirection_entry() != 119
        || current.redirection_entry_count() != 120
        || current.pch_pin_assertion_register_flag()
    {
        return false;
    }

    for reserved_bit in (8u32..=15).chain(24u32..=31) {
        if IoApicVersion::decode((1u32 << reserved_bit) | 0x11)
            != Err(ApicDiscoveryError::ReservedIoApicVersionBits)
        {
            return false;
        }
    }

    for reserved_bit in (8u32..=14).chain(24u32..=31) {
        if IoApicVersion::decode((1u32 << reserved_bit) | 0x20)
            != Err(ApicDiscoveryError::ReservedIoApicVersionBits)
        {
            return false;
        }
    }

    let pch_prq = match IoApicVersion::decode(0x0077_8020) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if !pch_prq.pch_pin_assertion_register_flag() {
        return false;
    }

    for version in 0u32..=0xff {
        if version != 0x11 && version != 0x20 {
            if IoApicVersion::decode(version) != Err(ApicDiscoveryError::UnsupportedIoApicVersion) {
                return false;
            }
        }
    }

    for maximum in 0u32..=0xff {
        let raw = (maximum << 16) | 0x11;
        if maximum == 23 {
            if IoApicVersion::decode(raw).is_err() {
                return false;
            }
        } else if IoApicVersion::decode(raw)
            != Err(ApicDiscoveryError::UnsupportedMaximumRedirectionEntry)
        {
            return false;
        }
    }

    for maximum in 0u32..=119 {
        let raw = (maximum << 16) | 0x20;
        if IoApicVersion::decode(raw).map(IoApicVersion::max_redirection_entry) != Ok(maximum as u8)
        {
            return false;
        }
    }

    for maximum in 120u32..=0xff {
        let raw = (maximum << 16) | 0x20;
        if IoApicVersion::decode(raw) != Err(ApicDiscoveryError::UnsupportedMaximumRedirectionEntry)
        {
            return false;
        }
    }

    let pch_snapshot = match IoApicRegisterSnapshot::decode(0x0200_8000, 0x0077_8020) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if pch_snapshot.id() != 2
        || !pch_snapshot.pch_scratchpad_flag()
        || !pch_snapshot.version().pch_pin_assertion_register_flag()
    {
        return false;
    }

    true
}

#[inline(never)]
fn test_gsi_range_derivation() -> bool {
    test_adjacent_gsi_ranges()
        && test_gsi_snapshot_count_mismatch()
        && test_gsi_id_mismatch()
        && test_overlapping_gsi_ranges()
        && test_gsi_range_overflow()
        && test_gsi_upper_boundary()
}

#[inline(never)]
fn test_adjacent_gsi_ranges() -> bool {
    let registry = match registry_with_second_gsi_base(24) {
        Some(value) => value,
        None => return false,
    };
    let snapshots = match snapshots_with_23_entries() {
        Some(value) => value,
        None => return false,
    };
    let ranges = match derive_io_apic_gsi_ranges(&registry, &snapshots) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let first = match ranges.get(0) {
        Some(value) => value,
        None => return false,
    };
    let second = match ranges.get(1) {
        Some(value) => value,
        None => return false,
    };
    ranges.len() == 2
        && ranges.get(2).is_none()
        && first.registry_index() == 0
        && first.io_apic_id() == 2
        && first.first() == 0
        && first.last_inclusive() == 23
        && first.contains(23)
        && !first.contains(24)
        && second.registry_index() == 1
        && second.io_apic_id() == 3
        && second.first() == 24
        && second.last_inclusive() == 47
        && second.contains(24)
        && second.contains(47)
}

#[inline(never)]
fn test_gsi_snapshot_count_mismatch() -> bool {
    let registry = match registry_with_second_gsi_base(24) {
        Some(value) => value,
        None => return false,
    };
    let snapshots = match snapshots_with_23_entries() {
        Some(value) => value,
        None => return false,
    };
    derive_io_apic_gsi_ranges(&registry, &snapshots[..1])
        == Err(ApicDiscoveryError::IoApicCountMismatch)
}

#[inline(never)]
fn test_gsi_id_mismatch() -> bool {
    let registry = match registry_with_second_gsi_base(24) {
        Some(value) => value,
        None => return false,
    };
    let first = match IoApicRegisterSnapshot::decode(0x0200_0000, 0x0017_0011) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let wrong_second = match IoApicRegisterSnapshot::decode(0x0400_0000, 0x0017_0011) {
        Ok(value) => value,
        Err(_) => return false,
    };
    derive_io_apic_gsi_ranges(&registry, &[first, wrong_second])
        == Err(ApicDiscoveryError::IoApicIdMismatch)
}

#[inline(never)]
fn test_overlapping_gsi_ranges() -> bool {
    let registry = match registry_with_second_gsi_base(20) {
        Some(value) => value,
        None => return false,
    };
    let snapshots = match snapshots_with_23_entries() {
        Some(value) => value,
        None => return false,
    };
    derive_io_apic_gsi_ranges(&registry, &snapshots)
        == Err(ApicDiscoveryError::OverlappingGsiRanges)
}

#[inline(never)]
fn test_gsi_range_overflow() -> bool {
    let registry = match registry_with_second_gsi_base(u32::MAX - 10) {
        Some(value) => value,
        None => return false,
    };
    let snapshots = match snapshots_with_23_entries() {
        Some(value) => value,
        None => return false,
    };
    derive_io_apic_gsi_ranges(&registry, &snapshots) == Err(ApicDiscoveryError::GsiRangeOverflow)
}

#[inline(never)]
fn test_gsi_upper_boundary() -> bool {
    let registry = match registry_with_second_gsi_base(u32::MAX - 119) {
        Some(value) => value,
        None => return false,
    };
    let first = match IoApicRegisterSnapshot::decode(0x0200_0000, 0x0017_0011) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let second = match IoApicRegisterSnapshot::decode(0x0300_0000, 0x0077_0020) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let ranges = match derive_io_apic_gsi_ranges(&registry, &[first, second]) {
        Ok(value) => value,
        Err(_) => return false,
    };
    ranges.get(1).map(IoApicGsiRange::last_inclusive) == Some(u32::MAX)
}
