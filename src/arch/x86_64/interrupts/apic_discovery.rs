// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure xAPIC/IOAPIC register decoding and bounded GSI topology contracts.
//!
//! This module is compiled only by the QEMU validation feature. It performs
//! no MMIO, volatile access, MSR access, page-table mutation or interrupt work.

use super::{ApicResourceRegistry, MAX_IO_APICS};

const LOCAL_APIC_VERSION_ALLOWED_MASK: u32 = 0x017f_00ff;
const LOCAL_APIC_EOI_BROADCAST_SUPPRESSION: u32 = 1 << 24;
const IO_APIC_ID_82093AA_ALLOWED_MASK: u32 = 0x0f00_0000;
const IO_APIC_ID_PCH_ALLOWED_MASK: u32 = 0x0f00_8000;
const IO_APIC_VERSION_82093AA_ALLOWED_MASK: u32 = 0x00ff_00ff;
const IO_APIC_VERSION_PCH_ALLOWED_MASK: u32 = 0x00ff_80ff;
const IO_APIC_PCH_BIT_15: u32 = 1 << 15;
const MAX_SUPPORTED_IO_APIC_REDIRECTION_ENTRY: u8 = 119;

/// Decoded, read-only Local APIC Version register fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LocalApicVersion {
    version: u8,
    max_lvt_entry: u8,
    eoi_broadcast_suppression_supported: bool,
}

impl LocalApicVersion {
    /// Decode an xAPIC Version register value without accessing hardware.
    pub(crate) const fn decode(raw: u32) -> Result<Self, ApicDiscoveryError> {
        if raw & !LOCAL_APIC_VERSION_ALLOWED_MASK != 0 {
            return Err(ApicDiscoveryError::ReservedLocalApicVersionBits);
        }

        let version = (raw & 0xff) as u8;
        if version < 0x10 || version > 0x15 {
            return Err(ApicDiscoveryError::UnsupportedLocalApicVersion);
        }

        Ok(Self {
            version,
            max_lvt_entry: ((raw >> 16) & 0x7f) as u8,
            eoi_broadcast_suppression_supported:
                (raw & LOCAL_APIC_EOI_BROADCAST_SUPPRESSION) != 0,
        })
    }

    pub(crate) const fn version(self) -> u8 {
        self.version
    }

    /// Highest zero-based LVT index; the number of entries is this value + 1.
    pub(crate) const fn max_lvt_entry(self) -> u8 {
        self.max_lvt_entry
    }

    pub(crate) const fn lvt_entry_count(self) -> u16 {
        self.max_lvt_entry as u16 + 1
    }

    pub(crate) const fn eoi_broadcast_suppression_supported(self) -> bool {
        self.eoi_broadcast_suppression_supported
    }
}

/// Decoded four-bit IOAPIC ID register field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IoApicId {
    id: u8,
    pch_scratchpad_flag: bool,
}

impl IoApicId {
    pub(crate) const fn decode(
        raw: u32,
        io_apic_version: u8,
    ) -> Result<Self, ApicDiscoveryError> {
        let allowed_mask = match io_apic_version {
            0x11 => IO_APIC_ID_82093AA_ALLOWED_MASK,
            0x20 => IO_APIC_ID_PCH_ALLOWED_MASK,
            _ => return Err(ApicDiscoveryError::UnsupportedIoApicVersion),
        };
        if raw & !allowed_mask != 0 {
            return Err(ApicDiscoveryError::ReservedIoApicIdBits);
        }
        Ok(Self {
            id: ((raw >> 24) & 0x0f) as u8,
            pch_scratchpad_flag:
                io_apic_version == 0x20 && (raw & IO_APIC_PCH_BIT_15) != 0,
        })
    }

    pub(crate) const fn id(self) -> u8 {
        self.id
    }

    /// Raw PCH-only Scratchpad bit 15; never written by the decoder.
    pub(crate) const fn pch_scratchpad_flag(self) -> bool {
        self.pch_scratchpad_flag
    }
}

/// Decoded IOAPIC Version register fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IoApicVersion {
    version: u8,
    max_redirection_entry: u8,
    pch_pin_assertion_register_flag: bool,
}

impl IoApicVersion {
    pub(crate) const fn decode(raw: u32) -> Result<Self, ApicDiscoveryError> {
        let version = (raw & 0xff) as u8;
        // The PCH implementation repurposes bit 15 as PRQ; it is reserved
        // on the older 82093AA implementation. All other version-specific
        // reserved bits must remain zero.
        let allowed_mask = match version {
            0x11 => IO_APIC_VERSION_82093AA_ALLOWED_MASK,
            0x20 => IO_APIC_VERSION_PCH_ALLOWED_MASK,
            _ => return Err(ApicDiscoveryError::UnsupportedIoApicVersion),
        };
        if raw & !allowed_mask != 0 {
            return Err(ApicDiscoveryError::ReservedIoApicVersionBits);
        }

        let max_redirection_entry = ((raw >> 16) & 0xff) as u8;
        if max_redirection_entry > MAX_SUPPORTED_IO_APIC_REDIRECTION_ENTRY
            || (version == 0x11 && max_redirection_entry != 23)
        {
            return Err(ApicDiscoveryError::UnsupportedMaximumRedirectionEntry);
        }

        Ok(Self {
            version,
            max_redirection_entry,
            pch_pin_assertion_register_flag:
                version == 0x20 && (raw & IO_APIC_PCH_BIT_15) != 0,
        })
    }

    pub(crate) const fn version(self) -> u8 {
        self.version
    }

    /// Highest zero-based inclusive redirection-table entry index.
    pub(crate) const fn max_redirection_entry(self) -> u8 {
        self.max_redirection_entry
    }

    pub(crate) const fn redirection_entry_count(self) -> u16 {
        self.max_redirection_entry as u16 + 1
    }

    /// Raw PCH-only PRQ flag; no policy is inferred from it in Gate A.1.
    pub(crate) const fn pch_pin_assertion_register_flag(self) -> bool {
        self.pch_pin_assertion_register_flag
    }
}

/// Pure snapshot of the two IOAPIC registers needed for identity and topology.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IoApicRegisterSnapshot {
    id: IoApicId,
    version: IoApicVersion,
}

impl IoApicRegisterSnapshot {
    pub(crate) const fn decode(
        id_raw: u32,
        version_raw: u32,
    ) -> Result<Self, ApicDiscoveryError> {
        let version = match IoApicVersion::decode(version_raw) {
            Ok(value) => value,
            Err(error) => return Err(error),
        };
        let id = match IoApicId::decode(id_raw, version.version()) {
            Ok(value) => value,
            Err(error) => return Err(error),
        };
        Ok(Self { id, version })
    }

    pub(crate) const fn id(self) -> u8 {
        self.id.id()
    }

    pub(crate) const fn version(self) -> IoApicVersion {
        self.version
    }

    pub(crate) const fn pch_scratchpad_flag(self) -> bool {
        self.id.pch_scratchpad_flag()
    }
}

/// One validated inclusive GSI interval, associated with its registry entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IoApicGsiRange {
    registry_index: u8,
    io_apic_id: u8,
    first: u32,
    last_inclusive: u32,
}

impl IoApicGsiRange {
    pub(crate) const fn registry_index(self) -> usize {
        self.registry_index as usize
    }

    pub(crate) const fn io_apic_id(self) -> u8 {
        self.io_apic_id
    }

    pub(crate) const fn first(self) -> u32 {
        self.first
    }

    pub(crate) const fn last_inclusive(self) -> u32 {
        self.last_inclusive
    }

    pub(crate) const fn contains(self, gsi: u32) -> bool {
        gsi >= self.first && gsi <= self.last_inclusive
    }

    const fn overlaps(self, other: Self) -> bool {
        self.first <= other.last_inclusive && other.first <= self.last_inclusive
    }
}

/// Fixed-capacity, allocation-free set of validated IOAPIC GSI intervals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IoApicGsiRangeSet {
    ranges: [Option<IoApicGsiRange>; MAX_IO_APICS],
    count: u8,
}

impl IoApicGsiRangeSet {
    pub(crate) const fn len(&self) -> usize {
        self.count as usize
    }

    pub(crate) fn get(&self, index: usize) -> Option<IoApicGsiRange> {
        if index < self.count as usize {
            self.ranges[index]
        } else {
            None
        }
    }
}

/// Build checked, non-overlapping inclusive GSI ranges in registry order.
///
/// `snapshots` must contain exactly one already-decoded ID/Version pair for
/// each registry entry, in the same order. Every decoded ID is reconciled with
/// its MADT-derived registry ID before its GSI range is accepted.
pub(crate) fn derive_io_apic_gsi_ranges(
    registry: &ApicResourceRegistry,
    snapshots: &[IoApicRegisterSnapshot],
) -> Result<IoApicGsiRangeSet, ApicDiscoveryError> {
    let count = registry.io_apic_count();
    if snapshots.len() != count {
        return Err(ApicDiscoveryError::IoApicCountMismatch);
    }

    let mut ranges: [Option<IoApicGsiRange>; MAX_IO_APICS] = [None; MAX_IO_APICS];
    for index in 0..count {
        let resource = registry
            .io_apic(index)
            .ok_or(ApicDiscoveryError::MissingIoApicResource)?;
        let snapshot = snapshots[index];
        if snapshot.id() != resource.id() {
            return Err(ApicDiscoveryError::IoApicIdMismatch);
        }

        let first = resource.gsi_base();
        let last_inclusive = first
            .checked_add(snapshot.version().max_redirection_entry() as u32)
            .ok_or(ApicDiscoveryError::GsiRangeOverflow)?;
        let candidate = IoApicGsiRange {
            registry_index: index as u8,
            io_apic_id: snapshot.id(),
            first,
            last_inclusive,
        };

        for previous in ranges[..index].iter().flatten() {
            if candidate.overlaps(*previous) {
                return Err(ApicDiscoveryError::OverlappingGsiRanges);
            }
        }
        ranges[index] = Some(candidate);
    }

    Ok(IoApicGsiRangeSet {
        ranges,
        count: count as u8,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApicDiscoveryError {
    ReservedLocalApicVersionBits,
    UnsupportedLocalApicVersion,
    ReservedIoApicIdBits,
    ReservedIoApicVersionBits,
    UnsupportedIoApicVersion,
    UnsupportedMaximumRedirectionEntry,
    IoApicCountMismatch,
    MissingIoApicResource,
    IoApicIdMismatch,
    GsiRangeOverflow,
    OverlappingGsiRanges,
}


mod contract;

/// Allocation-free pure decoder and GSI-topology regression contract.
#[inline(never)]
pub(crate) fn test_contract() -> bool {
    contract::test_contract()
}
