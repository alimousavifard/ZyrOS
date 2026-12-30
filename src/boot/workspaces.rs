// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fixed-capacity boot workspaces placed in writable kernel-image BSS.
//!
//! These buffers are acquired once by the bootstrap processor. The ownership
//! bundle makes exclusivity explicit and keeps large metadata off the 64 KiB
//! bootstrap stack.

use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::arch::x86_64::{
    activation::{CriticalMapping, CriticalMappingRole},
    paging_inspect::PageTableFrameRecord,
};
use crate::memory::{
    BuddyFreeBlockSlot, MemoryRegionSource, MemoryReservationSlot, MemoryZonePlan, PhysicalFrame,
    PhysicalFrameAllocator, VirtualAddress,
};

static BOOT_WORKSPACES_ACQUIRED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootWorkspaceAcquireError {
    AlreadyAcquired,
}

impl BootWorkspaceAcquireError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::AlreadyAcquired => "boot workspaces already have an exclusive owner",
        }
    }
}

const MEMORY_RESERVATION_CAPACITY: usize = 8192;
const PMM_FREE_STORAGE_CAPACITY: usize = 640;
const PMM_RESTORED_FREE_STORAGE_CAPACITY: usize = 640;
pub(crate) const PMM_BUDDY_FALLBACK_STORAGE_CAPACITY: usize = 640;
const ACTIVE_PAGE_TABLE_FRAME_CAPACITY: usize = 128;
pub(crate) const CRITICAL_TABLE_FRAME_CAPACITY: usize = 512;

const BUDDY_FREE_BLOCK_STORAGE_CAPACITY: usize = 1_048_576;
const BUDDY_BITMAP_STORAGE_CAPACITY: usize = 16_384;
// A fragmented q35/OVMF map needed 139 plans at 512 MiB. Keep the
// inventory bounded and derive its claim bitmap from the same limit.
const BUDDY_ZONE_PLAN_CAPACITY: usize = 256;
const BUDDY_ZONE_CLAIM_WORD_CAPACITY: usize =
    (BUDDY_ZONE_PLAN_CAPACITY + usize::BITS as usize - 1) / usize::BITS as usize;
pub(crate) const BUDDY_DESCRIPTOR_STORAGE_WORDS: usize = 8_192;
const CRITICAL_MAPPING_CAPACITY: usize = 8_192;

#[repr(C, align(4096))]
struct BuddyDescriptorStorage([MaybeUninit<u64>; BUDDY_DESCRIPTOR_STORAGE_WORDS]);

#[used]
#[link_section = ".bss.zyros_memory_reservations"]
static mut ZYROS_MEMORY_RESERVATION_STORAGE: MaybeUninit<
    [MemoryReservationSlot; MEMORY_RESERVATION_CAPACITY],
> = MaybeUninit::uninit();

#[used]
#[link_section = ".bss.zyros_pmm_free_storage"]
static mut ZYROS_PMM_FREE_STORAGE: [u64; PMM_FREE_STORAGE_CAPACITY] =
    [0; PMM_FREE_STORAGE_CAPACITY];

#[used]
#[link_section = ".bss.zyros_pmm_restored_free_storage"]
static mut ZYROS_PMM_RESTORED_FREE_STORAGE: [u64; PMM_RESTORED_FREE_STORAGE_CAPACITY] =
    [0; PMM_RESTORED_FREE_STORAGE_CAPACITY];

#[used]
#[link_section = ".bss.zyros_pmm_buddy_fallback_storage"]
static mut ZYROS_PMM_BUDDY_FALLBACK_STORAGE: [u64; PMM_BUDDY_FALLBACK_STORAGE_CAPACITY] =
    [0; PMM_BUDDY_FALLBACK_STORAGE_CAPACITY];

#[used]
#[link_section = ".bss.zyros_active_page_table_frames"]
static mut ZYROS_ACTIVE_PAGE_TABLE_FRAME_STORAGE: [PageTableFrameRecord;
    ACTIVE_PAGE_TABLE_FRAME_CAPACITY] =
    [PageTableFrameRecord::EMPTY; ACTIVE_PAGE_TABLE_FRAME_CAPACITY];

const CRITICAL_TABLE_FRAME_TOKEN_STORAGE_BYTES: usize =
    core::mem::size_of::<Option<PhysicalFrame<'static>>>() * CRITICAL_TABLE_FRAME_CAPACITY;
const CRITICAL_TABLE_FRAME_TOKEN_STORAGE_WORDS: usize =
    (CRITICAL_TABLE_FRAME_TOKEN_STORAGE_BYTES + core::mem::size_of::<u64>() - 1)
        / core::mem::size_of::<u64>();

// Raw, aligned BSS backing for allocator-issued frame tokens. The lifetime-
// parameterized Option<PhysicalFrame<'allocator>> view is created only after
// the PMM exists, so no token lifetime is widened to 'static.
#[used]
#[link_section = ".bss.zyros_critical_table_frame_tokens"]
static mut ZYROS_CRITICAL_TABLE_FRAME_TOKEN_STORAGE: [MaybeUninit<u64>;
    CRITICAL_TABLE_FRAME_TOKEN_STORAGE_WORDS] =
    [const { MaybeUninit::uninit() }; CRITICAL_TABLE_FRAME_TOKEN_STORAGE_WORDS];

#[used]
#[link_section = ".bss.zyros_critical_table_frame_active"]
static mut ZYROS_CRITICAL_TABLE_FRAME_ACTIVE_STORAGE: [bool; CRITICAL_TABLE_FRAME_CAPACITY] =
    [false; CRITICAL_TABLE_FRAME_CAPACITY];

const _: () = assert!(
    CRITICAL_TABLE_FRAME_TOKEN_STORAGE_WORDS * core::mem::size_of::<u64>()
        >= CRITICAL_TABLE_FRAME_TOKEN_STORAGE_BYTES
);

// MEM-01: these bounded Buddy capacities cover maps up to 4 GiB
// (1,048,576 frames). Larger maps retain PMM as the active allocator
// until a dynamic metadata arena exists; see ADR-123.
#[used]
#[link_section = ".bss.zyros_buddy_prepared_descriptors"]
static mut ZYROS_BUDDY_PREPARED_DESCRIPTOR_STORAGE: BuddyDescriptorStorage =
    BuddyDescriptorStorage([MaybeUninit::uninit(); BUDDY_DESCRIPTOR_STORAGE_WORDS]);

#[used]
#[link_section = ".bss.zyros_buddy_committed_descriptors"]
static mut ZYROS_BUDDY_COMMITTED_DESCRIPTOR_STORAGE: BuddyDescriptorStorage =
    BuddyDescriptorStorage([MaybeUninit::uninit(); BUDDY_DESCRIPTOR_STORAGE_WORDS]);

#[used]
#[link_section = ".bss.zyros_buddy_zone_plans"]
static mut ZYROS_BUDDY_ZONE_PLAN_STORAGE: [MemoryZonePlan; BUDDY_ZONE_PLAN_CAPACITY] =
    [MemoryZonePlan::EMPTY; BUDDY_ZONE_PLAN_CAPACITY];

#[used]
#[link_section = ".bss.zyros_buddy_zone_claims"]
static mut ZYROS_BUDDY_ZONE_CLAIM_STORAGE: [AtomicUsize; BUDDY_ZONE_CLAIM_WORD_CAPACITY] =
    [const { AtomicUsize::new(0) }; BUDDY_ZONE_CLAIM_WORD_CAPACITY];

#[used]
#[link_section = ".bss.zyros_buddy_free_blocks"]
static mut ZYROS_BUDDY_FREE_BLOCK_STORAGE: [BuddyFreeBlockSlot; BUDDY_FREE_BLOCK_STORAGE_CAPACITY] =
    [BuddyFreeBlockSlot::EMPTY; BUDDY_FREE_BLOCK_STORAGE_CAPACITY];

#[used]
#[link_section = ".bss.zyros_buddy_bitmap"]
static mut ZYROS_BUDDY_BITMAP_STORAGE: [u64; BUDDY_BITMAP_STORAGE_CAPACITY] =
    [0; BUDDY_BITMAP_STORAGE_CAPACITY];

const EMPTY_CRITICAL_MAPPING: CriticalMapping =
    CriticalMapping::new(CriticalMappingRole::KernelCode, VirtualAddress::new(0));

#[used]
#[link_section = ".bss.zyros_critical_mapping_workspace"]
static mut ZYROS_CRITICAL_MAPPING_WORKSPACE: [CriticalMapping; CRITICAL_MAPPING_CAPACITY] =
    [EMPTY_CRITICAL_MAPPING; CRITICAL_MAPPING_CAPACITY];

#[used]
#[link_section = ".bss.zyros_critical_page_workspace"]
static mut ZYROS_CRITICAL_PAGE_WORKSPACE: [u64; CRITICAL_MAPPING_CAPACITY] =
    [0; CRITICAL_MAPPING_CAPACITY];

/// Exclusive view of the fixed boot workspaces.
///
/// # Safety contract
///
/// The bundle must be acquired exactly once on the bootstrap processor. Its
/// non-Copy fields preserve disjoint mutable access to the underlying buffers.
#[must_use]
pub(crate) struct BootWorkspaces {
    pub(crate) reservation_slots: &'static mut [MaybeUninit<MemoryReservationSlot>],
    pub(crate) pmm_free_storage: &'static mut [u64],
    pub(crate) pmm_restored_free_storage: &'static mut [u64],
    pub(crate) pmm_buddy_fallback_storage: &'static mut [u64],
    pub(crate) active_page_table_frames: &'static mut [PageTableFrameRecord],
    pub(crate) critical_table_frame_storage: &'static mut [MaybeUninit<u64>],
    pub(crate) critical_table_frame_active: &'static mut [bool],
    pub(crate) buddy_zone_plans: &'static mut [MemoryZonePlan],
    pub(crate) buddy_zone_claim_words: &'static mut [AtomicUsize],
    pub(crate) buddy_free_blocks: &'static mut [BuddyFreeBlockSlot],
    pub(crate) buddy_bitmap: &'static mut [u64],
    pub(crate) buddy_prepared_descriptors: &'static mut [MaybeUninit<u64>],
    pub(crate) buddy_committed_descriptors: &'static mut [MaybeUninit<u64>],
    pub(crate) critical_mappings: &'static mut [CriticalMapping],
    pub(crate) critical_pages: &'static mut [u64],
}

impl BootWorkspaces {
    /// Initialize the raw BSS buffer as allocator-issued frame-token slots.
    ///
    /// The allocator parameter binds the token lifetime to the active PMM. The
    /// returned slice borrows only the fixed static backing storage; it does not
    /// extend the lifetime of any token or retain a reference to the allocator.
    pub(crate) fn initialize_critical_table_frame_storage<'slots, 'allocator, S>(
        storage: &'slots mut [MaybeUninit<u64>],
        _allocator: &PhysicalFrameAllocator<'allocator, S>,
    ) -> &'slots mut [Option<PhysicalFrame<'allocator>>]
    where
        S: MemoryRegionSource,
        'allocator: 'slots,
    {
        let pointer = storage
            .as_mut_ptr()
            .cast::<Option<PhysicalFrame<'allocator>>>();

        for index in 0..CRITICAL_TABLE_FRAME_CAPACITY {
            // SAFETY: the BSS storage is aligned to u64, its compile-time size
            // covers this exact number of Option<PhysicalFrame> slots, and each
            // slot is initialized before it is exposed through the returned slice.
            unsafe { pointer.add(index).write(None) };
        }

        // SAFETY: all elements are initialized above; the storage is exclusively
        // borrowed from the one-shot BootWorkspaces lease and is sufficiently
        // large and aligned for CRITICAL_TABLE_FRAME_CAPACITY token slots.
        unsafe { core::slice::from_raw_parts_mut(pointer, CRITICAL_TABLE_FRAME_CAPACITY) }
    }

    /// Acquire every workspace as one exclusive ownership bundle.
    ///
    /// An atomic one-shot gate makes duplicate or concurrent acquisition fail
    /// before any mutable slice is formed.
    pub(crate) fn acquire() -> Result<Self, BootWorkspaceAcquireError> {
        if BOOT_WORKSPACES_ACQUIRED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(BootWorkspaceAcquireError::AlreadyAcquired);
        }

        // SAFETY: the one-shot atomic gate has granted this caller exclusive
        // ownership. Each pointer addresses the first element of a static
        // array with its fixed capacity, and no other code forms mutable views.
        let workspaces = unsafe {
            Self {
                reservation_slots: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_MEMORY_RESERVATION_STORAGE)
                        .cast::<MaybeUninit<MemoryReservationSlot>>(),
                    MEMORY_RESERVATION_CAPACITY,
                ),
                pmm_free_storage: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_PMM_FREE_STORAGE).cast::<u64>(),
                    PMM_FREE_STORAGE_CAPACITY,
                ),
                pmm_restored_free_storage: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_PMM_RESTORED_FREE_STORAGE).cast::<u64>(),
                    PMM_RESTORED_FREE_STORAGE_CAPACITY,
                ),
                pmm_buddy_fallback_storage: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_PMM_BUDDY_FALLBACK_STORAGE).cast::<u64>(),
                    PMM_BUDDY_FALLBACK_STORAGE_CAPACITY,
                ),
                active_page_table_frames: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_ACTIVE_PAGE_TABLE_FRAME_STORAGE)
                        .cast::<PageTableFrameRecord>(),
                    ACTIVE_PAGE_TABLE_FRAME_CAPACITY,
                ),
                critical_table_frame_storage: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_CRITICAL_TABLE_FRAME_TOKEN_STORAGE)
                        .cast::<MaybeUninit<u64>>(),
                    CRITICAL_TABLE_FRAME_TOKEN_STORAGE_WORDS,
                ),
                critical_table_frame_active: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_CRITICAL_TABLE_FRAME_ACTIVE_STORAGE)
                        .cast::<bool>(),
                    CRITICAL_TABLE_FRAME_CAPACITY,
                ),
                buddy_zone_plans: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_BUDDY_ZONE_PLAN_STORAGE).cast::<MemoryZonePlan>(),
                    BUDDY_ZONE_PLAN_CAPACITY,
                ),
                buddy_zone_claim_words: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_BUDDY_ZONE_CLAIM_STORAGE).cast::<AtomicUsize>(),
                    BUDDY_ZONE_CLAIM_WORD_CAPACITY,
                ),
                buddy_free_blocks: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_BUDDY_FREE_BLOCK_STORAGE)
                        .cast::<BuddyFreeBlockSlot>(),
                    BUDDY_FREE_BLOCK_STORAGE_CAPACITY,
                ),
                buddy_bitmap: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_BUDDY_BITMAP_STORAGE).cast::<u64>(),
                    BUDDY_BITMAP_STORAGE_CAPACITY,
                ),
                buddy_prepared_descriptors: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_BUDDY_PREPARED_DESCRIPTOR_STORAGE)
                        .cast::<MaybeUninit<u64>>(),
                    BUDDY_DESCRIPTOR_STORAGE_WORDS,
                ),
                buddy_committed_descriptors: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_BUDDY_COMMITTED_DESCRIPTOR_STORAGE)
                        .cast::<MaybeUninit<u64>>(),
                    BUDDY_DESCRIPTOR_STORAGE_WORDS,
                ),
                critical_mappings: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_CRITICAL_MAPPING_WORKSPACE)
                        .cast::<CriticalMapping>(),
                    CRITICAL_MAPPING_CAPACITY,
                ),
                critical_pages: exclusive_static_slice(
                    core::ptr::addr_of_mut!(ZYROS_CRITICAL_PAGE_WORKSPACE).cast::<u64>(),
                    CRITICAL_MAPPING_CAPACITY,
                ),
            }
        };
        Ok(workspaces)
    }
}

/// Create a mutable view over a fixed static buffer.
///
/// # Safety
///
/// `pointer` must address `length` consecutive valid elements, and the
/// returned lifetime must be the sole mutable borrow of that storage.
unsafe fn exclusive_static_slice<T>(pointer: *mut T, length: usize) -> &'static mut [T] {
    // SAFETY: delegated to the caller.
    unsafe { core::slice::from_raw_parts_mut(pointer, length) }
}
