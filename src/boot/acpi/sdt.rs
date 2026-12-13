// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared, allocation-free ACPI System Description Table validation.
//!
//! This module deliberately knows only the common 36-byte SDT header. Table-
//! specific layouts and policies belong to the MADT/FADT parsers.

use super::{checksum, read_u32};

pub(super) const SDT_HEADER_BYTES: usize = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SdtHeader {
    signature: [u8; 4],
    length: u32,
    revision: u8,
}

impl SdtHeader {
    pub(super) const fn signature(&self) -> [u8; 4] {
        self.signature
    }

    pub(super) const fn length(&self) -> u32 {
        self.length
    }

    pub(super) const fn revision(&self) -> u8 {
        self.revision
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SdtError {
    HeaderTooShort,
    InvalidLength,
    InvalidSignature,
    InvalidChecksum,
}

/// Parse the common header without assuming the complete table is addressable.
pub(super) fn parse_header(bytes: &[u8]) -> Result<SdtHeader, SdtError> {
    if bytes.len() < SDT_HEADER_BYTES {
        return Err(SdtError::HeaderTooShort);
    }

    let signature = [bytes[0], bytes[1], bytes[2], bytes[3]];
    let length = read_u32(bytes, 4).ok_or(SdtError::InvalidLength)?;
    if length < SDT_HEADER_BYTES as u32 {
        return Err(SdtError::InvalidLength);
    }

    Ok(SdtHeader {
        signature,
        length,
        revision: bytes[8],
    })
}

/// Validate a complete, bounded SDT with an expected signature and checksum.
pub(super) fn validate_complete(
    bytes: &[u8],
    expected_signature: &[u8; 4],
    maximum_length: usize,
) -> Result<SdtHeader, SdtError> {
    let header = parse_header(bytes)?;
    if &header.signature != expected_signature {
        return Err(SdtError::InvalidSignature);
    }

    let declared_length = usize::try_from(header.length).map_err(|_| SdtError::InvalidLength)?;
    if declared_length < SDT_HEADER_BYTES
        || declared_length > maximum_length
        || declared_length != bytes.len()
    {
        return Err(SdtError::InvalidLength);
    }
    if checksum(bytes) != 0 {
        return Err(SdtError::InvalidChecksum);
    }

    Ok(header)
}
