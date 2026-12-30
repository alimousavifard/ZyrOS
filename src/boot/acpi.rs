// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only ACPI RSDP discovery at the Limine handoff boundary.
//!
//! The ACPI boundary validates and snapshots the RSDP plus a bounded
//! RSDT/XSDT catalog, then captures bounded MADT/FADT platform facts. Parsing
//! is read-only: it does not map MMIO, access APIC registers or enable interrupts.
//! Firmware pointers are reduced to scalar physical addresses before the Limine
//! response is cleared.

use core::mem::MaybeUninit;
use core::ptr;
use core::slice;

use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;
use crate::memory::{MemoryRegionKind, MemoryRegionSource};

use super::limine::LimineRsdp;

pub mod fadt;
pub mod madt;
mod sdt;

const RSDP_SIGNATURE: &[u8; 8] = b"RSD PTR ";
const RSDP_V1_BYTES: usize = 20;
const RSDP_V2_MIN_BYTES: usize = 36;
const MAX_RSDP_BYTES: usize = 4096;
const ACPI_SDT_HEADER_BYTES: u64 = 36;
const MAX_ACPI_ROOT_TABLE_ENTRIES: usize = 256;
const MAX_ACPI_ROOT_TABLE_BYTES: usize =
    ACPI_SDT_HEADER_BYTES as usize + MAX_ACPI_ROOT_TABLE_ENTRIES * 8;

// The platform snapshot is kept in a dedicated BSS workspace instead of
// enlarging AcpiDiscovery/BootInfo values carried through allocator phases.
// It is initialized once during single-CPU early boot before publication.
#[used]
#[link_section = ".bss.zyros_acpi_platform_storage"]
static mut ACPI_PLATFORM_STORAGE: MaybeUninit<AcpiPlatformStorage> = MaybeUninit::uninit();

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

/// ZyrOS-owned, pointer-free catalog of the selected RSDT/XSDT entries.
#[derive(Debug, PartialEq, Eq)]
pub struct AcpiRootTableSnapshot {
    revision: u8,
    length: u32,
    entry_count: u16,
    entries: [u64; MAX_ACPI_ROOT_TABLE_ENTRIES],
}

impl AcpiRootTableSnapshot {
    pub const fn revision(&self) -> u8 {
        self.revision
    }

    pub const fn length(&self) -> u32 {
        self.length
    }

    pub const fn entry_count(&self) -> usize {
        self.entry_count as usize
    }

    pub fn entry_physical_address(&self, index: usize) -> Option<u64> {
        if index < self.entry_count as usize {
            Some(self.entries[index])
        } else {
            None
        }
    }
}

/// Backing storage for the immutable platform snapshot. Large table records
/// live in dedicated BSS storage rather than on the BootInfo/Orchestrator stack.
struct AcpiPlatformStorage {
    madt: MaybeUninit<madt::MadtSnapshot>,
    fadt: MaybeUninit<fadt::FadtSnapshot>,
    madt_available: bool,
    fadt_available: bool,
}

impl AcpiPlatformStorage {
    const fn empty() -> Self {
        Self {
            madt: MaybeUninit::uninit(),
            fadt: MaybeUninit::uninit(),
            madt_available: false,
            fadt_available: false,
        }
    }
}

// Keep this firmware snapshot within a small, explicit static-memory budget.
const _: () = assert!(core::mem::size_of::<AcpiPlatformStorage>() <= 4096);

/// Immutable view of the validated platform-table snapshot. The backing data
/// is ZyrOS-owned BSS and contains no firmware or Limine pointers.
#[derive(Clone, Copy)]
pub struct AcpiPlatformSnapshot {
    storage: &'static AcpiPlatformStorage,
}

impl AcpiPlatformSnapshot {
    pub fn madt(&self) -> Option<&'static madt::MadtSnapshot> {
        if !self.storage.madt_available {
            return None;
        }
        // SAFETY: the availability flag is published only after parse_into
        // initialized the complete immutable MADT snapshot.
        Some(unsafe { self.storage.madt.assume_init_ref() })
    }

    pub fn fadt(&self) -> Option<&'static fadt::FadtSnapshot> {
        if !self.storage.fadt_available {
            return None;
        }
        // SAFETY: the availability flag is published only after the complete
        // FADT value has been written into the dedicated BSS slot.
        Some(unsafe { self.storage.fadt.assume_init_ref() })
    }
}

impl core::fmt::Debug for AcpiPlatformSnapshot {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("AcpiPlatformSnapshot")
            .field("madt", &self.madt())
            .field("fadt", &self.fadt())
            .finish()
    }
}

impl PartialEq for AcpiPlatformSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.madt() == other.madt() && self.fadt() == other.fadt()
    }
}

impl Eq for AcpiPlatformSnapshot {}

/// ZyrOS-owned RSDP/root-table summary plus a small view of the separately
/// reserved, pointer-free platform-table snapshot.
#[derive(Debug, PartialEq, Eq)]
pub struct AcpiRsdpSnapshot {
    physical_address: u64,
    revision: u8,
    length: u32,
    rsdt_address: u32,
    root_kind: AcpiRootKind,
    root_physical_address: u64,
    root_table: AcpiRootTableSnapshot,
    platform: AcpiPlatformSnapshot,
}

impl AcpiRsdpSnapshot {
    pub const fn physical_address(&self) -> u64 {
        self.physical_address
    }

    pub const fn revision(&self) -> u8 {
        self.revision
    }

    pub const fn length(&self) -> u32 {
        self.length
    }

    pub const fn rsdt_address(&self) -> u32 {
        self.rsdt_address
    }

    pub const fn root_kind(&self) -> AcpiRootKind {
        self.root_kind
    }

    pub const fn root_physical_address(&self) -> u64 {
        self.root_physical_address
    }

    pub const fn root_table(&self) -> &AcpiRootTableSnapshot {
        &self.root_table
    }

    pub const fn platform(&self) -> &AcpiPlatformSnapshot {
        &self.platform
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpiError {
    MissingResponse,
    InvalidLimineResponse,
    UnsupportedBaseRevision,
    AddressOverflow,
    RsdpAddressOutsideHhdm,
    RsdpOutsideAcpiMemory,
    InvalidRsdpSignature,
    InvalidRsdpChecksum,
    InvalidRsdpLength,
    InvalidExtendedRsdpChecksum,
    MissingRootTable,
    RootTableAddressOverflow,
    RootTableHeaderOutsideAcpiMemory,
    RootTableOutsideAcpiMemory,
    InvalidRootTableSignature,
    InvalidRootTableLength,
    InvalidRootTableEntryArray,
    InvalidRootTableChecksum,
    TooManyRootTableEntries,
    NullRootTableEntry,
    ChildTableHeaderOutsideAcpiMemory,
    ChildTableAddressOverflow,
    InvalidChildTableHeader,
    ChildTableOutsideAcpiMemory,
    ChildTableTooLarge,
    DuplicateMadtTable,
    DuplicateFadtTable,
    Madt(madt::MadtError),
    Fadt(fadt::FadtError),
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
            Self::RsdpOutsideAcpiMemory => {
                "ACPI RSDP bytes are not covered by an ACPI-mapped memory region"
            }
            Self::InvalidRsdpSignature => "ACPI RSDP signature is invalid",
            Self::InvalidRsdpChecksum => "ACPI RSDP v1 checksum is invalid",
            Self::InvalidRsdpLength => "ACPI RSDP extended length is invalid",
            Self::InvalidExtendedRsdpChecksum => "ACPI RSDP extended checksum is invalid",
            Self::MissingRootTable => "ACPI RSDP does not identify an RSDT or XSDT",
            Self::RootTableAddressOverflow => "ACPI root-table HHDM address overflows",
            Self::RootTableHeaderOutsideAcpiMemory => {
                "ACPI root-table header is outside ACPI-mapped memory"
            }
            Self::RootTableOutsideAcpiMemory => {
                "complete ACPI root table is outside ACPI-mapped memory"
            }
            Self::InvalidRootTableSignature => "ACPI root-table signature does not match RSDT/XSDT",
            Self::InvalidRootTableLength => {
                "ACPI root-table length is invalid or exceeds the bound"
            }
            Self::InvalidRootTableEntryArray => {
                "ACPI root-table entry array has an invalid byte length"
            }
            Self::InvalidRootTableChecksum => "ACPI root-table checksum is invalid",
            Self::TooManyRootTableEntries => "ACPI root table exceeds the entry snapshot capacity",
            Self::NullRootTableEntry => "ACPI root table contains a null table address",
            Self::ChildTableHeaderOutsideAcpiMemory => {
                "ACPI child-table header is outside ACPI-mapped memory"
            }
            Self::ChildTableAddressOverflow => "ACPI child-table HHDM address overflows",
            Self::InvalidChildTableHeader => "ACPI child-table header is malformed",
            Self::ChildTableOutsideAcpiMemory => {
                "complete ACPI child table is outside ACPI-mapped memory"
            }
            Self::ChildTableTooLarge => "consumed ACPI child table exceeds its parser bound",
            Self::DuplicateMadtTable => "ACPI root catalog contains more than one MADT",
            Self::DuplicateFadtTable => "ACPI root catalog contains more than one FADT",
            Self::Madt(error) => error.as_str(),
            Self::Fadt(error) => error.as_str(),
        }
    }
}

/// Availability of the read-only ACPI RSDP snapshot.
#[derive(Debug, PartialEq, Eq)]
pub enum AcpiDiscovery {
    Available(AcpiRsdpSnapshot),
    Unavailable(AcpiError),
}

impl AcpiDiscovery {
    pub const fn snapshot(&self) -> Option<&AcpiRsdpSnapshot> {
        match self {
            Self::Available(snapshot) => Some(snapshot),
            Self::Unavailable(_) => None,
        }
    }

    pub const fn error(&self) -> Option<AcpiError> {
        match self {
            Self::Available(_) => None,
            Self::Unavailable(error) => Some(*error),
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
    stack_start: u64,
    stack_end: u64,
) -> AcpiDiscovery {
    if base_revision < 4 {
        return AcpiDiscovery::Unavailable(AcpiError::UnsupportedBaseRevision);
    }

    let rsdp = match unsafe { LimineRsdp::from_handoff() } {
        Ok(Some(value)) => value,
        Ok(None) => return AcpiDiscovery::Unavailable(AcpiError::MissingResponse),
        Err(_) => return AcpiDiscovery::Unavailable(AcpiError::InvalidLimineResponse),
    };

    match unsafe {
        capture_rsdp(
            rsdp.virtual_address(),
            hhdm_offset,
            memory_map,
            stack_start,
            stack_end,
        )
    } {
        Ok(snapshot) => AcpiDiscovery::Available(snapshot),
        Err(error) => AcpiDiscovery::Unavailable(error),
    }
}

unsafe fn capture_rsdp<S: MemoryRegionSource + ?Sized>(
    rsdp_virtual_address: u64,
    hhdm_offset: u64,
    memory_map: &S,
    stack_start: u64,
    stack_end: u64,
) -> Result<AcpiRsdpSnapshot, AcpiError> {
    let physical_address = rsdp_virtual_address
        .checked_sub(hhdm_offset)
        .ok_or(AcpiError::RsdpAddressOutsideHhdm)?;

    // Limine supplied a byte pointer, not a legacy BIOS scan candidate.
    // OVMF can place the extended RSDP at a non-16-byte boundary. Keep
    // the exact address and check each span before reading it as bytes.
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
    // Read the packed firmware data as bytes and validate the complete table
    // before copying its bounded entry list into the kernel-owned snapshot.
    let root_table =
        unsafe { capture_root_table(root_kind, root_physical_address, hhdm_offset, memory_map)? };
    report_bootstrap_stack_checkpoint("boot_info_acpi_root_table_captured", stack_start, stack_end);

    let platform_storage_ptr =
        ptr::addr_of_mut!(ACPI_PLATFORM_STORAGE).cast::<AcpiPlatformStorage>();
    // SAFETY: BootInfo capture is one-shot and occurs on the single CPU before
    // any interrupt-driven or secondary-CPU consumer exists. Initialize the
    // dedicated BSS workspace before parsing; it is published only on success.
    unsafe { platform_storage_ptr.write(AcpiPlatformStorage::empty()) };
    let platform_storage = unsafe { &mut *platform_storage_ptr };
    unsafe {
        capture_platform_tables(&root_table, hhdm_offset, memory_map, platform_storage)?;
    }
    let platform_storage =
        unsafe { &*ptr::addr_of!(ACPI_PLATFORM_STORAGE).cast::<AcpiPlatformStorage>() };
    let platform = AcpiPlatformSnapshot {
        storage: platform_storage,
    };
    report_bootstrap_stack_checkpoint(
        "boot_info_acpi_platform_tables_captured",
        stack_start,
        stack_end,
    );

    Ok(AcpiRsdpSnapshot {
        physical_address,
        revision: parsed.revision,
        length: parsed.length,
        rsdt_address: parsed.rsdt_address,
        root_kind,
        root_physical_address,
        root_table,
        platform,
    })
}

/// Read and validate the selected RSDT/XSDT through Limine's ACPI HHDM mapping.
///
/// # Safety
/// The caller must satisfy the Limine base-revision-4+ ACPI mapping contract.
/// `memory_map` must be the validated stable Limine map and `hhdm_offset` must
/// be the copied offset from the validated HHDM response.
unsafe fn capture_root_table<S: MemoryRegionSource + ?Sized>(
    root_kind: AcpiRootKind,
    root_physical_address: u64,
    hhdm_offset: u64,
    memory_map: &S,
) -> Result<AcpiRootTableSnapshot, AcpiError> {
    if !acpi_region_contains(memory_map, root_physical_address, ACPI_SDT_HEADER_BYTES) {
        return Err(AcpiError::RootTableHeaderOutsideAcpiMemory);
    }

    let root_virtual_address = hhdm_offset
        .checked_add(root_physical_address)
        .ok_or(AcpiError::RootTableAddressOverflow)?;
    let root_virtual_address_usize =
        usize::try_from(root_virtual_address).map_err(|_| AcpiError::RootTableAddressOverflow)?;
    if root_virtual_address_usize == 0
        || root_virtual_address
            .checked_add(ACPI_SDT_HEADER_BYTES)
            .is_none()
    {
        return Err(AcpiError::RootTableAddressOverflow);
    }

    // SAFETY: Limine base revision 4+ maps the complete ACPI-mapped physical
    // range in the HHDM. The 36-byte header range was checked above. A u8
    // slice has alignment 1, so an unaligned firmware address is valid here.
    let header = unsafe {
        slice::from_raw_parts(
            root_virtual_address_usize as *const u8,
            ACPI_SDT_HEADER_BYTES as usize,
        )
    };
    let length = read_u32(header, 4).ok_or(AcpiError::InvalidRootTableLength)?;
    let length_usize = usize::try_from(length).map_err(|_| AcpiError::InvalidRootTableLength)?;
    if length_usize < ACPI_SDT_HEADER_BYTES as usize || length_usize > MAX_ACPI_ROOT_TABLE_BYTES {
        return Err(AcpiError::InvalidRootTableLength);
    }
    if root_virtual_address.checked_add(length as u64).is_none()
        || root_virtual_address_usize
            .checked_add(length_usize)
            .is_none()
    {
        return Err(AcpiError::RootTableAddressOverflow);
    }
    if !acpi_region_contains(memory_map, root_physical_address, length as u64) {
        return Err(AcpiError::RootTableOutsideAcpiMemory);
    }

    // SAFETY: The complete declared table range is covered by validated
    // ACPI-mapped memory and therefore present in Limine's HHDM. The length
    // is bounded above and the byte pointer does not require natural alignment.
    let table =
        unsafe { slice::from_raw_parts(root_virtual_address_usize as *const u8, length_usize) };
    parse_root_table_bytes(table, root_kind)
}

/// Read every child SDT header referenced by the validated root catalog and
/// fully validate only the platform tables currently consumed by ZyrOS.
/// Unknown tables are range-checked and skipped without retaining firmware
/// pointers or interpreting table-specific payloads.
///
/// # Safety
/// The caller must satisfy the Limine base-revision-4+ ACPI HHDM mapping
/// contract and provide the validated, stable memory map.
unsafe fn capture_platform_tables<S: MemoryRegionSource + ?Sized>(
    root_table: &AcpiRootTableSnapshot,
    hhdm_offset: u64,
    memory_map: &S,
    platform: &mut AcpiPlatformStorage,
) -> Result<(), AcpiError> {
    for index in 0..root_table.entry_count() {
        let physical_address = root_table
            .entry_physical_address(index)
            .ok_or(AcpiError::InvalidChildTableHeader)?;
        if !acpi_region_contains(memory_map, physical_address, sdt::SDT_HEADER_BYTES as u64) {
            return Err(AcpiError::ChildTableHeaderOutsideAcpiMemory);
        }

        let virtual_address = hhdm_offset
            .checked_add(physical_address)
            .ok_or(AcpiError::ChildTableAddressOverflow)?;
        let virtual_address_usize =
            usize::try_from(virtual_address).map_err(|_| AcpiError::ChildTableAddressOverflow)?;
        if virtual_address_usize == 0
            || virtual_address
                .checked_add(sdt::SDT_HEADER_BYTES as u64)
                .is_none()
            || virtual_address_usize
                .checked_add(sdt::SDT_HEADER_BYTES)
                .is_none()
        {
            return Err(AcpiError::ChildTableAddressOverflow);
        }

        // SAFETY: the complete common header is covered by an ACPI-mapped
        // memory range, mapped in the Limine HHDM, and read as alignment-1 bytes.
        let header_bytes = unsafe {
            slice::from_raw_parts(virtual_address_usize as *const u8, sdt::SDT_HEADER_BYTES)
        };
        let header =
            sdt::parse_header(header_bytes).map_err(|_| AcpiError::InvalidChildTableHeader)?;
        let table_length = header.length() as u64;
        if !acpi_region_contains(memory_map, physical_address, table_length) {
            return Err(AcpiError::ChildTableOutsideAcpiMemory);
        }
        if virtual_address.checked_add(table_length).is_none() {
            return Err(AcpiError::ChildTableAddressOverflow);
        }

        let signature = header.signature();
        if signature != *b"APIC" && signature != *b"FACP" {
            continue;
        }
        let maximum_table_length = if signature == *b"APIC" {
            madt::MAX_MADT_TABLE_BYTES
        } else {
            fadt::MAX_FADT_TABLE_BYTES
        };
        if table_length > maximum_table_length as u64 {
            return Err(AcpiError::ChildTableTooLarge);
        }

        let table_length_usize =
            usize::try_from(table_length).map_err(|_| AcpiError::InvalidChildTableHeader)?;
        if virtual_address_usize
            .checked_add(table_length_usize)
            .is_none()
        {
            return Err(AcpiError::ChildTableAddressOverflow);
        }
        // SAFETY: the full declared table range was checked against the stable
        // ACPI memory map and the HHDM address arithmetic was checked above.
        let table = unsafe {
            slice::from_raw_parts(virtual_address_usize as *const u8, table_length_usize)
        };

        if signature == *b"APIC" {
            if platform.madt_available {
                return Err(AcpiError::DuplicateMadtTable);
            }
            madt::parse_into(table, physical_address, &mut platform.madt)
                .map_err(AcpiError::Madt)?;
            platform.madt_available = true;
        } else {
            if platform.fadt_available {
                return Err(AcpiError::DuplicateFadtTable);
            }
            let snapshot = fadt::parse(table, physical_address).map_err(AcpiError::Fadt)?;
            platform.fadt.write(snapshot);
            platform.fadt_available = true;
        }
    }

    Ok(())
}

fn parse_root_table_bytes(
    bytes: &[u8],
    root_kind: AcpiRootKind,
) -> Result<AcpiRootTableSnapshot, AcpiError> {
    if bytes.len() < ACPI_SDT_HEADER_BYTES as usize {
        return Err(AcpiError::InvalidRootTableLength);
    }

    let expected_signature: &[u8; 4] = match root_kind {
        AcpiRootKind::Rsdt => b"RSDT",
        AcpiRootKind::Xsdt => b"XSDT",
    };
    if &bytes[..4] != expected_signature {
        return Err(AcpiError::InvalidRootTableSignature);
    }

    let length = read_u32(bytes, 4).ok_or(AcpiError::InvalidRootTableLength)?;
    let length_usize = usize::try_from(length).map_err(|_| AcpiError::InvalidRootTableLength)?;
    if length_usize < ACPI_SDT_HEADER_BYTES as usize
        || length_usize > MAX_ACPI_ROOT_TABLE_BYTES
        || bytes.len() != length_usize
    {
        return Err(AcpiError::InvalidRootTableLength);
    }

    let entry_width = match root_kind {
        AcpiRootKind::Rsdt => 4,
        AcpiRootKind::Xsdt => 8,
    };
    let entry_bytes = length_usize - ACPI_SDT_HEADER_BYTES as usize;
    if !entry_bytes.is_multiple_of(entry_width) {
        return Err(AcpiError::InvalidRootTableEntryArray);
    }
    let entry_count = entry_bytes / entry_width;
    if entry_count > MAX_ACPI_ROOT_TABLE_ENTRIES {
        return Err(AcpiError::TooManyRootTableEntries);
    }
    if checksum(&bytes[..length_usize]) != 0 {
        return Err(AcpiError::InvalidRootTableChecksum);
    }

    let mut entries = [0u64; MAX_ACPI_ROOT_TABLE_ENTRIES];
    for (index, entry) in entries.iter_mut().enumerate().take(entry_count) {
        let offset = (ACPI_SDT_HEADER_BYTES as usize)
            .checked_add(
                index
                    .checked_mul(entry_width)
                    .ok_or(AcpiError::InvalidRootTableEntryArray)?,
            )
            .ok_or(AcpiError::InvalidRootTableEntryArray)?;
        let address = match root_kind {
            AcpiRootKind::Rsdt => {
                read_u32(bytes, offset).ok_or(AcpiError::InvalidRootTableEntryArray)? as u64
            }
            AcpiRootKind::Xsdt => {
                read_u64(bytes, offset).ok_or(AcpiError::InvalidRootTableEntryArray)?
            }
        };
        if address == 0 {
            return Err(AcpiError::NullRootTableEntry);
        }
        *entry = address;
    }

    Ok(AcpiRootTableSnapshot {
        revision: bytes[8],
        length,
        entry_count: entry_count as u16,
        entries,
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

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let value = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([value[0], value[1]]))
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

/// Synthetic parser contracts for the independently versioned platform tables.
pub(crate) fn test_platform_table_parser_contract() -> bool {
    madt::test_parser_contract() && fadt::test_parser_contract()
}

/// Synthetic parser and memory-map regression checks run during QEMU boot.
pub(crate) fn test_rsdp_parser_contract() -> bool {
    use crate::memory::MemoryRegion;

    let unavailable = AcpiDiscovery::Unavailable(AcpiError::MissingResponse);
    if unavailable.snapshot().is_some() || unavailable.error() != Some(AcpiError::MissingResponse) {
        return false;
    }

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

    // Model the extended RSDP four bytes past a 16-byte boundary.
    #[repr(align(16))]
    struct FirmwareBytes([u8; RSDP_V2_MIN_BYTES + 4]);
    let mut firmware = FirmwareBytes([0; RSDP_V2_MIN_BYTES + 4]);
    firmware.0[4..].copy_from_slice(&bytes);
    if parse_rsdp_bytes(&firmware.0[4..]) != Ok(parsed) {
        return false;
    }
    firmware.0[4 + 32] ^= 1;
    if parse_rsdp_bytes(&firmware.0[4..]).is_ok() {
        return false;
    }

    let mut rsdt = [0u8; 44];
    rsdt[..4].copy_from_slice(b"RSDT");
    rsdt[4..8].copy_from_slice(&44u32.to_le_bytes());
    rsdt[8] = 1;
    rsdt[36..40].copy_from_slice(&0x0ffe_2106u32.to_le_bytes());
    rsdt[40..44].copy_from_slice(&0x0ffe_21fau32.to_le_bytes());
    if !set_checksum(&mut rsdt, 9) {
        return false;
    }
    let rsdt_snapshot = match parse_root_table_bytes(&rsdt, AcpiRootKind::Rsdt) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if rsdt_snapshot.revision() != 1
        || rsdt_snapshot.length() != 44
        || rsdt_snapshot.entry_count() != 2
        || rsdt_snapshot.entry_physical_address(0) != Some(0x0ffe_2106)
        || rsdt_snapshot.entry_physical_address(1) != Some(0x0ffe_21fa)
        || rsdt_snapshot.entry_physical_address(2).is_some()
    {
        return false;
    }

    let mut xsdt = [0u8; 52];
    xsdt[..4].copy_from_slice(b"XSDT");
    xsdt[4..8].copy_from_slice(&52u32.to_le_bytes());
    xsdt[8] = 1;
    xsdt[36..44].copy_from_slice(&0x1_0000_3000u64.to_le_bytes());
    xsdt[44..52].copy_from_slice(&0x2003u64.to_le_bytes());
    if !set_checksum(&mut xsdt, 9) {
        return false;
    }
    let xsdt_snapshot = match parse_root_table_bytes(&xsdt, AcpiRootKind::Xsdt) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if xsdt_snapshot.entry_count() != 2
        || xsdt_snapshot.entry_physical_address(0) != Some(0x1_0000_3000)
        || xsdt_snapshot.entry_physical_address(1) != Some(0x2003)
    {
        return false;
    }

    let mut bad_root_signature = rsdt;
    bad_root_signature[0] ^= 0xff;
    if parse_root_table_bytes(&bad_root_signature, AcpiRootKind::Rsdt)
        != Err(AcpiError::InvalidRootTableSignature)
    {
        return false;
    }

    let mut bad_root_checksum = rsdt;
    bad_root_checksum[9] ^= 1;
    if parse_root_table_bytes(&bad_root_checksum, AcpiRootKind::Rsdt)
        != Err(AcpiError::InvalidRootTableChecksum)
    {
        return false;
    }

    let mut bad_root_length = rsdt;
    bad_root_length[4..8].copy_from_slice(&35u32.to_le_bytes());
    if parse_root_table_bytes(&bad_root_length, AcpiRootKind::Rsdt)
        != Err(AcpiError::InvalidRootTableLength)
    {
        return false;
    }
    if parse_root_table_bytes(&rsdt[..43], AcpiRootKind::Rsdt)
        != Err(AcpiError::InvalidRootTableLength)
    {
        return false;
    }
    let mut trailing_root_bytes = [0u8; 45];
    trailing_root_bytes[..rsdt.len()].copy_from_slice(&rsdt);
    if parse_root_table_bytes(&trailing_root_bytes, AcpiRootKind::Rsdt)
        != Err(AcpiError::InvalidRootTableLength)
    {
        return false;
    }

    let mut oversized_root_table = [0u8; ACPI_SDT_HEADER_BYTES as usize];
    oversized_root_table[..4].copy_from_slice(b"RSDT");
    oversized_root_table[4..8]
        .copy_from_slice(&((MAX_ACPI_ROOT_TABLE_BYTES as u32) + 1).to_le_bytes());
    if parse_root_table_bytes(&oversized_root_table, AcpiRootKind::Rsdt)
        != Err(AcpiError::InvalidRootTableLength)
    {
        return false;
    }

    let mut partial_root_entry = [0u8; 41];
    partial_root_entry[..4].copy_from_slice(b"RSDT");
    partial_root_entry[4..8].copy_from_slice(&41u32.to_le_bytes());
    if !set_checksum(&mut partial_root_entry, 9) {
        return false;
    }
    if parse_root_table_bytes(&partial_root_entry, AcpiRootKind::Rsdt)
        != Err(AcpiError::InvalidRootTableEntryArray)
    {
        return false;
    }

    let mut null_root_entry = rsdt;
    null_root_entry[36..40].copy_from_slice(&0u32.to_le_bytes());
    if !set_checksum(&mut null_root_entry, 9) {
        return false;
    }
    if parse_root_table_bytes(&null_root_entry, AcpiRootKind::Rsdt)
        != Err(AcpiError::NullRootTableEntry)
    {
        return false;
    }

    let too_many_length = ACPI_SDT_HEADER_BYTES as usize + (MAX_ACPI_ROOT_TABLE_ENTRIES + 1) * 4;
    let mut too_many_entries = [0u8; MAX_ACPI_ROOT_TABLE_BYTES];
    too_many_entries[..4].copy_from_slice(b"RSDT");
    too_many_entries[4..8].copy_from_slice(&(too_many_length as u32).to_le_bytes());
    for index in 0..=MAX_ACPI_ROOT_TABLE_ENTRIES {
        let offset = ACPI_SDT_HEADER_BYTES as usize + index * 4;
        too_many_entries[offset..offset + 4]
            .copy_from_slice(&((index as u32 + 1) * 0x1000).to_le_bytes());
    }
    if !set_checksum(&mut too_many_entries[..too_many_length], 9) {
        return false;
    }
    if parse_root_table_bytes(&too_many_entries[..too_many_length], AcpiRootKind::Rsdt)
        != Err(AcpiError::TooManyRootTableEntries)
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
        || !acpi_region_contains(&acpi_region, 0x2003, 44)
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
