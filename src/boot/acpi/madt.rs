// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded, immutable parser for the x86-relevant ACPI MADT records.
//!
//! Unknown but well-formed records are skipped for forward compatibility.
//! No MMIO, APIC register access, allocation, or interrupt activation occurs
//! in this module.

use core::mem::MaybeUninit;

use super::sdt::{self, SdtError};
use super::{read_u16, read_u32, read_u64, set_checksum};

const MADT_FIXED_BYTES: usize = 44;
pub(super) const MAX_MADT_TABLE_BYTES: usize = 64 * 1024;
const MAX_MADT_ENTRIES: usize = 256;
const MAX_PROCESSORS: usize = 128;
const MAX_IO_APICS: usize = 8;
const MAX_INTERRUPT_OVERRIDES: usize = 32;
const MAX_NMI_SOURCES: usize = 16;
const MAX_LOCAL_APIC_NMIS: usize = 32;
const MAX_X2APIC_NMIS: usize = 32;
const PAGE_SIZE: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ProcessorApicKind {
    LocalApic = 0,
    X2Apic = 1,
}

/// Immutable processor identity and enablement facts captured from MADT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApicProcessor {
    uid: u32,
    apic_id: u32,
    flags: u32,
    kind: ProcessorApicKind,
}

impl ApicProcessor {
    const EMPTY: Self = Self {
        uid: 0,
        apic_id: 0,
        flags: 0,
        kind: ProcessorApicKind::LocalApic,
    };

    pub const fn uid(&self) -> u32 {
        self.uid
    }

    pub const fn apic_id(&self) -> u32 {
        self.apic_id
    }

    pub const fn flags(&self) -> u32 {
        self.flags
    }

    pub const fn kind(&self) -> ProcessorApicKind {
        self.kind
    }

    pub const fn is_enabled(&self) -> bool {
        self.flags & 1 != 0
    }

    pub const fn is_online_capable(&self) -> bool {
        self.flags & 2 != 0
    }
}

/// Discovered I/O APIC identity and its first Global System Interrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoApicDescriptor {
    address: u32,
    gsi_base: u32,
    id: u8,
}

impl IoApicDescriptor {
    const EMPTY: Self = Self {
        address: 0,
        gsi_base: 0,
        id: 0,
    };

    pub const fn address(&self) -> u32 {
        self.address
    }

    pub const fn gsi_base(&self) -> u32 {
        self.gsi_base
    }

    pub const fn id(&self) -> u8 {
        self.id
    }
}

/// ACPI interrupt-source override (ISA bus routing metadata).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterruptSourceOverride {
    bus: u8,
    source: u8,
    flags: u16,
    gsi: u32,
}

impl InterruptSourceOverride {
    const EMPTY: Self = Self {
        bus: 0,
        source: 0,
        flags: 0,
        gsi: 0,
    };

    pub const fn bus(&self) -> u8 {
        self.bus
    }

    pub const fn source(&self) -> u8 {
        self.source
    }

    pub const fn flags(&self) -> u16 {
        self.flags
    }

    pub const fn gsi(&self) -> u32 {
        self.gsi
    }
}

/// NMI source routed to a Global System Interrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NmiSource {
    flags: u16,
    gsi: u32,
}

impl NmiSource {
    const EMPTY: Self = Self { flags: 0, gsi: 0 };

    pub const fn flags(&self) -> u16 {
        self.flags
    }

    pub const fn gsi(&self) -> u32 {
        self.gsi
    }
}

/// Local APIC NMI input configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalApicNmi {
    processor_uid: u8,
    lint: u8,
    flags: u16,
}

impl LocalApicNmi {
    const EMPTY: Self = Self {
        processor_uid: 0,
        lint: 0,
        flags: 0,
    };

    pub const fn processor_uid(&self) -> u8 {
        self.processor_uid
    }

    pub const fn lint(&self) -> u8 {
        self.lint
    }

    pub const fn flags(&self) -> u16 {
        self.flags
    }
}

/// Local x2APIC NMI input configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X2ApicNmi {
    flags: u16,
    lint: u8,
    processor_uid: u32,
}

impl X2ApicNmi {
    const EMPTY: Self = Self {
        flags: 0,
        lint: 0,
        processor_uid: 0,
    };

    pub const fn flags(&self) -> u16 {
        self.flags
    }

    pub const fn lint(&self) -> u8 {
        self.lint
    }

    pub const fn processor_uid(&self) -> u32 {
        self.processor_uid
    }
}

/// ZyrOS-owned, pointer-free MADT summary with fixed upper bounds.
#[derive(Debug, PartialEq, Eq)]
pub struct MadtSnapshot {
    physical_address: u64,
    revision: u8,
    length: u32,
    local_apic_address: u64,
    flags: u32,
    processors: [ApicProcessor; MAX_PROCESSORS],
    processor_count: u16,
    io_apics: [IoApicDescriptor; MAX_IO_APICS],
    io_apic_count: u8,
    overrides: [InterruptSourceOverride; MAX_INTERRUPT_OVERRIDES],
    override_count: u8,
    nmi_sources: [NmiSource; MAX_NMI_SOURCES],
    nmi_source_count: u8,
    local_apic_nmis: [LocalApicNmi; MAX_LOCAL_APIC_NMIS],
    local_apic_nmi_count: u8,
    x2apic_nmis: [X2ApicNmi; MAX_X2APIC_NMIS],
    x2apic_nmi_count: u8,
    unknown_entry_count: u16,
}

impl MadtSnapshot {
    pub const fn physical_address(&self) -> u64 {
        self.physical_address
    }

    pub const fn revision(&self) -> u8 {
        self.revision
    }

    pub const fn length(&self) -> u32 {
        self.length
    }

    pub const fn local_apic_address(&self) -> u64 {
        self.local_apic_address
    }

    pub const fn flags(&self) -> u32 {
        self.flags
    }

    pub const fn pcat_compatible(&self) -> bool {
        self.flags & 1 != 0
    }

    pub fn processors(&self) -> &[ApicProcessor] {
        &self.processors[..self.processor_count as usize]
    }

    pub fn io_apics(&self) -> &[IoApicDescriptor] {
        &self.io_apics[..self.io_apic_count as usize]
    }

    pub fn interrupt_source_overrides(&self) -> &[InterruptSourceOverride] {
        &self.overrides[..self.override_count as usize]
    }

    pub fn nmi_sources(&self) -> &[NmiSource] {
        &self.nmi_sources[..self.nmi_source_count as usize]
    }

    pub fn local_apic_nmis(&self) -> &[LocalApicNmi] {
        &self.local_apic_nmis[..self.local_apic_nmi_count as usize]
    }

    pub fn x2apic_nmis(&self) -> &[X2ApicNmi] {
        &self.x2apic_nmis[..self.x2apic_nmi_count as usize]
    }

    pub const fn unknown_entry_count(&self) -> u16 {
        self.unknown_entry_count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MadtError {
    InvalidSignature,
    InvalidLength,
    InvalidChecksum,
    MissingFixedFields,
    TooManyEntries,
    MalformedEntry,
    InvalidReservedField,
    InvalidInterruptFlags,
    InvalidIoApicAddress,
    InvalidLocalApicAddress,
    DuplicateLocalApicAddressOverride,
    DuplicateProcessor,
    DuplicateIoApic,
    DuplicateInterruptOverride,
    TooManyProcessors,
    TooManyIoApics,
    TooManyInterruptOverrides,
    TooManyNmiSources,
    TooManyLocalApicNmis,
    TooManyX2ApicNmis,
}

impl MadtError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidSignature => "MADT signature is invalid",
            Self::InvalidLength => "MADT length is invalid or exceeds the parser bound",
            Self::InvalidChecksum => "MADT checksum is invalid",
            Self::MissingFixedFields => "MADT fixed fields are truncated",
            Self::TooManyEntries => "MADT exceeds the bounded entry-count limit",
            Self::MalformedEntry => "MADT contains a malformed or truncated entry",
            Self::InvalidReservedField => "MADT reserved field is nonzero",
            Self::InvalidInterruptFlags => "MADT interrupt polarity or trigger flags are reserved",
            Self::InvalidIoApicAddress => "MADT I/O APIC address is invalid or unaligned",
            Self::InvalidLocalApicAddress => "MADT local APIC address override is invalid",
            Self::DuplicateLocalApicAddressOverride => {
                "MADT contains duplicate local APIC address overrides"
            }
            Self::DuplicateProcessor => "MADT contains duplicate processor identity records",
            Self::DuplicateIoApic => "MADT contains duplicate I/O APIC identity or GSI base",
            Self::DuplicateInterruptOverride => {
                "MADT contains duplicate interrupt-source overrides"
            }
            Self::TooManyProcessors => "MADT processor records exceed snapshot capacity",
            Self::TooManyIoApics => "MADT I/O APIC records exceed snapshot capacity",
            Self::TooManyInterruptOverrides => "MADT interrupt overrides exceed snapshot capacity",
            Self::TooManyNmiSources => "MADT NMI sources exceed snapshot capacity",
            Self::TooManyLocalApicNmis => "MADT local APIC NMI records exceed snapshot capacity",
            Self::TooManyX2ApicNmis => "MADT x2APIC NMI records exceed snapshot capacity",
        }
    }
}

/// Parse a complete, checksummed MADT into a bounded immutable snapshot.
pub(super) fn parse_into(
    bytes: &[u8],
    physical_address: u64,
    output: &mut MaybeUninit<MadtSnapshot>,
) -> Result<(), MadtError> {
    let header =
        sdt::validate_complete(bytes, b"APIC", MAX_MADT_TABLE_BYTES).map_err(
            |error| match error {
                SdtError::HeaderTooShort => MadtError::MissingFixedFields,
                SdtError::InvalidLength => MadtError::InvalidLength,
                SdtError::InvalidSignature => MadtError::InvalidSignature,
                SdtError::InvalidChecksum => MadtError::InvalidChecksum,
            },
        )?;
    if bytes.len() < MADT_FIXED_BYTES {
        return Err(MadtError::MissingFixedFields);
    }

    let base_address = read_u32(bytes, 36).ok_or(MadtError::MissingFixedFields)? as u64;
    let flags = read_u32(bytes, 40).ok_or(MadtError::MissingFixedFields)?;
    let snapshot = output.write(MadtSnapshot {
        physical_address,
        revision: header.revision(),
        length: header.length(),
        local_apic_address: base_address,
        flags,
        processors: [ApicProcessor::EMPTY; MAX_PROCESSORS],
        processor_count: 0,
        io_apics: [IoApicDescriptor::EMPTY; MAX_IO_APICS],
        io_apic_count: 0,
        overrides: [InterruptSourceOverride::EMPTY; MAX_INTERRUPT_OVERRIDES],
        override_count: 0,
        nmi_sources: [NmiSource::EMPTY; MAX_NMI_SOURCES],
        nmi_source_count: 0,
        local_apic_nmis: [LocalApicNmi::EMPTY; MAX_LOCAL_APIC_NMIS],
        local_apic_nmi_count: 0,
        x2apic_nmis: [X2ApicNmi::EMPTY; MAX_X2APIC_NMIS],
        x2apic_nmi_count: 0,
        unknown_entry_count: 0,
    });

    let mut offset = MADT_FIXED_BYTES;
    let mut entry_count = 0usize;
    let mut local_apic_override_seen = false;
    while offset < bytes.len() {
        entry_count = entry_count
            .checked_add(1)
            .ok_or(MadtError::TooManyEntries)?;
        if entry_count > MAX_MADT_ENTRIES {
            return Err(MadtError::TooManyEntries);
        }
        let header_end = offset.checked_add(2).ok_or(MadtError::MalformedEntry)?;
        let entry_header = bytes
            .get(offset..header_end)
            .ok_or(MadtError::MalformedEntry)?;
        let entry_type = entry_header[0];
        let entry_length = entry_header[1] as usize;
        if entry_length < 2 {
            return Err(MadtError::MalformedEntry);
        }
        let end = offset
            .checked_add(entry_length)
            .ok_or(MadtError::MalformedEntry)?;
        let entry = bytes.get(offset..end).ok_or(MadtError::MalformedEntry)?;

        match entry_type {
            0 => {
                require_entry_length(entry, 8)?;
                let uid = entry[2] as u32;
                let apic_id = entry[3] as u32;
                let flags = read_u32(entry, 4).ok_or(MadtError::MalformedEntry)?;
                push_processor(
                    &mut *snapshot,
                    ApicProcessor {
                        uid,
                        apic_id,
                        flags,
                        kind: ProcessorApicKind::LocalApic,
                    },
                )?;
            }
            1 => {
                require_entry_length(entry, 12)?;
                if entry[3] != 0 {
                    return Err(MadtError::InvalidReservedField);
                }
                let address = read_u32(entry, 4).ok_or(MadtError::MalformedEntry)?;
                let gsi_base = read_u32(entry, 8).ok_or(MadtError::MalformedEntry)?;
                if address == 0 || !(address as u64).is_multiple_of(PAGE_SIZE) {
                    return Err(MadtError::InvalidIoApicAddress);
                }
                if snapshot
                    .io_apics()
                    .iter()
                    .any(|item| item.id == entry[2] || item.gsi_base == gsi_base)
                {
                    return Err(MadtError::DuplicateIoApic);
                }
                let slot = snapshot
                    .io_apics
                    .get_mut(snapshot.io_apic_count as usize)
                    .ok_or(MadtError::TooManyIoApics)?;
                *slot = IoApicDescriptor {
                    address,
                    gsi_base,
                    id: entry[2],
                };
                snapshot.io_apic_count += 1;
            }
            2 => {
                require_entry_length(entry, 10)?;
                let flags = read_u16(entry, 8).ok_or(MadtError::MalformedEntry)?;
                validate_interrupt_flags(flags)?;
                if snapshot
                    .overrides
                    .iter()
                    .take(snapshot.override_count as usize)
                    .any(|item| item.bus == entry[2] && item.source == entry[3])
                {
                    return Err(MadtError::DuplicateInterruptOverride);
                }
                let slot = snapshot
                    .overrides
                    .get_mut(snapshot.override_count as usize)
                    .ok_or(MadtError::TooManyInterruptOverrides)?;
                *slot = InterruptSourceOverride {
                    bus: entry[2],
                    source: entry[3],
                    flags,
                    gsi: read_u32(entry, 4).ok_or(MadtError::MalformedEntry)?,
                };
                snapshot.override_count += 1;
            }
            3 => {
                require_entry_length(entry, 8)?;
                let flags = read_u16(entry, 2).ok_or(MadtError::MalformedEntry)?;
                validate_interrupt_flags(flags)?;
                let slot = snapshot
                    .nmi_sources
                    .get_mut(snapshot.nmi_source_count as usize)
                    .ok_or(MadtError::TooManyNmiSources)?;
                *slot = NmiSource {
                    flags,
                    gsi: read_u32(entry, 4).ok_or(MadtError::MalformedEntry)?,
                };
                snapshot.nmi_source_count += 1;
            }
            4 => {
                require_entry_length(entry, 6)?;
                let flags = read_u16(entry, 3).ok_or(MadtError::MalformedEntry)?;
                validate_interrupt_flags(flags)?;
                if entry[5] > 1 {
                    return Err(MadtError::MalformedEntry);
                }
                let slot = snapshot
                    .local_apic_nmis
                    .get_mut(snapshot.local_apic_nmi_count as usize)
                    .ok_or(MadtError::TooManyLocalApicNmis)?;
                *slot = LocalApicNmi {
                    processor_uid: entry[2],
                    lint: entry[5],
                    flags,
                };
                snapshot.local_apic_nmi_count += 1;
            }
            5 => {
                require_entry_length(entry, 12)?;
                if read_u16(entry, 2) != Some(0) {
                    return Err(MadtError::InvalidReservedField);
                }
                if local_apic_override_seen {
                    return Err(MadtError::DuplicateLocalApicAddressOverride);
                }
                let address = read_u64(entry, 4).ok_or(MadtError::MalformedEntry)?;
                if address == 0 || address % PAGE_SIZE != 0 {
                    return Err(MadtError::InvalidLocalApicAddress);
                }
                snapshot.local_apic_address = address;
                local_apic_override_seen = true;
            }
            9 => {
                require_entry_length(entry, 16)?;
                if read_u16(entry, 2) != Some(0) {
                    return Err(MadtError::InvalidReservedField);
                }
                push_processor(
                    &mut *snapshot,
                    ApicProcessor {
                        uid: read_u32(entry, 12).ok_or(MadtError::MalformedEntry)?,
                        apic_id: read_u32(entry, 4).ok_or(MadtError::MalformedEntry)?,
                        flags: read_u32(entry, 8).ok_or(MadtError::MalformedEntry)?,
                        kind: ProcessorApicKind::X2Apic,
                    },
                )?;
            }
            10 => {
                require_entry_length(entry, 12)?;
                let flags = read_u16(entry, 2).ok_or(MadtError::MalformedEntry)?;
                validate_interrupt_flags(flags)?;
                if entry[8] > 1 || entry[9..12].iter().any(|value| *value != 0) {
                    return Err(MadtError::InvalidReservedField);
                }
                let slot = snapshot
                    .x2apic_nmis
                    .get_mut(snapshot.x2apic_nmi_count as usize)
                    .ok_or(MadtError::TooManyX2ApicNmis)?;
                *slot = X2ApicNmi {
                    flags,
                    lint: entry[8],
                    processor_uid: read_u32(entry, 4).ok_or(MadtError::MalformedEntry)?,
                };
                snapshot.x2apic_nmi_count += 1;
            }
            _ => {
                snapshot.unknown_entry_count = snapshot
                    .unknown_entry_count
                    .checked_add(1)
                    .ok_or(MadtError::TooManyEntries)?;
            }
        }

        offset = end;
    }

    Ok(())
}

fn require_entry_length(entry: &[u8], expected: usize) -> Result<(), MadtError> {
    if entry.len() == expected {
        Ok(())
    } else {
        Err(MadtError::MalformedEntry)
    }
}

fn validate_interrupt_flags(flags: u16) -> Result<(), MadtError> {
    // Bits 0-1 encode polarity and bits 2-3 encode trigger mode. Value 2 is
    // reserved in each field; bits 4-15 are reserved by the ACPI MADT format.
    let polarity = flags & 0b11;
    let trigger = (flags >> 2) & 0b11;
    if flags & !0x000f != 0 || polarity == 2 || trigger == 2 {
        return Err(MadtError::InvalidInterruptFlags);
    }
    Ok(())
}

fn push_processor(snapshot: &mut MadtSnapshot, processor: ApicProcessor) -> Result<(), MadtError> {
    if snapshot.processors().iter().any(|item| {
        item.kind == processor.kind
            && (item.uid == processor.uid || item.apic_id == processor.apic_id)
    }) {
        return Err(MadtError::DuplicateProcessor);
    }
    let slot = snapshot
        .processors
        .get_mut(snapshot.processor_count as usize)
        .ok_or(MadtError::TooManyProcessors)?;
    *slot = processor;
    snapshot.processor_count += 1;
    Ok(())
}

/// Synthetic malformed/valid table tests run in the QEMU boot contract suite.
pub(super) fn test_parser_contract() -> bool {
    let mut bytes = [0u8; 136];
    bytes[..4].copy_from_slice(b"APIC");
    let initial_length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&initial_length.to_le_bytes());
    bytes[8] = 6;
    bytes[36..40].copy_from_slice(&0xfee0_0000u32.to_le_bytes());
    bytes[40..44].copy_from_slice(&1u32.to_le_bytes());

    let mut offset = MADT_FIXED_BYTES;
    // Processor Local APIC.
    bytes[offset..offset + 8].copy_from_slice(&[0, 8, 0, 2, 1, 0, 0, 0]);
    offset += 8;
    // I/O APIC.
    bytes[offset..offset + 12].copy_from_slice(&[1, 12, 0, 0, 0x00, 0x00, 0xc0, 0xfe, 0, 0, 0, 0]);
    offset += 12;
    // Interrupt Source Override: active-low, level-triggered.
    bytes[offset..offset + 10].copy_from_slice(&[2, 10, 0, 0, 2, 0, 0, 0, 0x0f, 0]);
    offset += 10;
    // NMI source.
    bytes[offset..offset + 8].copy_from_slice(&[3, 8, 0, 0, 9, 0, 0, 0]);
    offset += 8;
    // Local APIC NMI.
    bytes[offset..offset + 6].copy_from_slice(&[4, 6, 0xff, 0, 0, 1]);
    offset += 6;
    // Local APIC address override.
    bytes[offset..offset + 12].copy_from_slice(&[5, 12, 0, 0, 0x00, 0x10, 0xe0, 0xfe, 0, 0, 0, 0]);
    offset += 12;
    // Processor Local x2APIC.
    bytes[offset..offset + 16]
        .copy_from_slice(&[9, 16, 0, 0, 0x00, 0x01, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0]);
    offset += 16;
    // Local x2APIC NMI.
    bytes[offset..offset + 12].copy_from_slice(&[10, 12, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
    offset += 12;
    // Unknown but well-formed entry is skipped.
    bytes[offset..offset + 2].copy_from_slice(&[0x7f, 2]);
    offset += 2;
    bytes[4..8].copy_from_slice(&(offset as u32).to_le_bytes());
    if !set_checksum(&mut bytes[..offset], 9) {
        return false;
    }

    let mut parsed_storage = MaybeUninit::uninit();
    if parse_into(&bytes[..offset], 0x1000, &mut parsed_storage).is_err() {
        return false;
    }
    // SAFETY: parse_into returned success and initialized the complete snapshot.
    let parsed = unsafe { parsed_storage.assume_init_ref() };
    if parsed.physical_address() != 0x1000
        || parsed.revision() != 6
        || parsed.local_apic_address() != 0xfee0_1000
        || !parsed.pcat_compatible()
        || parsed.processors().len() != 2
        || parsed.io_apics().len() != 1
        || parsed.interrupt_source_overrides().len() != 1
        || parsed.nmi_sources().len() != 1
        || parsed.local_apic_nmis().len() != 1
        || parsed.x2apic_nmis().len() != 1
        || parsed.unknown_entry_count() != 1
    {
        return false;
    }

    let mut bad_checksum = bytes;
    bad_checksum[9] ^= 1;
    let mut error_storage = MaybeUninit::uninit();
    if parse_into(&bad_checksum[..offset], 0x1000, &mut error_storage)
        != Err(MadtError::InvalidChecksum)
    {
        return false;
    }

    let mut bad_entry = bytes;
    bad_entry[MADT_FIXED_BYTES + 1] = 1;
    if !set_checksum(&mut bad_entry[..offset], 9) {
        return false;
    }
    if parse_into(&bad_entry[..offset], 0x1000, &mut error_storage)
        != Err(MadtError::MalformedEntry)
    {
        return false;
    }

    let mut bad_flags = bytes;
    // The override flags field starts after the processor and I/O APIC records.
    bad_flags[MADT_FIXED_BYTES + 8 + 12 + 8] = 0x02;
    bad_flags[MADT_FIXED_BYTES + 8 + 12 + 9] = 0;
    if !set_checksum(&mut bad_flags[..offset], 9) {
        return false;
    }
    if parse_into(&bad_flags[..offset], 0x1000, &mut error_storage)
        != Err(MadtError::InvalidInterruptFlags)
    {
        return false;
    }

    let mut too_many_processors = [0u8; MADT_FIXED_BYTES + (MAX_PROCESSORS + 1) * 8];
    too_many_processors[..4].copy_from_slice(b"APIC");
    let too_many_length = too_many_processors.len() as u32;
    too_many_processors[4..8].copy_from_slice(&too_many_length.to_le_bytes());
    too_many_processors[36..40].copy_from_slice(&0xfee0_0000u32.to_le_bytes());
    for index in 0..(MAX_PROCESSORS + 1) {
        let entry_offset = MADT_FIXED_BYTES + index * 8;
        too_many_processors[entry_offset..entry_offset + 8].copy_from_slice(&[
            0,
            8,
            index as u8,
            index as u8,
            1,
            0,
            0,
            0,
        ]);
    }
    if !set_checksum(&mut too_many_processors, 9) {
        return false;
    }
    if parse_into(&too_many_processors, 0x1000, &mut error_storage)
        != Err(MadtError::TooManyProcessors)
    {
        return false;
    }

    true
}
