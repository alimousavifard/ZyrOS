// SPDX-License-Identifier: MIT OR Apache-2.0
//! Consume the optional display only while Limine owns the active tables.
use super::{panel::Mode, LimineMemoryMap, MemoryRegionKind, MemoryRegionSource};
use core::{mem::size_of, ptr};

#[repr(C)]
struct Request {
    id: [u64; 4],
    revision: u64,
    response: *const Response,
}

#[repr(C)]
struct Response {
    revision: u64,
    count: u64,
    modes: *const *const Mode,
}

#[used]
#[link_section = ".limine_requests"]
static mut REQUEST: Request = Request {
    id: [
        0xc7b1_dd30_df4c_8b88,
        0x0a82_e883_a194_f07b,
        0x9d58_27dc_d881_dd75,
        0xa314_8604_f6fa_b11b,
    ],
    revision: 0,
    response: ptr::null(),
};

struct Handoff<'a> {
    map: &'a LimineMemoryMap,
    offset: u64,
}

impl Handoff<'_> {
    fn contains(&self, address: u64, bytes: u64, kind: MemoryRegionKind) -> bool {
        // Restrict optional graphics to the canonical four-level HHDM.
        // Never follow a span into the kernel image window.
        if self.offset < 0xffff_8000_0000_0000
            || !address
                .checked_add(bytes)
                .is_some_and(|end| end <= 0xffff_ffff_8000_0000)
        {
            return false;
        }
        let Some(start) = address.checked_sub(self.offset) else {
            return false;
        };
        let Some(end) = start.checked_add(bytes) else {
            return false;
        };
        (0..self.map.region_count()).any(|i| {
            self.map.region_at(i).is_some_and(|r| {
                r.kind == kind
                    && start >= r.base
                    && r.base
                        .checked_add(r.length)
                        .is_some_and(|limit| end <= limit)
            })
        })
    }

    unsafe fn read<T>(&self, p: *const T) -> Option<T> {
        if p.is_null()
            || !p.is_aligned()
            || !self.contains(
                p as u64,
                size_of::<T>() as u64,
                MemoryRegionKind::BootloaderReclaimable,
            )
        {
            return None;
        }
        // SAFETY: caller supplies a Limine ABI type with no invalid bit patterns.
        // The entire aligned span is still in the bootloader's HHDM.
        Some(unsafe { p.read_volatile() })
    }
}

/// # Safety
/// Called once on the BSP before clearing responses or changing CR3/PAT.
/// The validated Limine map and its writable framebuffer mapping must be live.
pub(in crate::boot) unsafe fn show(map: &LimineMemoryMap, offset: u64, acpi: bool) -> Option<()> {
    let handoff = Handoff { map, offset };
    // SAFETY: the request belongs to this kernel. Read only the first pointer
    // and the common descriptor prefix, checking each span before following it.
    let response = unsafe { handoff.read(ptr::addr_of!(REQUEST.response).read_volatile())? };
    if response.count == 0 || response.revision > 2 {
        return None;
    }
    let first = unsafe { handoff.read(response.modes)? };
    let mode = unsafe { handoff.read(first)? };
    if response.revision == 2 {
        // Revision 2 appends upright_rotation after the revision 1 fields.
        let rotation = first.cast::<u64>().wrapping_add(10);
        if unsafe { handoff.read(rotation)? } != 0 {
            return None;
        }
    }
    let panel = mode.validate(|address, bytes| {
        handoff.contains(address, bytes, MemoryRegionKind::Framebuffer)
    })?;
    panel.draw(acpi, |index, color| {
        // SAFETY: Panel clips within the validated 32-bit visible rows, never
        // writing padding. This MMIO address is outside Rust allocations.
        unsafe {
            ptr::without_provenance_mut::<u32>(mode.address as usize + index * 4)
                .write_volatile(color)
        };
    });
    // SAFETY: order write-combined stores before relinquishing this mapping.
    unsafe { core::arch::asm!("sfence", options(nostack, preserves_flags)) };
    Some(())
}

pub(super) unsafe fn clear() -> bool {
    // SAFETY: BSP owns the request after handoff.
    unsafe {
        ptr::addr_of_mut!(REQUEST.response).write_volatile(ptr::null());
        ptr::addr_of!(REQUEST.response).read_volatile().is_null()
    }
}
