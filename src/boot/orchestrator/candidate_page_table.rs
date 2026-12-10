// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fixed-workspace initialization for the detached candidate page-table hierarchy.
//!
//! This phase acquires the bounded table-frame pool from the active PMM and
//! constructs an inactive `DetachedPageTable`. It does not build mappings,
//! change permissions, activate CR3, or perform TLB operations.

use core::mem::MaybeUninit;

use crate::arch::x86_64::direct_map::DirectMapView;
use crate::arch::x86_64::paging_build::{DetachedPageTable, PageTableBuildError};
use crate::boot::allocator::allocate_frame_or_halt;
use crate::boot::workspaces::BootWorkspaces;
use crate::memory::{MemoryRegionSource, PhysicalFrameAllocator};

/// Initialize the bounded candidate table-frame pool and its detached root.
///
/// A 2 MiB HHDM leaf needs one Page Directory table per GiB of physical span.
/// The existing 512-frame BSS workspace remains the fixed upper bound; every
/// frame is issued by the original PMM and retained by the returned hierarchy.
///
/// # Safety
/// `direct_map` must describe the still-active HHDM and remain valid for the
/// returned table's lifetime. Every frame issued by `allocator` must be an
/// exclusive 4 KiB frame in that same validated physical-memory domain and
/// must remain reachable through `direct_map` for the lifetime of the table.
/// `table_frame_storage` and `table_frame_active` must be the matching,
/// correctly sized and aligned one-shot BSS workspaces acquired by
/// `BootWorkspaces::acquire`; storage must cover
/// `CRITICAL_TABLE_FRAME_CAPACITY` token slots and the activity bitmap must
/// have the same capacity. The caller must retain the allocator/domain and
/// must not create another alias or release any frame retained by the table.
#[inline(never)]
pub(super) unsafe fn initialize<'view, 'slots, 'allocator, S>(
    direct_map: &'view DirectMapView,
    allocator: &mut PhysicalFrameAllocator<'allocator, S>,
    table_frame_storage: &'slots mut [MaybeUninit<u64>],
    table_frame_active: &'slots mut [bool],
    levels: u8,
    physical_address_bits: u8,
) -> Result<DetachedPageTable<'view, 'slots, 'allocator>, PageTableBuildError>
where
    S: MemoryRegionSource,
    'allocator: 'slots,
{
    let table_frames =
        BootWorkspaces::initialize_critical_table_frame_storage(table_frame_storage, allocator);
    table_frame_active.fill(false);

    for slot in table_frames.iter_mut() {
        *slot = Some(allocate_frame_or_halt(
            allocator,
            "Complete kernel address-space page-table frame allocation",
            "[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n",
        ));
    }

    // SAFETY: the function's caller upholds the active-HHDM and exclusive
    // allocator-domain requirements documented above. The workspace helper
    // initialized every Option slot, and the PMM issued each retained token.
    unsafe {
        DetachedPageTable::new(
            direct_map,
            table_frames,
            table_frame_active,
            levels,
            physical_address_bits,
        )
    }
}
