// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only ACPI RSDP discovery at the Limine handoff boundary.
//!
//! This first B2.0A step validates and snapshots the RSDP plus its selected
//! root-table address. It does not parse XSDT/RSDT entries, MADT/FADT tables,
//! map MMIO, enable APIC, or enable interrupts. All firmware pointers are
//! reduced to scalar values before the Limine response pointer is cleared.

use core::slice;

use crate::memory::{MemoryRegionKind, MemoryRegionSource};

use super::limine::LimineRsdp;

const RSDP_SIGNATURE: &[u8; 8] = b"RSD PTR ";
const RSDP_V1_BYTES: usize = 20;
const RSDP_V2_MIN_BYTES: usize = 36;
const MAX_RSDP_BYTES: usize = 4096;
const ACPI_SDT_HEADER_BYTES: u64 = 36;
const RSDP_ALIGNMENT: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpiRootKind {
    Rsdt,
    Xsdt,
}

impl AcpiRootKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rsdt => "RSDT",
            Self::Xsdt => "XSDT",
        }
    }

}

/// ZyrOS-owned, pointer-free RSDP summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcpiRsdpSnapshot {
    physical_address: u64,
    revision: u8,
    length: u32,
    rsdt_address: u32,
    root_kind: AcpiRootKind,
    root_physical_address: u64,
}

impl AcpiRsdpSnapshot {
    pub const fn physical_address(self) -> u64 {
        self.physical_address
    }

    pub const fn revision(self) -> u8 {
        self.revision
    }

    pub const fn length(self) -> u32 {
        self.length
    }

    pub const fn rsdt_address(self) -> u32 {
        self.rsdt_address
    }

    pub const fn root_kind(self) -> AcpiRootKind {
        self.root_kind
    }

    pub const fn root_physical_address(self) -> u64 {
        self.root_physical_address
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpiError {
    MissingResponse,
    InvalidLimineResponse,
    UnsupportedBaseRevision,
    AddressOverflow,
    RsdpAddressOutsideHhdm,
    MisalignedRsdpAddress,
    RsdpOutsideAcpiMemory,
    InvalidRsdpSignature,
    InvalidRsdpChecksum,
    InvalidRsdpLength,
    InvalidExtendedRsdpChecksum,
    MissingRootTable,
    RootTableHeaderOutsideAcpiMemory,
}

impl AcpiError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingResponse => "Limine did not provide an ACPI RSDP response",
            Self::InvalidLimineResponse => "Limine RSDP response failed validation",
            Self::UnsupportedBaseRevision => {
                "ACPI RSDP snapshot requires Limine base revision 4 or newer"
            }
            Self::AddressOverflow => "ACPI RSDP address or range overflows",
            Self::RsdpAddressOutsideHhdm => "Limine RSDP address is not inside the HHDM",
            Self::MisalignedRsdpAddress => "ACPI RSDP address is not 16-byte aligned",
            Self::RsdpOutsideAcpiMemory => {
                "ACPI RSDP bytes are not covered by an ACPI-mapped memory region"
            }
            Self::InvalidRsdpSignature => "ACPI RSDP signature is invalid",
            Self::InvalidRsdpChecksum => "ACPI RSDP v1 checksum is invalid",
            Self::InvalidRsdpLength => "ACPI RSDP extended length is invalid",
            Self::InvalidExtendedRsdpChecksum => "ACPI RSDP extended checksum is invalid",
            Self::MissingRootTable => "ACPI RSDP does not identify an RSDT or XSDT",
            Self::RootTableHeaderOutsideAcpiMemory => {
                "ACPI root-table header is outside ACPI-mapped memory"
            }
        }
    }
}

/// Availability of the read-only ACPI RSDP snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpiDiscovery {
    Available(AcpiRsdpSnapshot),
    Unavailable(AcpiError),
}

impl AcpiDiscovery {
    pub const fn snapshot(self) -> Option<AcpiRsdpSnapshot> {
        match self {
            Self::Available(snapshot) => Some(snapshot),
            Self::Unavailable(_) => None,
        }
    }

    pub const fn error(self) -> Option<AcpiError> {
        match self {
            Self::Available(_) => None,
            Self::Unavailable(error) => Some(error),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ParsedRsdp {
    revision: u8,
    length: u32,
    rsdt_address: u32,
    xsdt_address: u64,
}

impl ParsedRsdp {
    fn root(self) -> Result<(AcpiRootKind, u64), AcpiError> {
        if self.revision >= 2 && self.xsdt_address != 0 {
            return Ok((AcpiRootKind::Xsdt, self.xsdt_address));
        }
        if self.rsdt_address != 0 {
            return Ok((AcpiRootKind::Rsdt, self.rsdt_address as u64));
        }
        Err(AcpiError::MissingRootTable)
    }
}

/// Capture and validate the RSDP while Limine's response and ACPI mappings
/// are still available. The returned value contains no firmware pointer.
///
/// # Safety
/// The caller must have completed a valid Limine handoff with base revision
/// 4 or newer. Limine guarantees that ACPI table memory is mapped in the HHDM
/// for these base revisions. The memory-map source must be the validated,
/// stable Limine memory-map adapter, and the RSDP response pointer must remain
/// readable until this function returns.
pub(crate) unsafe fn capture_from_limine<S: MemoryRegionSource + ?Sized>(
    base_revision: u64,
    hhdm_offset: u64,
    memory_map: &S,
) -> AcpiDiscovery {
    if base_revision < 4 {
        return AcpiDiscovery::Unavailable(AcpiError::UnsupportedBaseRevision);
    }

    let rsdp = match unsafe { LimineRsdp::from_handoff() } {
        Ok(Some(value)) => value,
        Ok(None) => return AcpiDiscovery::Unavailable(AcpiError::MissingResponse),
        Err(_) => return AcpiDiscovery::Unavailable(AcpiError::InvalidLimineResponse),
    };

    match unsafe { capture_rsdp(rsdp.virtual_address(), hhdm_offset, memory_map) } {
        Ok(snapshot) => AcpiDiscovery::Available(snapshot),
        Err(error) => AcpiDiscovery::Unavailable(error),
    }
}

unsafe fn capture_rsdp<S: MemoryRegionSource + ?Sized>(
    rsdp_virtual_address: u64,
    hhdm_offset: u64,
    memory_map: &S,
) -> Result<AcpiRsdpSnapshot, AcpiError> {
    let physical_address = rsdp_virtual_address
        .checked_sub(hhdm_offset)
        .ok_or(AcpiError::RsdpAddressOutsideHhdm)?;

    if rsdp_virtual_address % RSDP_ALIGNMENT != 0 {
        return Err(AcpiError::MisalignedRsdpAddress);
    }
    if usize::try_from(rsdp_virtual_address).is_err()
        || rsdp_virtual_address
            .checked_add(RSDP_V1_BYTES as u64)
            .is_none()
    {
        return Err(AcpiError::AddressOverflow);
    }
    if !acpi_region_contains(memory_map, physical_address, RSDP_V1_BYTES as u64) {
        return Err(AcpiError::RsdpOutsideAcpiMemory);
    }

    // SAFETY: Limine base revision 4+ maps ACPI table regions in the HHDM.
    // The physical range was checked against the validated ACPI memory map.
    let v1_bytes =
        unsafe { slice::from_raw_parts(rsdp_virtual_address as *const u8, RSDP_V1_BYTES) };
    let parsed = if v1_bytes[15] >= 2 {
        if rsdp_virtual_address
            .checked_add(RSDP_V2_MIN_BYTES as u64)
            .is_none()
        {
            return Err(AcpiError::AddressOverflow);
        }
        if !acpi_region_contains(memory_map, physical_address, RSDP_V2_MIN_BYTES as u64) {
            return Err(AcpiError::RsdpOutsideAcpiMemory);
        }
        // SAFETY: the complete v2 minimum range was verified above.
        let v2_prefix =
            unsafe { slice::from_raw_parts(rsdp_virtual_address as *const u8, RSDP_V2_MIN_BYTES) };
        let length = read_u32(v2_prefix, 20).ok_or(AcpiError::InvalidRsdpLength)?;
        if length < RSDP_V2_MIN_BYTES as u32
            || length as usize > MAX_RSDP_BYTES
            || rsdp_virtual_address.checked_add(length as u64).is_none()
            || !acpi_region_contains(memory_map, physical_address, length as u64)
        {
            return Err(AcpiError::InvalidRsdpLength);
        }
        // SAFETY: the entire declared RSDP range is inside an ACPI-mapped
        // memory region and is mapped by the Limine HHDM.
        let full =
            unsafe { slice::from_raw_parts(rsdp_virtual_address as *const u8, length as usize) };
        parse_rsdp_bytes(full)?
    } else {
        parse_rsdp_bytes(v1_bytes)?
    };

    let (root_kind, root_physical_address) = parsed.root()?;

    // ACPI supplies SDT locations as physical byte addresses and does not
    // define a natural-alignment requirement for the table header itself.
    // Firmware may therefore place a root table at an unaligned address.
    // Keep this boundary byte-oriented: validate the complete header range
    // against ACPI-mapped memory, and require future parsers to use bounded
    // byte reads rather than aligned references to packed firmware data.
    if !acpi_region_contains(memory_map, root_physical_address, ACPI_SDT_HEADER_BYTES) {
        return Err(AcpiError::RootTableHeaderOutsideAcpiMemory);
    }

    Ok(AcpiRsdpSnapshot {
        physical_address,
        revision: parsed.revision,
        length: parsed.length,
        rsdt_address: parsed.rsdt_address,
        root_kind,
        root_physical_address,
    })
}

fn parse_rsdp_bytes(bytes: &[u8]) -> Result<ParsedRsdp, AcpiError> {
    if bytes.len() < RSDP_V1_BYTES {
        return Err(AcpiError::InvalidRsdpLength);
    }
    if &bytes[..8] != RSDP_SIGNATURE {
        return Err(AcpiError::InvalidRsdpSignature);
    }
    if checksum(&bytes[..RSDP_V1_BYTES]) != 0 {
        return Err(AcpiError::InvalidRsdpChecksum);
    }

    let revision = bytes[15];
    let rsdt_address = read_u32(bytes, 16).ok_or(AcpiError::InvalidRsdpLength)?;
    if revision < 2 {
        if rsdt_address == 0 {
            return Err(AcpiError::MissingRootTable);
        }
        return Ok(ParsedRsdp {
            revision,
            length: RSDP_V1_BYTES as u32,
            rsdt_address,
            xsdt_address: 0,
        });
    }

    if bytes.len() < RSDP_V2_MIN_BYTES {
        return Err(AcpiError::InvalidRsdpLength);
    }
    let length = read_u32(bytes, 20).ok_or(AcpiError::InvalidRsdpLength)?;
    if length < RSDP_V2_MIN_BYTES as u32
        || length as usize > MAX_RSDP_BYTES
        || bytes.len() < length as usize
    {
        return Err(AcpiError::InvalidRsdpLength);
    }
    if checksum(&bytes[..length as usize]) != 0 {
        return Err(AcpiError::InvalidExtendedRsdpChecksum);
    }
    let xsdt_address = read_u64(bytes, 24).ok_or(AcpiError::InvalidRsdpLength)?;
    let parsed = ParsedRsdp {
        revision,
        length,
        rsdt_address,
        xsdt_address,
    };
    let _ = parsed.root()?;
    Ok(parsed)
}

fn acpi_region_contains<S: MemoryRegionSource + ?Sized>(
    memory_map: &S,
    physical_start: u64,
    length: u64,
) -> bool {
    if length == 0 {
        return false;
    }
    let Some(physical_end) = physical_start.checked_add(length) else {
        return false;
    };

    // The validated Limine memory map is sorted and non-overlapping. Permit
    // a table range to cross adjacent ACPI-mapped entries, but never a gap or
    // an entry whose type is not guaranteed to be present in the HHDM.
    let mut covered_until = physical_start;
    for index in 0..memory_map.region_count() {
        let Some(region) = memory_map.region_at(index) else {
            return false;
        };
        let Some(region_end) = region.base.checked_add(region.length) else {
            return false;
        };
        if region_end <= covered_until {
            continue;
        }
        if region.base > covered_until
            || !matches!(
                region.kind,
                MemoryRegionKind::AcpiReclaimable
                    | MemoryRegionKind::AcpiNvs
                    | MemoryRegionKind::ReservedMapped
            )
        {
            return false;
        }
        covered_until = core::cmp::min(region_end, physical_end);
        if covered_until == physical_end {
            return true;
        }
    }
    false
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(0u8, |sum, value| sum.wrapping_add(*value))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let value = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let value = bytes.get(offset..end)?;
    Some(u64::from_le_bytes([
        value[0], value[1], value[2], value[3], value[4], value[5], value[6], value[7],
    ]))
}

fn set_checksum(bytes: &mut [u8], checksum_offset: usize) -> bool {
    if checksum_offset >= bytes.len() {
        return false;
    }
    bytes[checksum_offset] = 0;
    let sum = checksum(bytes);
    bytes[checksum_offset] = 0u8.wrapping_sub(sum);
    true
}

/// Synthetic parser and memory-map regression checks run during QEMU boot.
pub(crate) fn test_rsdp_parser_contract() -> bool {
    use crate::memory::MemoryRegion;

    let mut bytes = [0u8; RSDP_V2_MIN_BYTES];
    bytes[..8].copy_from_slice(RSDP_SIGNATURE);
    bytes[15] = 2;
    bytes[16..20].copy_from_slice(&0x1000u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&(RSDP_V2_MIN_BYTES as u32).to_le_bytes());
    bytes[24..32].copy_from_slice(&0x2000u64.to_le_bytes());

    if !set_checksum(&mut bytes[..RSDP_V1_BYTES], 8) || !set_checksum(&mut bytes, 32) {
        return false;
    }

    let parsed = match parse_rsdp_bytes(&bytes) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if parsed.revision != 2
        || parsed.length != RSDP_V2_MIN_BYTES as u32
        || parsed.rsdt_address != 0x1000
        || parsed.xsdt_address != 0x2000
        || parsed.root() != Ok((AcpiRootKind::Xsdt, 0x2000))
    {
        return false;
    }

    // Root-table addresses are byte addresses; do not impose an alignment
    // constraint that the ACPI table format does not require.
    let mut unaligned_root = bytes;
    unaligned_root[24..32].copy_from_slice(&0x2003u64.to_le_bytes());
    if !set_checksum(&mut unaligned_root, 32) {
        return false;
    }
    let unaligned_parsed = match parse_rsdp_bytes(&unaligned_root) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if unaligned_parsed.root() != Ok((AcpiRootKind::Xsdt, 0x2003)) {
        return false;
    }

    let mut v1 = [0u8; RSDP_V1_BYTES];
    v1[..8].copy_from_slice(RSDP_SIGNATURE);
    v1[15] = 0;
    v1[16..20].copy_from_slice(&0x3000u32.to_le_bytes());
    if !set_checksum(&mut v1, 8) {
        return false;
    }
    let parsed_v1 = match parse_rsdp_bytes(&v1) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if parsed_v1.revision != 0
        || parsed_v1.length != RSDP_V1_BYTES as u32
        || parsed_v1.root() != Ok((AcpiRootKind::Rsdt, 0x3000))
    {
        return false;
    }

    let mut bad_signature = bytes;
    bad_signature[0] ^= 0xff;
    if parse_rsdp_bytes(&bad_signature) != Err(AcpiError::InvalidRsdpSignature) {
        return false;
    }

    let mut bad_v1_checksum = bytes;
    bad_v1_checksum[8] ^= 1;
    if parse_rsdp_bytes(&bad_v1_checksum) != Err(AcpiError::InvalidRsdpChecksum) {
        return false;
    }

    let mut bad_extended_checksum = bytes;
    bad_extended_checksum[32] ^= 1;
    if parse_rsdp_bytes(&bad_extended_checksum) != Err(AcpiError::InvalidExtendedRsdpChecksum) {
        return false;
    }

    let mut bad_length = bytes;
    bad_length[20..24].copy_from_slice(&35u32.to_le_bytes());
    if parse_rsdp_bytes(&bad_length) != Err(AcpiError::InvalidRsdpLength) {
        return false;
    }

    let mut missing_root = bytes;
    missing_root[16..20].copy_from_slice(&0u32.to_le_bytes());
    missing_root[24..32].copy_from_slice(&0u64.to_le_bytes());
    let _ = set_checksum(&mut missing_root[..RSDP_V1_BYTES], 8);
    let _ = set_checksum(&mut missing_root, 32);
    if parse_rsdp_bytes(&missing_root) != Err(AcpiError::MissingRootTable) {
        return false;
    }

    struct TestRegions<const N: usize>([MemoryRegion; N]);
    impl<const N: usize> MemoryRegionSource for TestRegions<N> {
        fn region_count(&self) -> usize {
            self.0.len()
        }
        fn region_at(&self, index: usize) -> Option<MemoryRegion> {
            self.0.get(index).copied()
        }
    }

    let acpi_region = TestRegions([MemoryRegion {
        base: 0x1000,
        length: 0x4000,
        kind: MemoryRegionKind::AcpiReclaimable,
    }]);
    if !acpi_region_contains(&acpi_region, 0x1000, 36)
        || !acpi_region_contains(&acpi_region, 0x2003, ACPI_SDT_HEADER_BYTES)
        || !acpi_region_contains(&acpi_region, 0x4ff0, 0x10)
        || acpi_region_contains(&acpi_region, 0x4ff0, 0x20)
        || acpi_region_contains(&acpi_region, u64::MAX - 7, 16)
    {
        return false;
    }

    let adjacent_acpi_regions = TestRegions([
        MemoryRegion {
            base: 0x1000,
            length: 0x1000,
            kind: MemoryRegionKind::AcpiReclaimable,
        },
        MemoryRegion {
            base: 0x2000,
            length: 0x1000,
            kind: MemoryRegionKind::AcpiNvs,
        },
    ]);
    let gapped_acpi_regions = TestRegions([
        MemoryRegion {
            base: 0x1000,
            length: 0x0ff0,
            kind: MemoryRegionKind::AcpiReclaimable,
        },
        MemoryRegion {
            base: 0x2001,
            length: 0x0fff,
            kind: MemoryRegionKind::AcpiNvs,
        },
    ]);
    if !acpi_region_contains(&adjacent_acpi_regions, 0x1ff0, 0x20)
        || acpi_region_contains(&gapped_acpi_regions, 0x1ff0, 0x20)
    {
        return false;
    }

    let nvs_region = TestRegions([MemoryRegion {
        base: 0x1000,
        length: 0x4000,
        kind: MemoryRegionKind::AcpiNvs,
    }]);
    let reserved_mapped_region = TestRegions([MemoryRegion {
        base: 0x1000,
        length: 0x4000,
        kind: MemoryRegionKind::ReservedMapped,
    }]);
    if !acpi_region_contains(&nvs_region, 0x1000, 36)
        || !acpi_region_contains(&reserved_mapped_region, 0x1000, 36)
    {
        return false;
    }

    let usable_region = TestRegions([MemoryRegion {
        base: 0x1000,
        length: 0x4000,
        kind: MemoryRegionKind::Usable,
    }]);
    !acpi_region_contains(&usable_region, 0x1000, 36)
}
