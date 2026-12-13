// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded, immutable parser for the ACPI Fixed ACPI Description Table.
//!
//! The parser captures firmware facts only. It never performs port I/O, MMIO,
//! SMI handoff, power management, or timer reads.

use super::sdt::{self, SdtError};
use super::{read_u32, set_checksum};

const FADT_MINIMUM_BYTES: usize = 116;
const FADT_X_PM_TIMER_END: usize = 220;
pub(super) const MAX_FADT_TABLE_BYTES: usize = 4096;
const FADT_FLAG_TMR_VAL_EXT: u32 = 1 << 8;
const FADT_FLAG_HW_REDUCED_ACPI: u32 = 1 << 20;

/// ACPI Generic Address Structure (GAS), retained as scalar fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenericAddressStructure {
    address_space_id: u8,
    bit_width: u8,
    bit_offset: u8,
    access_size: u8,
    address: u64,
}

impl GenericAddressStructure {
    pub const fn address_space_id(&self) -> u8 {
        self.address_space_id
    }

    pub const fn bit_width(&self) -> u8 {
        self.bit_width
    }

    pub const fn bit_offset(&self) -> u8 {
        self.bit_offset
    }

    pub const fn access_size(&self) -> u8 {
        self.access_size
    }

    pub const fn address(&self) -> u64 {
        self.address
    }

    /// Whether the GAS is representable by the current x86 PM-timer reader.
    /// This is metadata validation only; it does not authorize access.
    pub const fn is_usable_pm_timer(&self) -> bool {
        (self.address_space_id == 0 || self.address_space_id == 1)
            && self.bit_width == 32
            && self.bit_offset == 0
            && (self.access_size == 0 || self.access_size == 3)
            && self.address != 0
    }
}

/// ZyrOS-owned, pointer-free FADT fields needed by later hardware stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FadtSnapshot {
    physical_address: u64,
    revision: u8,
    length: u32,
    flags: u32,
    legacy_pm_timer_block: u32,
    legacy_pm_timer_length: u8,
    extended_pm_timer: Option<GenericAddressStructure>,
}

impl FadtSnapshot {
    pub const fn physical_address(&self) -> u64 {
        self.physical_address
    }

    pub const fn revision(&self) -> u8 {
        self.revision
    }

    pub const fn length(&self) -> u32 {
        self.length
    }

    pub const fn flags(&self) -> u32 {
        self.flags
    }

    pub const fn hardware_reduced_acpi(&self) -> bool {
        self.flags & FADT_FLAG_HW_REDUCED_ACPI != 0
    }

    pub const fn pm_timer_width_bits(&self) -> u8 {
        if self.flags & FADT_FLAG_TMR_VAL_EXT != 0 {
            32
        } else {
            24
        }
    }

    pub const fn legacy_pm_timer_block(&self) -> u32 {
        self.legacy_pm_timer_block
    }

    pub const fn legacy_pm_timer_length(&self) -> u8 {
        self.legacy_pm_timer_length
    }

    pub const fn extended_pm_timer(&self) -> Option<GenericAddressStructure> {
        self.extended_pm_timer
    }

    /// Return the preferred PM timer description without touching hardware.
    /// A usable extended GAS takes precedence over the legacy I/O port fields.
    pub const fn preferred_pm_timer(&self) -> Option<GenericAddressStructure> {
        if self.hardware_reduced_acpi() {
            return None;
        }
        if let Some(address) = self.extended_pm_timer {
            if address.is_usable_pm_timer() {
                return Some(address);
            }
        }
        if self.legacy_pm_timer_block != 0 && self.legacy_pm_timer_length == 4 {
            return Some(GenericAddressStructure {
                address_space_id: 1,
                bit_width: 32,
                bit_offset: 0,
                access_size: 3,
                address: self.legacy_pm_timer_block as u64,
            });
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadtError {
    InvalidSignature,
    InvalidLength,
    InvalidChecksum,
    MissingRequiredFields,
    InvalidLegacyPmTimer,
    PartialExtendedPmTimerField,
}

impl FadtError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidSignature => "FADT signature is invalid",
            Self::InvalidLength => "FADT length is invalid or exceeds the parser bound",
            Self::InvalidChecksum => "FADT checksum is invalid",
            Self::MissingRequiredFields => "FADT required fields are truncated",
            Self::InvalidLegacyPmTimer => "FADT legacy PM timer address/length pair is invalid",
            Self::PartialExtendedPmTimerField => "FADT extended PM timer GAS is truncated",
        }
    }
}

/// Parse a complete, checksummed FADT into an immutable snapshot.
pub(super) fn parse(bytes: &[u8], physical_address: u64) -> Result<FadtSnapshot, FadtError> {
    let header =
        sdt::validate_complete(bytes, b"FACP", MAX_FADT_TABLE_BYTES).map_err(
            |error| match error {
                SdtError::HeaderTooShort => FadtError::MissingRequiredFields,
                SdtError::InvalidLength => FadtError::InvalidLength,
                SdtError::InvalidSignature => FadtError::InvalidSignature,
                SdtError::InvalidChecksum => FadtError::InvalidChecksum,
            },
        )?;
    if bytes.len() < FADT_MINIMUM_BYTES {
        return Err(FadtError::MissingRequiredFields);
    }

    let flags = read_u32(bytes, 112).ok_or(FadtError::MissingRequiredFields)?;
    let hardware_reduced = flags & FADT_FLAG_HW_REDUCED_ACPI != 0;
    let legacy_pm_timer_block = read_u32(bytes, 76).ok_or(FadtError::MissingRequiredFields)?;
    let legacy_pm_timer_length = bytes[91];
    // Hardware-reduced ACPI explicitly makes the legacy and extended hardware
    // register fields irrelevant; preserve but do not validate/use them.
    if !hardware_reduced
        && ((legacy_pm_timer_block == 0 && legacy_pm_timer_length != 0)
            || (legacy_pm_timer_block != 0 && legacy_pm_timer_length != 4))
    {
        return Err(FadtError::InvalidLegacyPmTimer);
    }

    // ACPI appends fields to preserve compatibility. Reject a truncated GAS
    // rather than silently interpreting a partial address as a valid one.
    if !hardware_reduced && bytes.len() > 208 && bytes.len() < FADT_X_PM_TIMER_END {
        return Err(FadtError::PartialExtendedPmTimerField);
    }
    let extended_pm_timer = if !hardware_reduced && bytes.len() >= FADT_X_PM_TIMER_END {
        let gas = parse_gas(bytes, 208).ok_or(FadtError::PartialExtendedPmTimerField)?;
        if gas.address() != 0 {
            Some(gas)
        } else {
            None
        }
    } else {
        None
    };

    Ok(FadtSnapshot {
        physical_address,
        revision: header.revision(),
        length: header.length(),
        flags,
        legacy_pm_timer_block,
        legacy_pm_timer_length,
        extended_pm_timer,
    })
}

fn parse_gas(bytes: &[u8], offset: usize) -> Option<GenericAddressStructure> {
    let end = offset.checked_add(12)?;
    let gas = bytes.get(offset..end)?;
    Some(GenericAddressStructure {
        address_space_id: gas[0],
        bit_width: gas[1],
        bit_offset: gas[2],
        access_size: gas[3],
        address: u64::from_le_bytes([
            gas[4], gas[5], gas[6], gas[7], gas[8], gas[9], gas[10], gas[11],
        ]),
    })
}

/// Synthetic parser tests run in the QEMU boot contract suite.
pub(super) fn test_parser_contract() -> bool {
    let mut extended = [0u8; FADT_X_PM_TIMER_END];
    extended[..4].copy_from_slice(b"FACP");
    extended[4..8].copy_from_slice(&(FADT_X_PM_TIMER_END as u32).to_le_bytes());
    extended[8] = 6;
    extended[76..80].copy_from_slice(&0x408u32.to_le_bytes());
    extended[91] = 4;
    extended[112..116].copy_from_slice(&FADT_FLAG_TMR_VAL_EXT.to_le_bytes());
    extended[208..220].copy_from_slice(&[1, 32, 0, 3, 0x08, 0x04, 0, 0, 0, 0, 0, 0]);
    if !set_checksum(&mut extended, 9) {
        return false;
    }
    let parsed = match parse(&extended, 0x2000) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let preferred = match parsed.preferred_pm_timer() {
        Some(value) => value,
        None => return false,
    };
    if parsed.physical_address() != 0x2000
        || parsed.revision() != 6
        || parsed.pm_timer_width_bits() != 32
        || parsed.legacy_pm_timer_block() != 0x408
        || parsed.legacy_pm_timer_length() != 4
        || preferred.address_space_id() != 1
        || preferred.address() != 0x408
        || !preferred.is_usable_pm_timer()
    {
        return false;
    }

    let mut legacy = [0u8; FADT_MINIMUM_BYTES];
    legacy[..4].copy_from_slice(b"FACP");
    legacy[4..8].copy_from_slice(&(FADT_MINIMUM_BYTES as u32).to_le_bytes());
    legacy[8] = 3;
    legacy[76..80].copy_from_slice(&0x408u32.to_le_bytes());
    legacy[91] = 4;
    if !set_checksum(&mut legacy, 9) {
        return false;
    }
    let legacy_parsed = match parse(&legacy, 0x3000) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if legacy_parsed.pm_timer_width_bits() != 24
        || legacy_parsed
            .preferred_pm_timer()
            .map(|value| value.address())
            != Some(0x408)
    {
        return false;
    }

    let mut reduced = legacy;
    reduced[112..116].copy_from_slice(&FADT_FLAG_HW_REDUCED_ACPI.to_le_bytes());
    if !set_checksum(&mut reduced, 9) {
        return false;
    }
    if parse(&reduced, 0x3000)
        .ok()
        .and_then(|value| value.preferred_pm_timer())
        .is_some()
    {
        return false;
    }

    let mut bad_checksum = legacy;
    bad_checksum[9] ^= 1;
    if parse(&bad_checksum, 0x3000) != Err(FadtError::InvalidChecksum) {
        return false;
    }

    let mut partial_gas = [0u8; 214];
    partial_gas[..legacy.len()].copy_from_slice(&legacy);
    let partial_length = partial_gas.len() as u32;
    partial_gas[4..8].copy_from_slice(&partial_length.to_le_bytes());
    if !set_checksum(&mut partial_gas, 9) {
        return false;
    }
    if parse(&partial_gas, 0x3000) != Err(FadtError::PartialExtendedPmTimerField) {
        return false;
    }

    true
}
