//! Minimal Limine protocol definitions used by the early kernel.
//!
//! Keep this module small and limited to the features ZyrOS currently needs.

use core::ptr;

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

/// Limine memory-map entry types.
pub const MEMMAP_USABLE: u64 = 0;
pub const MEMMAP_RESERVED: u64 = 1;
pub const MEMMAP_ACPI_RECLAIMABLE: u64 = 2;
pub const MEMMAP_ACPI_NVS: u64 = 3;
pub const MEMMAP_BAD_MEMORY: u64 = 4;
pub const MEMMAP_BOOTLOADER_RECLAIMABLE: u64 = 5;
pub const MEMMAP_EXECUTABLE_AND_MODULES: u64 = 6;
pub const MEMMAP_FRAMEBUFFER: u64 = 7;
pub const MEMMAP_RESERVED_MAPPED: u64 = 8;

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

/// Read the response pointer populated by Limine.
///
/// # Safety
/// Must only be called after a successful Limine handoff. The returned pointer
/// is owned by the bootloader and must remain mapped while it is being read.
pub unsafe fn memory_map_response() -> *mut LimineMemmapResponse {
    ptr::addr_of!(MEMORY_MAP_REQUEST.response).read_volatile()
}


// Keep the Rust representations in lockstep with Limine's 64-bit C ABI.
const _: () = assert!(core::mem::size_of::<LimineMemmapRequest>() == 48);
const _: () = assert!(core::mem::size_of::<LimineMemmapResponse>() == 24);
const _: () = assert!(core::mem::size_of::<LimineMemmapEntry>() == 24);
