// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal Limine boot protocol definitions and memory-map/HHDM/ACPI adapters.
//!
//! This module is the only place where the memory core knows about Limine's
//! memory-map ABI. The rest of ZyrOS consumes normalized MemoryRegion values.

pub(super) mod framebuffer;
mod panel;

use core::mem::{align_of, size_of};
use core::ptr;

use crate::memory::map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};

// Limine base-revision request markers are owned by this protocol adapter.
#[used]
#[link_section = ".limine_requests_start"]
static LIMINE_REQUESTS_START: [u64; 4] = [
    0xf6b8_f4b3_9de7_d1ae,
    0xfab9_1a69_40fc_b9cf,
    0x785c_6ed0_15d3_e316,
    0x181e_920a_7852_b9d9,
];

#[used]
#[link_section = ".limine_requests"]
static mut LIMINE_BASE_REVISION: [u64; 3] = [0xf956_2b2d_5c95_a6c8, 0x6a7b_3849_4453_6bdc, 5];

const LIMINE_BASE_REVISION_MAGIC2: u64 = 0x6a7b_3849_4453_6bdc;
pub(crate) const MINIMUM_LIMINE_BASE_REVISION: u64 = 5;

#[used]
#[link_section = ".limine_requests_end"]
static LIMINE_REQUESTS_END: [u64; 2] = [0xadc0_e053_1bb1_0d03, 0x9572_709f_3176_4c62];

/// Read the bootloader-updated Limine base-revision tag using volatile loads.
pub(crate) fn loaded_base_revision() -> Option<u64> {
    let tag = core::ptr::addr_of!(LIMINE_BASE_REVISION).cast::<u64>();
    let loaded_revision = unsafe { tag.add(1).read_volatile() };
    let request_status = unsafe { tag.add(2).read_volatile() };

    if request_status == 0
        && loaded_revision != LIMINE_BASE_REVISION_MAGIC2
        && loaded_revision >= MINIMUM_LIMINE_BASE_REVISION
    {
        Some(loaded_revision)
    } else {
        None
    }
}

/// Limine memory-map request ID (protocol revision 0).
const MEMMAP_REQUEST_ID: [u64; 4] = [
    0xc7b1_dd30_df4c_8b88,
    0x0a82_e883_a194_f07b,
    0x67cf_3d9d_378a_806f,
    0xe304_acdf_c50c_3c62,
];

#[repr(C)]
pub struct LimineMemmapRequest {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: *mut LimineMemmapResponse,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LimineMemmapResponse {
    pub revision: u64,
    pub entry_count: u64,
    pub entries: *mut *mut LimineMemmapEntry,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LimineMemmapEntry {
    pub base: u64,
    pub length: u64,
    pub kind: u64,
}

// Limine's memory-map ABI type values. These constants stay private to this
// adapter so source-specific numeric values do not leak into the memory core.
const LIMINE_MEMMAP_USABLE: u64 = 0;
const LIMINE_MEMMAP_RESERVED: u64 = 1;
const LIMINE_MEMMAP_ACPI_RECLAIMABLE: u64 = 2;
const LIMINE_MEMMAP_ACPI_NVS: u64 = 3;
const LIMINE_MEMMAP_BAD_MEMORY: u64 = 4;
const LIMINE_MEMMAP_BOOTLOADER_RECLAIMABLE: u64 = 5;
const LIMINE_MEMMAP_EXECUTABLE_AND_MODULES: u64 = 6;
const LIMINE_MEMMAP_FRAMEBUFFER: u64 = 7;
const LIMINE_MEMMAP_RESERVED_MAPPED: u64 = 8;

/// Limine currently describes memory ranges with 4 KiB alignment.
const LIMINE_MEMORY_ALIGNMENT: u64 = 4096;

/// A defensive upper bound for bootloader-provided entries.
pub(crate) const MAX_MEMORY_MAP_ENTRIES: u64 = 1024;

/// The bootloader writes the response pointer into this request before
/// transferring control to the kernel.
///
/// SAFETY: Limine owns the write during boot handoff. The kernel reads the
/// field only after entry and does not create references to this mutable static.
#[used]
#[link_section = ".limine_requests"]
pub static mut MEMORY_MAP_REQUEST: LimineMemmapRequest = LimineMemmapRequest {
    id: MEMMAP_REQUEST_ID,
    revision: 0,
    response: ptr::null_mut(),
};

/// A validated, read-only adapter over Limine's bootloader-owned memory map.
///
/// This type contains only the source-specific pointer and entry count. It
/// does not allocate, copy, reserve, reclaim, or modify any physical memory.
pub struct LimineMemoryMap {
    entries: *mut *mut LimineMemmapEntry,
    entry_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimineMemoryMapError {
    MissingResponse,
    MisalignedResponse,
    EmptyMap,
    UnsupportedRevision,
    TooManyEntries,
    MissingEntriesArray,
    MisalignedEntriesArray,
    NullEntry,
    MisalignedEntry,
    EmptyRegion,
    AddressOverflow,
    UnsortedEntries,
    OverlappingEntries,
    UnalignedReclaimableRegion,
}

impl LimineMemoryMapError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingResponse => "Limine did not provide a memory-map response",
            Self::MisalignedResponse => "memory-map response pointer is misaligned",
            Self::EmptyMap => "memory map contains no entries",
            Self::UnsupportedRevision => "memory-map response revision is not supported",
            Self::TooManyEntries => "memory map exceeds the safety limit",
            Self::MissingEntriesArray => "memory-map entries array is null",
            Self::MisalignedEntriesArray => "memory-map entries array is misaligned",
            Self::NullEntry => "memory map contains a null entry pointer",
            Self::MisalignedEntry => "memory-map entry pointer is misaligned",
            Self::EmptyRegion => "memory map contains a zero-length region",
            Self::AddressOverflow => "memory region address range overflows",
            Self::UnsortedEntries => "memory-map entries are not sorted by base address",
            Self::OverlappingEntries => "memory-map entries overlap",
            Self::UnalignedReclaimableRegion => {
                "usable/reclaimable region is not aligned to Limine's memory granularity"
            }
        }
    }
}

impl LimineMemoryMap {
    /// Acquire and validate the memory-map response populated by Limine.
    ///
    /// # Safety
    /// Must only be called after a successful Limine handoff. Limine-provided
    /// response structures and entry pointers must remain mapped and readable.
    /// ZyrOS must not reclaim or overwrite those structures while this adapter
    /// is in use.
    pub unsafe fn from_handoff() -> Result<Self, LimineMemoryMapError> {
        let response_ptr = unsafe { ptr::addr_of!(MEMORY_MAP_REQUEST.response).read_volatile() };

        if response_ptr.is_null() {
            return Err(LimineMemoryMapError::MissingResponse);
        }

        if !(response_ptr as usize).is_multiple_of(align_of::<LimineMemmapResponse>()) {
            return Err(LimineMemoryMapError::MisalignedResponse);
        }

        if (response_ptr as usize)
            .checked_add(size_of::<LimineMemmapResponse>())
            .is_none()
        {
            return Err(LimineMemoryMapError::AddressOverflow);
        }

        let response = unsafe { response_ptr.read_volatile() };

        if response.revision != 0 {
            return Err(LimineMemoryMapError::UnsupportedRevision);
        }

        if response.entry_count == 0 {
            return Err(LimineMemoryMapError::EmptyMap);
        }

        if response.entry_count > MAX_MEMORY_MAP_ENTRIES {
            return Err(LimineMemoryMapError::TooManyEntries);
        }

        if response.entries.is_null() {
            return Err(LimineMemoryMapError::MissingEntriesArray);
        }

        if !(response.entries as usize).is_multiple_of(align_of::<*mut LimineMemmapEntry>()) {
            return Err(LimineMemoryMapError::MisalignedEntriesArray);
        }

        let entry_count = response.entry_count as usize;
        let entries_size = entry_count
            .checked_mul(size_of::<*mut LimineMemmapEntry>())
            .ok_or(LimineMemoryMapError::AddressOverflow)?;

        if (response.entries as usize)
            .checked_add(entries_size)
            .is_none()
        {
            return Err(LimineMemoryMapError::AddressOverflow);
        }

        let mut previous_base = 0u64;
        let mut previous_end = 0u64;

        for index in 0..entry_count {
            let entry_ptr = unsafe { response.entries.add(index).read_volatile() };

            if entry_ptr.is_null() {
                return Err(LimineMemoryMapError::NullEntry);
            }

            if !(entry_ptr as usize).is_multiple_of(align_of::<LimineMemmapEntry>()) {
                return Err(LimineMemoryMapError::MisalignedEntry);
            }

            if (entry_ptr as usize)
                .checked_add(size_of::<LimineMemmapEntry>())
                .is_none()
            {
                return Err(LimineMemoryMapError::AddressOverflow);
            }

            let entry = unsafe { entry_ptr.read_volatile() };

            if entry.length == 0 {
                return Err(LimineMemoryMapError::EmptyRegion);
            }

            let entry_end = entry
                .base
                .checked_add(entry.length)
                .ok_or(LimineMemoryMapError::AddressOverflow)?;

            if index > 0 && entry.base < previous_base {
                return Err(LimineMemoryMapError::UnsortedEntries);
            }

            if index > 0 && entry.base < previous_end {
                return Err(LimineMemoryMapError::OverlappingEntries);
            }

            if is_reclaimable(entry.kind)
                && (entry.base % LIMINE_MEMORY_ALIGNMENT != 0
                    || entry.length % LIMINE_MEMORY_ALIGNMENT != 0)
            {
                return Err(LimineMemoryMapError::UnalignedReclaimableRegion);
            }

            previous_base = entry.base;
            previous_end = entry_end;
        }

        Ok(Self {
            entries: response.entries,
            entry_count,
        })
    }
}

impl MemoryRegionSource for LimineMemoryMap {
    fn region_count(&self) -> usize {
        self.entry_count
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        if index >= self.entry_count {
            return None;
        }

        // SAFETY: from_handoff validated the array and every entry pointer.
        // Limine-owned memory remains mapped and is not reclaimed in this
        // milestone. The kernel only performs volatile reads.
        let entry_ptr = unsafe { self.entries.add(index).read_volatile() };
        if entry_ptr.is_null() {
            return None;
        }

        let entry = unsafe { entry_ptr.read_volatile() };
        Some(MemoryRegion {
            base: entry.base,
            length: entry.length,
            kind: normalize_kind(entry.kind),
        })
    }
}

fn is_reclaimable(kind: u64) -> bool {
    kind == LIMINE_MEMMAP_USABLE || kind == LIMINE_MEMMAP_BOOTLOADER_RECLAIMABLE
}

fn normalize_kind(kind: u64) -> MemoryRegionKind {
    match kind {
        LIMINE_MEMMAP_USABLE => MemoryRegionKind::Usable,
        LIMINE_MEMMAP_RESERVED => MemoryRegionKind::Reserved,
        LIMINE_MEMMAP_ACPI_RECLAIMABLE => MemoryRegionKind::AcpiReclaimable,
        LIMINE_MEMMAP_ACPI_NVS => MemoryRegionKind::AcpiNvs,
        LIMINE_MEMMAP_BAD_MEMORY => MemoryRegionKind::BadMemory,
        LIMINE_MEMMAP_BOOTLOADER_RECLAIMABLE => MemoryRegionKind::BootloaderReclaimable,
        LIMINE_MEMMAP_EXECUTABLE_AND_MODULES => MemoryRegionKind::ExecutableAndModules,
        LIMINE_MEMMAP_FRAMEBUFFER => MemoryRegionKind::Framebuffer,
        LIMINE_MEMMAP_RESERVED_MAPPED => MemoryRegionKind::ReservedMapped,
        unknown => MemoryRegionKind::Unknown(unknown),
    }
}

// Keep the Rust representations in lockstep with Limine's 64-bit C ABI.
const _: () = assert!(core::mem::size_of::<LimineMemmapRequest>() == 48);
const _: () = assert!(core::mem::size_of::<LimineMemmapResponse>() == 24);
const _: () = assert!(core::mem::size_of::<LimineMemmapEntry>() == 24);

/// Limine Higher Half Direct Map (HHDM) request ID.
const HHDM_REQUEST_ID: [u64; 4] = [
    0xc7b1_dd30_df4c_8b88,
    0x0a82_e883_a194_f07b,
    0x48dc_f1cb_8ad2_b852,
    0x6398_4e95_9a98_244b,
];

#[repr(C)]
#[derive(Clone, Copy)]
struct LimineHhdmResponse {
    revision: u64,
    offset: u64,
}

#[repr(C)]
struct LimineHhdmRequest {
    id: [u64; 4],
    revision: u64,
    response: *mut LimineHhdmResponse,
}

/// The bootloader fills this response during handoff.
///
/// SAFETY: Limine owns the response-pointer write before kernel entry. The
/// kernel reads it only after handoff and does not create references to the
/// mutable request.
#[used]
#[link_section = ".limine_requests"]
static mut HHDM_REQUEST: LimineHhdmRequest = LimineHhdmRequest {
    id: HHDM_REQUEST_ID,
    revision: 0,
    response: ptr::null_mut(),
};

/// Validated HHDM information supplied by the current boot adapter.
///
/// This value carries only the offset. It does not create page tables or
/// promise that arbitrary physical addresses are mapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimineHhdm {
    offset: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimineHhdmError {
    MissingResponse,
    MisalignedResponse,
    AddressOverflow,
    UnsupportedRevision,
    InvalidOffset,
}

impl LimineHhdmError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingResponse => "Limine did not provide an HHDM response",
            Self::MisalignedResponse => "HHDM response pointer is misaligned",
            Self::AddressOverflow => "HHDM response pointer range overflows",
            Self::UnsupportedRevision => "HHDM response revision is not supported",
            Self::InvalidOffset => "HHDM offset is zero or not 4 KiB aligned",
        }
    }
}

impl LimineHhdm {
    /// Read the HHDM offset populated by Limine.
    ///
    /// # Safety
    /// Must only be called after a successful Limine handoff. The response
    /// pointer supplied by Limine must remain mapped and readable.
    pub unsafe fn from_handoff() -> Result<Self, LimineHhdmError> {
        let response_ptr = unsafe { ptr::addr_of!(HHDM_REQUEST.response).read_volatile() };

        if response_ptr.is_null() {
            return Err(LimineHhdmError::MissingResponse);
        }

        if !(response_ptr as usize).is_multiple_of(align_of::<LimineHhdmResponse>()) {
            return Err(LimineHhdmError::MisalignedResponse);
        }

        if (response_ptr as usize)
            .checked_add(size_of::<LimineHhdmResponse>())
            .is_none()
        {
            return Err(LimineHhdmError::AddressOverflow);
        }

        let response = unsafe { response_ptr.read_volatile() };
        if response.revision != 0 {
            return Err(LimineHhdmError::UnsupportedRevision);
        }
        if response.offset == 0 || response.offset % LIMINE_MEMORY_ALIGNMENT != 0 {
            return Err(LimineHhdmError::InvalidOffset);
        }

        Ok(Self {
            offset: response.offset,
        })
    }

    pub const fn offset(self) -> u64 {
        self.offset
    }
}

/// Clear all consumed Limine response pointers after their data has been
/// copied or reduced to ZyrOS-owned scalar values.
///
/// # Safety
/// The Limine handoff must be complete, and the caller must have validated and
/// consumed each required and optional response. The bootloader no longer owns these
/// request fields after transferring control to the kernel.
pub(super) unsafe fn clear_consumed_response_pointers() -> bool {
    unsafe {
        ptr::addr_of_mut!(MEMORY_MAP_REQUEST.response).write_volatile(ptr::null_mut());
        ptr::addr_of_mut!(HHDM_REQUEST.response).write_volatile(ptr::null_mut());
        ptr::addr_of_mut!(RSDP_REQUEST.response).write_volatile(ptr::null_mut());

        framebuffer::clear()
            && ptr::addr_of!(MEMORY_MAP_REQUEST.response)
                .read_volatile()
                .is_null()
            && ptr::addr_of!(HHDM_REQUEST.response)
                .read_volatile()
                .is_null()
            && ptr::addr_of!(RSDP_REQUEST.response)
                .read_volatile()
                .is_null()
    }
}

/// Limine RSDP request ID (base revision 4+ returns an HHDM virtual address).
const RSDP_REQUEST_ID: [u64; 4] = [
    0xc7b1_dd30_df4c_8b88,
    0x0a82_e883_a194_f07b,
    0xc5e7_7b6b_397e_7b43,
    0x2763_7845_accd_cf3c,
];

#[repr(C)]
#[derive(Clone, Copy)]
struct LimineRsdpResponse {
    revision: u64,
    address: *const u8,
}

#[repr(C)]
struct LimineRsdpRequest {
    id: [u64; 4],
    revision: u64,
    response: *mut LimineRsdpResponse,
}

/// Limine fills this response before the kernel entry point is called.
#[used]
#[link_section = ".limine_requests"]
static mut RSDP_REQUEST: LimineRsdpRequest = LimineRsdpRequest {
    id: RSDP_REQUEST_ID,
    revision: 0,
    response: ptr::null_mut(),
};

/// Validated RSDP virtual address returned by Limine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimineRsdp {
    virtual_address: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimineRsdpError {
    MisalignedResponse,
    ResponseAddressOverflow,
    UnsupportedResponseRevision,
    NullRsdpAddress,
}

impl LimineRsdp {
    /// Read the RSDP address supplied by Limine.
    ///
    /// A missing response is represented by `Ok(None)`: ACPI is optional for
    /// the current memory-only boot path, but hardware interrupt setup will
    /// remain unavailable until a validated ACPI snapshot exists.
    ///
    /// # Safety
    /// Must be called after a successful Limine base-revision-4-or-newer
    /// handoff while Limine response memory remains mapped and readable.
    pub unsafe fn from_handoff() -> Result<Option<Self>, LimineRsdpError> {
        let response_ptr = unsafe { ptr::addr_of!(RSDP_REQUEST.response).read_volatile() };
        if response_ptr.is_null() {
            return Ok(None);
        }

        if !(response_ptr as usize).is_multiple_of(align_of::<LimineRsdpResponse>()) {
            return Err(LimineRsdpError::MisalignedResponse);
        }

        if (response_ptr as usize)
            .checked_add(size_of::<LimineRsdpResponse>())
            .is_none()
        {
            return Err(LimineRsdpError::ResponseAddressOverflow);
        }

        let response = unsafe { response_ptr.read_volatile() };
        if response.revision != 0 {
            return Err(LimineRsdpError::UnsupportedResponseRevision);
        }
        if response.address.is_null() {
            return Err(LimineRsdpError::NullRsdpAddress);
        }

        Ok(Some(Self {
            virtual_address: response.address as u64,
        }))
    }

    pub const fn virtual_address(self) -> u64 {
        self.virtual_address
    }
}

const _: () = assert!(core::mem::size_of::<LimineRsdpResponse>() == 16);
const _: () = assert!(core::mem::size_of::<LimineRsdpRequest>() == 48);
