// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fixed-capacity binary buddy allocation for one contiguous physical-memory zone.
//!
//! This is an additive allocator primitive. It does not replace
//! `PhysicalFrameAllocator` in the boot path. The caller supplies both the
//! free-block metadata and allocation bitmap; the module performs no heap
//! allocation and never dereferences physical addresses.
//!
//! One allocator instance manages one power-of-two-sized, naturally aligned
//! zone. Free-block lookup uses bounded linear scans over caller-owned slots;
//! this favors simple, auditable metadata over asymptotic performance. Split
//! and merge planning uses bounded stack scratch sized for the maximum order.
//! A future zone manager can decompose arbitrary usable memory-map ranges into
//! aligned power-of-two zones and compose multiple instances.

use core::marker::PhantomData;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::frame::FrameSize;

static NEXT_BUDDY_ALLOCATOR_ID: AtomicUsize = AtomicUsize::new(1);

fn next_allocator_id() -> Option<usize> {
    NEXT_BUDDY_ALLOCATOR_ID
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FreeBlock {
    start_frame: u64,
    order: u8,
}

/// Caller-owned slot used by [`BuddyAllocator`] for free-block metadata.
///
/// Initialize every unused slot with [`BuddyFreeBlockSlot::EMPTY`]. The
/// explicit occupancy flag avoids the larger `Option<FreeBlock>` layout while
/// keeping the start frame and order fields private to the allocator.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuddyFreeBlockSlot {
    start_frame: u64,
    order: u8,
    occupied: bool,
}

impl BuddyFreeBlockSlot {
    pub const EMPTY: Self = Self {
        start_frame: 0,
        order: 0,
        occupied: false,
    };

    fn block(&self) -> Option<FreeBlock> {
        if !self.occupied {
            return None;
        }
        Some(FreeBlock {
            start_frame: self.start_frame,
            order: self.order,
        })
    }

    fn is_empty(&self) -> bool {
        !self.occupied
    }

    fn set_block(&mut self, block: Option<FreeBlock>) {
        match block {
            Some(block) => {
                self.start_frame = block.start_frame;
                self.order = block.order;
                self.occupied = true;
            }
            None => {
                self.start_frame = 0;
                self.order = 0;
                self.occupied = false;
            }
        }
    }
}

const _: () = assert!(core::mem::size_of::<BuddyFreeBlockSlot>() == 16);

/// Errors detected while constructing or using a buddy allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuddyAllocatorError {
    InvalidBaseAddress,
    InvalidFrameCount,
    FrameSizeMismatch,
    RegionSizeOverflow,
    RegionEndOverflow,
    MisalignedRegion,
    BitmapTooSmall,
    FreeListTooSmall,
    AllocatorIdExhausted,
    InvalidOrder,
    MetadataFull,
    CorruptMetadata,
    AllocationFromDifferentAllocator,
    AllocationNotActive,
}

impl BuddyAllocatorError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidBaseAddress => "buddy zone base address must be non-zero",
            Self::InvalidFrameCount => "buddy zone frame count must be a non-zero power of two",
            Self::FrameSizeMismatch => "buddy frame size differs from the originating zone plan",
            Self::RegionSizeOverflow => "buddy zone byte length overflows",
            Self::RegionEndOverflow => "buddy zone end address overflows",
            Self::MisalignedRegion => "buddy zone base is not aligned to its full size",
            Self::BitmapTooSmall => "buddy allocation bitmap does not cover every frame",
            Self::FreeListTooSmall => "buddy free-block workspace must contain at least one slot",
            Self::AllocatorIdExhausted => "buddy allocator identity space is exhausted",
            Self::InvalidOrder => "requested buddy order is outside the zone limits",
            Self::MetadataFull => "buddy free-block metadata workspace is exhausted",
            Self::CorruptMetadata => "buddy free-block metadata and allocation bitmap disagree",
            Self::AllocationFromDifferentAllocator => {
                "buddy allocation belongs to another allocator"
            }
            Self::AllocationNotActive => "buddy allocation is not marked as allocated",
        }
    }
}

/// One allocated power-of-two block returned by a buddy allocator.
///
/// The token is move-only. Its physical range is metadata only: the token does
/// not map, clear, or dereference the referenced memory. The lifetime is tied
/// to the caller-owned metadata workspaces used by the allocator.
#[must_use = "a buddy block remains allocated until returned to its allocator"]
#[derive(Debug, PartialEq, Eq)]
pub struct BuddyAllocation<'a> {
    physical_start: u64,
    start_frame: u64,
    order: u8,
    frame_size_bytes: u64,
    allocator_id: usize,
    _workspace_lifetime: PhantomData<&'a ()>,
}

impl BuddyAllocation<'_> {
    pub const fn physical_start(&self) -> u64 {
        self.physical_start
    }

    pub const fn start_frame(&self) -> u64 {
        self.start_frame
    }

    pub const fn order(&self) -> u8 {
        self.order
    }

    /// Exact minimum frame size of the allocator that issued this token.
    pub const fn frame_size_bytes(&self) -> u64 {
        self.frame_size_bytes
    }

    pub const fn frame_count(&self) -> u64 {
        1u64 << self.order
    }
}

/// A failed release returns the original block token so the caller can retry.
#[must_use = "retain the buddy allocation token when release fails"]
#[derive(Debug)]
pub struct BuddyFreeError<'a> {
    reason: BuddyAllocatorError,
    allocation: BuddyAllocation<'a>,
}

impl<'a> BuddyFreeError<'a> {
    pub const fn reason(&self) -> BuddyAllocatorError {
        self.reason
    }

    pub fn into_allocation(self) -> BuddyAllocation<'a> {
        self.allocation
    }
}

/// Invalid shape supplied while building DMA allocation constraints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaConstraintError {
    InvalidAlignment,
    InvalidBoundary,
    InvalidAddressLimit,
    InvalidMaximumAllocationBytes,
}

impl DmaConstraintError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidAlignment => "DMA alignment must be a non-zero power of two",
            Self::InvalidBoundary => "DMA boundary must be a non-zero power of two",
            Self::InvalidAddressLimit => "DMA exclusive address limit must be non-zero",
            Self::InvalidMaximumAllocationBytes => "DMA maximum allocation size must be non-zero",
        }
    }
}

/// Physical constraints for one contiguous buddy allocation intended for DMA.
///
/// These constraints cover only the physical range returned by the allocator:
/// start-address alignment, an exclusive physical-address ceiling, a
/// non-crossing power-of-two boundary, and a maximum contiguous allocation
/// size. They do not establish cache coherency, IOMMU translation, bus-address
/// translation, device ownership, pinning, or scatter/gather semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaAllocationConstraints {
    max_address_exclusive: Option<u64>,
    alignment_bytes: u64,
    boundary_bytes: Option<u64>,
    max_allocation_bytes: Option<u64>,
}

impl DmaAllocationConstraints {
    /// Create unconstrained requirements. Buddy blocks are still naturally
    /// aligned to their own size by the allocator's zone geometry.
    pub const fn new() -> Self {
        Self {
            max_address_exclusive: None,
            alignment_bytes: 1,
            boundary_bytes: None,
            max_allocation_bytes: None,
        }
    }

    /// Require the physical start address to be aligned to `alignment_bytes`.
    /// The alignment must be a non-zero power of two.
    pub fn with_alignment_bytes(
        mut self,
        alignment_bytes: u64,
    ) -> Result<Self, DmaConstraintError> {
        if alignment_bytes == 0 || !alignment_bytes.is_power_of_two() {
            return Err(DmaConstraintError::InvalidAlignment);
        }
        self.alignment_bytes = alignment_bytes;
        Ok(self)
    }

    /// Require the complete allocation to fit below this exclusive physical
    /// address. An allocation ending exactly at the limit is accepted.
    pub fn with_max_address_exclusive(
        mut self,
        max_address_exclusive: u64,
    ) -> Result<Self, DmaConstraintError> {
        if max_address_exclusive == 0 {
            return Err(DmaConstraintError::InvalidAddressLimit);
        }
        self.max_address_exclusive = Some(max_address_exclusive);
        Ok(self)
    }

    /// Require the allocation not to cross a boundary of this size.
    /// Boundary sizes must be non-zero powers of two. A request larger than
    /// the boundary simply cannot be satisfied.
    pub fn with_boundary_bytes(mut self, boundary_bytes: u64) -> Result<Self, DmaConstraintError> {
        if boundary_bytes == 0 || !boundary_bytes.is_power_of_two() {
            return Err(DmaConstraintError::InvalidBoundary);
        }
        self.boundary_bytes = Some(boundary_bytes);
        Ok(self)
    }

    /// Set the largest permitted contiguous allocation size in bytes.
    /// The limit may be any non-zero value; it need not be a power of two.
    pub fn with_max_allocation_bytes(
        mut self,
        max_allocation_bytes: u64,
    ) -> Result<Self, DmaConstraintError> {
        if max_allocation_bytes == 0 {
            return Err(DmaConstraintError::InvalidMaximumAllocationBytes);
        }
        self.max_allocation_bytes = Some(max_allocation_bytes);
        Ok(self)
    }

    pub const fn max_address_exclusive(self) -> Option<u64> {
        self.max_address_exclusive
    }

    pub const fn alignment_bytes(self) -> u64 {
        self.alignment_bytes
    }

    pub const fn boundary_bytes(self) -> Option<u64> {
        self.boundary_bytes
    }

    pub const fn max_allocation_bytes(self) -> Option<u64> {
        self.max_allocation_bytes
    }

    pub(crate) fn permits(
        self,
        physical_start: u64,
        allocation_end_exclusive: u64,
        allocation_bytes: u64,
    ) -> bool {
        if !physical_start.is_multiple_of(self.alignment_bytes) {
            return false;
        }
        if self
            .max_address_exclusive
            .is_some_and(|limit| allocation_end_exclusive > limit)
        {
            return false;
        }
        if self
            .max_allocation_bytes
            .is_some_and(|maximum| allocation_bytes > maximum)
        {
            return false;
        }
        if let Some(boundary) = self.boundary_bytes {
            if allocation_bytes > boundary {
                return false;
            }
            let offset = physical_start % boundary;
            if offset > boundary - allocation_bytes {
                return false;
            }
        }
        true
    }
}

impl Default for DmaAllocationConstraints {
    fn default() -> Self {
        Self::new()
    }
}

fn buddy_free_error<'a>(
    reason: BuddyAllocatorError,
    allocation: BuddyAllocation<'a>,
) -> BuddyFreeError<'a> {
    BuddyFreeError { reason, allocation }
}

/// Allocation-free binary buddy allocator for one contiguous memory zone.
///
/// `frame_count` must be a power of two. The zone base must be aligned to the
/// complete zone byte length so every block produced by splitting is naturally
/// aligned in physical address space. `free_blocks` stores free-list nodes;
/// `allocation_bitmap` records allocated minimum-size frames. The allocator
/// reserves one free-block metadata slot for every live allocation token, so
/// all outstanding blocks can be returned even when no buddy coalescing is
/// possible.
///
/// # Safety
/// The caller must ensure that this allocator is the sole allocator for the
/// physical range `[base_address, base_address + frame_count * frame_size)` for
/// as long as it is used. It must not overlap a live `PhysicalFrameAllocator`,
/// another `BuddyAllocator`, a device range, or any other physical-memory
/// owner. This type only manages metadata and never accesses the physical
/// range itself.
pub struct BuddyAllocator<'a> {
    base_address: u64,
    frame_size: FrameSize,
    frame_count: u64,
    max_order: u8,
    allocator_id: usize,
    free_blocks: &'a mut [BuddyFreeBlockSlot],
    allocation_bitmap: &'a mut [u64],
    allocated_frames: u64,
    allocated_blocks: u64,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    runtime_telemetry: BuddyRuntimeTelemetry,
}

/// Read-only result of validating one Buddy allocator's internal accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuddyAccounting {
    total_frames: u64,
    allocated_frames: u64,
    free_frames: u64,
    allocated_blocks: u64,
    free_block_count: usize,
    free_metadata_slots: usize,
    largest_free_order: Option<u8>,
}

impl BuddyAccounting {
    pub const fn total_frames(self) -> u64 {
        self.total_frames
    }

    pub const fn allocated_frames(self) -> u64 {
        self.allocated_frames
    }

    pub const fn free_frames(self) -> u64 {
        self.free_frames
    }

    pub const fn allocated_blocks(self) -> u64 {
        self.allocated_blocks
    }

    pub const fn free_block_count(self) -> usize {
        self.free_block_count
    }

    pub const fn free_metadata_slots(self) -> usize {
        self.free_metadata_slots
    }

    pub const fn largest_free_order(self) -> Option<u8> {
        self.largest_free_order
    }

    pub const fn is_quiescent(self) -> bool {
        self.allocated_frames == 0
    }
}

/// Invariant failures found by the read-only Buddy metadata audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuddyAuditError {
    InvalidGeometry,
    BitmapTooSmall,
    BitmapPaddingBitsSet,
    FreeBlockOrderOutOfRange {
        index: usize,
    },
    FreeBlockMisaligned {
        index: usize,
    },
    FreeBlockOutOfRange {
        index: usize,
    },
    FreeBlockOverlapsAllocation {
        index: usize,
    },
    FreeBlocksOverlap {
        first_index: usize,
        second_index: usize,
    },
    AllocatedFrameCountMismatch {
        recorded: u64,
        observed: u64,
    },
    FreeFrameCountMismatch {
        expected: u64,
        observed: u64,
    },
    AllocatedBlockCountMismatch,
    MetadataReserveInsufficient,
    AccountingOverflow,
}

impl BuddyAuditError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidGeometry => "Buddy allocator geometry is invalid",
            Self::BitmapTooSmall => "Buddy allocation bitmap is too small",
            Self::BitmapPaddingBitsSet => "Buddy allocation bitmap has bits outside the zone",
            Self::FreeBlockOrderOutOfRange { .. } => {
                "Buddy free block order exceeds the zone maximum"
            }
            Self::FreeBlockMisaligned { .. } => "Buddy free block is not aligned to its order",
            Self::FreeBlockOutOfRange { .. } => "Buddy free block extends beyond its zone",
            Self::FreeBlockOverlapsAllocation { .. } => {
                "Buddy free block overlaps an allocated bitmap bit"
            }
            Self::FreeBlocksOverlap { .. } => "Buddy free blocks overlap one another",
            Self::AllocatedFrameCountMismatch { .. } => {
                "Buddy allocated-frame counter differs from its bitmap"
            }
            Self::FreeFrameCountMismatch { .. } => {
                "Buddy free-block inventory differs from unallocated frames"
            }
            Self::AllocatedBlockCountMismatch => "Buddy allocated-block counter is inconsistent",
            Self::MetadataReserveInsufficient => {
                "Buddy metadata does not reserve a return slot for every live allocation"
            }
            Self::AccountingOverflow => "Buddy audit accounting arithmetic overflowed",
        }
    }
}

impl<'a> BuddyAllocator<'a> {
    /// Construct a buddy allocator over one exclusively owned power-of-two zone.
    ///
    /// Both workspaces are initialized by this function. The bitmap requires
    /// `ceil(frame_count / 64)` words. The free-block workspace requires at
    /// least one slot; return capacity is reserved per live allocation token.
    ///
    /// # Safety
    /// The caller must uphold the exclusive physical-range ownership contract
    /// documented on [`BuddyAllocator`]. The range must remain reserved for
    /// this allocator until every returned allocation token has been released.
    pub unsafe fn new(
        base_address: u64,
        frame_size: FrameSize,
        frame_count: u64,
        free_blocks: &'a mut [BuddyFreeBlockSlot],
        allocation_bitmap: &'a mut [u64],
    ) -> Result<Self, BuddyAllocatorError> {
        if base_address == 0 {
            return Err(BuddyAllocatorError::InvalidBaseAddress);
        }
        if frame_count == 0 || !frame_count.is_power_of_two() {
            return Err(BuddyAllocatorError::InvalidFrameCount);
        }
        if free_blocks.is_empty() {
            return Err(BuddyAllocatorError::FreeListTooSmall);
        }

        let zone_bytes = frame_size
            .bytes()
            .checked_mul(frame_count)
            .ok_or(BuddyAllocatorError::RegionSizeOverflow)?;
        base_address
            .checked_add(zone_bytes)
            .ok_or(BuddyAllocatorError::RegionEndOverflow)?;
        if !base_address.is_multiple_of(zone_bytes) {
            return Err(BuddyAllocatorError::MisalignedRegion);
        }

        let bitmap_words_u64 = frame_count
            .checked_add(63)
            .ok_or(BuddyAllocatorError::BitmapTooSmall)?
            / 64;
        let bitmap_words =
            usize::try_from(bitmap_words_u64).map_err(|_| BuddyAllocatorError::BitmapTooSmall)?;
        if allocation_bitmap.len() < bitmap_words {
            return Err(BuddyAllocatorError::BitmapTooSmall);
        }

        let allocator_id = next_allocator_id().ok_or(BuddyAllocatorError::AllocatorIdExhausted)?;
        for slot in free_blocks.iter_mut() {
            slot.set_block(None);
        }
        allocation_bitmap.fill(0);
        free_blocks[0].set_block(Some(FreeBlock {
            start_frame: 0,
            order: frame_count.trailing_zeros() as u8,
        }));

        Ok(Self {
            base_address,
            frame_size,
            frame_count,
            max_order: frame_count.trailing_zeros() as u8,
            allocator_id,
            free_blocks,
            allocation_bitmap,
            allocated_frames: 0,
            allocated_blocks: 0,
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            runtime_telemetry: BuddyRuntimeTelemetry {
                current_allocated_frames: 0,
                current_allocated_blocks: 0,
                current_free_block_slots_occupied: 1,
                peak_allocated_frames: 0,
                peak_allocated_blocks: 0,
                peak_free_block_slots_occupied: 1,
                successful_allocations: 0,
                successful_releases: 0,
                valid: true,
            },
        })
    }

    /// Allocate the smallest available block whose order is at least `order`.
    ///
    /// This is the unconstrained form of [`Self::allocate_with_dma_constraints`].
    pub fn allocate(
        &mut self,
        order: u8,
    ) -> Result<Option<BuddyAllocation<'a>>, BuddyAllocatorError> {
        self.allocate_with_dma_constraints(order, DmaAllocationConstraints::new())
    }

    /// Allocate a block satisfying the supplied physical DMA constraints.
    ///
    /// The allocation is always one contiguous power-of-two buddy block. The
    /// selected free block's leftmost child is considered: because all buddy
    /// blocks are naturally aligned to their own power-of-two size and the
    /// zone base is aligned to the complete zone size, a larger power-of-two
    /// alignment cannot be satisfied by a different child hidden inside a
    /// smaller free block. The manager scans other free blocks and zones for
    /// an eligible candidate instead.
    ///
    /// A boundary must be a power of two. When the requested block is no
    /// larger than that boundary, the buddy geometry naturally aligns every
    /// candidate to a divisor of the boundary; the explicit range check below
    /// remains as a defensive validation.
    pub fn allocate_with_dma_constraints(
        &mut self,
        order: u8,
        constraints: DmaAllocationConstraints,
    ) -> Result<Option<BuddyAllocation<'a>>, BuddyAllocatorError> {
        let Some((selected_index, selected)) =
            self.best_candidate_with_dma_constraints(order, constraints)?
        else {
            return Ok(None);
        };

        let selected_order = selected.order;
        if selected_order > self.max_order {
            return Err(BuddyAllocatorError::CorruptMetadata);
        }
        let selected_frame_count = 1u64
            .checked_shl(selected_order as u32)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        let selected_end = selected
            .start_frame
            .checked_add(selected_frame_count)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        if selected.start_frame % selected_frame_count != 0
            || selected_end > self.frame_count
            || !self.bitmap_range_is_clear(selected.start_frame, selected_frame_count)
        {
            return Err(BuddyAllocatorError::CorruptMetadata);
        }

        let occupied = self
            .free_blocks
            .iter()
            .filter(|slot| !slot.is_empty())
            .count();
        let split_count = (selected_order - order) as usize;
        let empty_slots = self.free_blocks.len() - occupied;
        let required_empty_slots = (split_count as u64)
            .checked_add(self.allocated_blocks)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        if required_empty_slots > empty_slots as u64 {
            return Err(BuddyAllocatorError::MetadataFull);
        }

        let allocated_frame_count = 1u64
            .checked_shl(order as u32)
            .ok_or(BuddyAllocatorError::InvalidOrder)?;
        let allocated_end = selected
            .start_frame
            .checked_add(allocated_frame_count)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        if allocated_end > self.frame_count
            || !self.bitmap_range_is_clear(selected.start_frame, allocated_frame_count)
        {
            return Err(BuddyAllocatorError::CorruptMetadata);
        }
        let next_allocated_frames = self
            .allocated_frames
            .checked_add(allocated_frame_count)
            .filter(|count| *count <= self.frame_count)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        let next_allocated_blocks = self
            .allocated_blocks
            .checked_add(1)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        let physical_offset = selected
            .start_frame
            .checked_mul(self.frame_size.bytes())
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        let physical_start = self
            .base_address
            .checked_add(physical_offset)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;

        // Precompute every right-hand split block and its metadata slot before
        // changing the free lists. The return-capacity invariant guarantees
        // that this bounded plan can be committed without a later failure.
        let mut split_slots = [usize::MAX; 64];
        let mut split_starts = [0u64; 64];
        if split_count > 0 {
            split_slots[0] = selected_index;
            let mut next_slot = 1usize;
            for (index, slot) in self.free_blocks.iter().enumerate() {
                if slot.is_empty() && next_slot < split_count {
                    split_slots[next_slot] = index;
                    next_slot += 1;
                }
            }
            if next_slot != split_count {
                return Err(BuddyAllocatorError::MetadataFull);
            }

            let mut split_order = selected_order;
            for split_index in 0..split_count {
                split_order -= 1;
                split_starts[split_index] = selected
                    .start_frame
                    .checked_add(1u64 << split_order)
                    .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            }
        }

        self.free_blocks[selected_index].set_block(None);
        for split_index in 0..split_count {
            self.free_blocks[split_slots[split_index]].set_block(Some(FreeBlock {
                start_frame: split_starts[split_index],
                order: selected_order - (split_index as u8) - 1,
            }));
        }

        self.set_bitmap_range(selected.start_frame, allocated_frame_count, true);
        self.allocated_frames = next_allocated_frames;
        self.allocated_blocks = next_allocated_blocks;
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        self.runtime_telemetry.record_allocation(
            self.allocated_frames,
            self.allocated_blocks,
            occupied - 1 + split_count,
        );

        Ok(Some(BuddyAllocation {
            physical_start,
            start_frame: selected.start_frame,
            order,
            frame_size_bytes: self.frame_size.bytes(),
            allocator_id: self.allocator_id,
            _workspace_lifetime: PhantomData,
        }))
    }

    /// Reserve exactly the frame at `physical_start` (order 0),
    /// splitting the containing free block. GATE-01 uses this to
    /// exclude live page-table frames from Buddy allocation. The
    /// returned token must be retained by the named owner; freeing
    /// it would make the frame allocatable again.
    #[inline(never)]
    pub fn reserve_exact(
        &mut self,
        physical_start: u64,
    ) -> Result<Option<BuddyAllocation<'a>>, BuddyAllocatorError> {
        let size = self.frame_size.bytes();
        if physical_start < self.base_address || !physical_start.is_multiple_of(size) {
            return Ok(None);
        }
        let frame = (physical_start - self.base_address) / size;
        if frame >= self.frame_count {
            return Ok(None);
        }
        if !self.bitmap_range_is_clear(frame, 1) {
            return Err(BuddyAllocatorError::CorruptMetadata);
        }
        let mut selected: Option<(usize, FreeBlock)> = None;
        for (index, slot) in self.free_blocks.iter().enumerate() {
            if let Some(block) = slot.block() {
                let count = 1u64 << block.order;
                if frame >= block.start_frame && frame < block.start_frame + count {
                    if selected.is_some() {
                        return Err(BuddyAllocatorError::CorruptMetadata);
                    }
                    selected = Some((index, block));
                }
            }
        }
        let Some((selected_index, block)) = selected else {
            return Err(BuddyAllocatorError::CorruptMetadata);
        };
        let split_count = block.order as usize;
        let occupied = self
            .free_blocks
            .iter()
            .filter(|slot| !slot.is_empty())
            .count();
        let empty_slots = self.free_blocks.len() - occupied;
        if (split_count as u64) + self.allocated_blocks > empty_slots as u64 {
            return Err(BuddyAllocatorError::MetadataFull);
        }
        // Sibling blocks along the split path to `frame`.
        let mut siblings = [(0u64, 0u8); 64];
        let mut start = block.start_frame;
        let mut order = block.order;
        while order > 0 {
            order -= 1;
            let half = 1u64 << order;
            if frame >= start + half {
                siblings[order as usize] = (start, order);
                start += half;
            } else {
                siblings[order as usize] = (start + half, order);
            }
        }
        debug_assert_eq!(start, frame);
        self.free_blocks[selected_index].set_block(None);
        let mut next = 0usize;
        for slot in self.free_blocks.iter_mut() {
            if next >= split_count {
                break;
            }
            if slot.is_empty() {
                let (sibling_start, sibling_order) = siblings[next];
                slot.set_block(Some(FreeBlock {
                    start_frame: sibling_start,
                    order: sibling_order,
                }));
                next += 1;
            }
        }
        if next != split_count {
            return Err(BuddyAllocatorError::MetadataFull);
        }
        self.set_bitmap_range(frame, 1, true);
        self.allocated_frames += 1;
        self.allocated_blocks += 1;
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        self.runtime_telemetry.record_allocation(
            self.allocated_frames,
            self.allocated_blocks,
            occupied - 1 + split_count,
        );
        Ok(Some(BuddyAllocation {
            physical_start,
            start_frame: frame,
            order: 0,
            frame_size_bytes: size,
            allocator_id: self.allocator_id,
            _workspace_lifetime: PhantomData,
        }))
    }

    /// Return a block and coalesce every available free buddy up to the zone's
    /// maximum order. A failed operation returns the original ownership token.
    pub fn free(&mut self, allocation: BuddyAllocation<'a>) -> Result<(), BuddyFreeError<'a>> {
        if allocation.allocator_id != self.allocator_id {
            return Err(buddy_free_error(
                BuddyAllocatorError::AllocationFromDifferentAllocator,
                allocation,
            ));
        }
        if allocation.order > self.max_order {
            return Err(buddy_free_error(
                BuddyAllocatorError::InvalidOrder,
                allocation,
            ));
        }

        let block_frames = 1u64 << allocation.order;
        let Some(end_frame) = allocation.start_frame.checked_add(block_frames) else {
            return Err(buddy_free_error(
                BuddyAllocatorError::CorruptMetadata,
                allocation,
            ));
        };
        if !allocation.start_frame.is_multiple_of(block_frames) || end_frame > self.frame_count {
            return Err(buddy_free_error(
                BuddyAllocatorError::CorruptMetadata,
                allocation,
            ));
        }

        let expected_offset = match allocation.start_frame.checked_mul(self.frame_size.bytes()) {
            Some(offset) => offset,
            None => {
                return Err(buddy_free_error(
                    BuddyAllocatorError::CorruptMetadata,
                    allocation,
                ))
            }
        };
        let expected_address = match self.base_address.checked_add(expected_offset) {
            Some(address) => address,
            None => {
                return Err(buddy_free_error(
                    BuddyAllocatorError::CorruptMetadata,
                    allocation,
                ))
            }
        };
        if allocation.physical_start != expected_address {
            return Err(buddy_free_error(
                BuddyAllocatorError::CorruptMetadata,
                allocation,
            ));
        }
        if !self.bitmap_range_is_set(allocation.start_frame, block_frames) {
            let reason = if self.bitmap_range_is_clear(allocation.start_frame, block_frames) {
                BuddyAllocatorError::AllocationNotActive
            } else {
                BuddyAllocatorError::CorruptMetadata
            };
            return Err(buddy_free_error(reason, allocation));
        }

        let next_allocated_frames = match self.allocated_frames.checked_sub(block_frames) {
            Some(count) => count,
            None => {
                return Err(buddy_free_error(
                    BuddyAllocatorError::CorruptMetadata,
                    allocation,
                ))
            }
        };
        let next_allocated_blocks = match self.allocated_blocks.checked_sub(1) {
            Some(count) => count,
            None => {
                return Err(buddy_free_error(
                    BuddyAllocatorError::CorruptMetadata,
                    allocation,
                ))
            }
        };

        // Preflight the complete merge path before mutating any metadata.
        let mut merged_start = allocation.start_frame;
        let mut merged_order = allocation.order;
        let mut merge_indices = [usize::MAX; 64];
        let mut merge_count = 0usize;
        while merged_order < self.max_order {
            let buddy_start = merged_start ^ (1u64 << merged_order);
            let buddy_frame_count = 1u64 << merged_order;
            let Some(index) = self.find_free_block(buddy_start, merged_order) else {
                break;
            };
            if !self.bitmap_range_is_clear(buddy_start, buddy_frame_count) {
                return Err(buddy_free_error(
                    BuddyAllocatorError::CorruptMetadata,
                    allocation,
                ));
            }
            merge_indices[merge_count] = index;
            merge_count += 1;
            merged_start = merged_start.min(buddy_start);
            merged_order += 1;
        }

        // If there is no empty slot, one of the buddies that will be removed
        // during coalescing supplies the destination slot.
        let insertion_index = self
            .free_blocks
            .iter()
            .position(|slot| slot.is_empty())
            .or_else(|| (merge_count > 0).then_some(merge_indices[0]));
        let Some(insertion_index) = insertion_index else {
            return Err(buddy_free_error(
                BuddyAllocatorError::MetadataFull,
                allocation,
            ));
        };

        // A successful release removes every merged buddy slot and inserts
        // exactly one coalesced block. Reuse the feature-gated current count
        // rather than scanning the entire free-list workspace on every free.
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        let next_free_block_slots_occupied = self
            .runtime_telemetry
            .current_free_block_slots_occupied
            .checked_sub(merge_count)
            .and_then(|occupied| occupied.checked_add(1));

        // All indices were discovered before mutation, so no fallible search
        // or early return remains in the commit portion of the operation.
        for index in merge_indices.iter().take(merge_count) {
            self.free_blocks[*index].set_block(None);
        }

        self.set_bitmap_range(allocation.start_frame, block_frames, false);
        self.allocated_frames = next_allocated_frames;
        self.allocated_blocks = next_allocated_blocks;
        self.free_blocks[insertion_index].set_block(Some(FreeBlock {
            start_frame: merged_start,
            order: merged_order,
        }));
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        {
            self.runtime_telemetry.record_release(
                self.allocated_frames,
                self.allocated_blocks,
                next_free_block_slots_occupied.unwrap_or(0),
            );
            self.runtime_telemetry.valid &= next_free_block_slots_occupied.is_some();
        }

        Ok(())
    }

    pub const fn base_address(&self) -> u64 {
        self.base_address
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    pub const fn total_frames(&self) -> u64 {
        self.frame_count
    }

    pub const fn allocated_frames(&self) -> u64 {
        self.allocated_frames
    }

    pub const fn allocated_blocks(&self) -> u64 {
        self.allocated_blocks
    }

    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    pub const fn runtime_telemetry_snapshot(&self) -> BuddyRuntimeTelemetry {
        self.runtime_telemetry
    }

    pub const fn free_frames(&self) -> u64 {
        self.frame_count - self.allocated_frames
    }

    pub const fn max_order(&self) -> u8 {
        self.max_order
    }

    pub fn free_block_count(&self) -> usize {
        self.free_blocks
            .iter()
            .filter(|slot| !slot.is_empty())
            .count()
    }

    pub fn free_metadata_slots(&self) -> usize {
        self.free_blocks
            .iter()
            .filter(|slot| slot.is_empty())
            .count()
    }

    pub fn largest_free_order(&self) -> Option<u8> {
        self.free_blocks
            .iter()
            .filter_map(|slot| slot.block().map(|block| block.order))
            .max()
    }

    /// Audit the allocator's geometry, bitmap, free-block partition, counters,
    /// and reserved metadata capacity without changing allocator state.
    ///
    /// The audit is bounded by the supplied bitmap and free-block workspaces;
    /// pairwise free-block overlap checking is quadratic in occupied metadata
    /// slots. It is intended for diagnostics, integration gates, and tests
    /// rather than the hot allocation path.
    pub fn audit(&self) -> Result<BuddyAccounting, BuddyAuditError> {
        if self.base_address == 0
            || self.frame_count == 0
            || !self.frame_count.is_power_of_two()
            || self.max_order != self.frame_count.trailing_zeros() as u8
            || self.free_blocks.is_empty()
        {
            return Err(BuddyAuditError::InvalidGeometry);
        }

        let zone_bytes = self
            .frame_size
            .bytes()
            .checked_mul(self.frame_count)
            .ok_or(BuddyAuditError::InvalidGeometry)?;
        if !self.base_address.is_multiple_of(zone_bytes)
            || self.base_address.checked_add(zone_bytes).is_none()
        {
            return Err(BuddyAuditError::InvalidGeometry);
        }

        let bitmap_words_u64 = self
            .frame_count
            .checked_add(63)
            .ok_or(BuddyAuditError::AccountingOverflow)?
            / 64;
        let bitmap_words =
            usize::try_from(bitmap_words_u64).map_err(|_| BuddyAuditError::AccountingOverflow)?;
        if self.allocation_bitmap.len() < bitmap_words {
            return Err(BuddyAuditError::BitmapTooSmall);
        }

        let final_word_bits = (self.frame_count % 64) as u32;
        let mut observed_allocated_frames = 0u64;
        for (index, word) in self.allocation_bitmap.iter().copied().enumerate() {
            if index >= bitmap_words {
                if word != 0 {
                    return Err(BuddyAuditError::BitmapPaddingBitsSet);
                }
                continue;
            }

            let valid_mask = if index + 1 == bitmap_words && final_word_bits != 0 {
                (1u64 << final_word_bits) - 1
            } else {
                u64::MAX
            };
            if word & !valid_mask != 0 {
                return Err(BuddyAuditError::BitmapPaddingBitsSet);
            }
            observed_allocated_frames = observed_allocated_frames
                .checked_add((word & valid_mask).count_ones() as u64)
                .ok_or(BuddyAuditError::AccountingOverflow)?;
        }

        if self.allocated_frames > self.frame_count
            || observed_allocated_frames != self.allocated_frames
        {
            return Err(BuddyAuditError::AllocatedFrameCountMismatch {
                recorded: self.allocated_frames,
                observed: observed_allocated_frames,
            });
        }
        if self.allocated_blocks > self.allocated_frames
            || (self.allocated_frames == 0) != (self.allocated_blocks == 0)
        {
            return Err(BuddyAuditError::AllocatedBlockCountMismatch);
        }

        let expected_free_frames = self.frame_count - self.allocated_frames;
        let mut observed_free_frames = 0u64;
        let mut free_block_count = 0usize;
        let mut largest_free_order = None;

        for (index, slot) in self.free_blocks.iter().enumerate() {
            let Some(block) = slot.block() else {
                continue;
            };
            if block.order > self.max_order {
                return Err(BuddyAuditError::FreeBlockOrderOutOfRange { index });
            }
            let block_frames = 1u64
                .checked_shl(block.order as u32)
                .ok_or(BuddyAuditError::AccountingOverflow)?;
            if block.start_frame % block_frames != 0 {
                return Err(BuddyAuditError::FreeBlockMisaligned { index });
            }
            let block_end = block
                .start_frame
                .checked_add(block_frames)
                .ok_or(BuddyAuditError::AccountingOverflow)?;
            if block_end > self.frame_count {
                return Err(BuddyAuditError::FreeBlockOutOfRange { index });
            }
            if !self.bitmap_range_is_clear(block.start_frame, block_frames) {
                return Err(BuddyAuditError::FreeBlockOverlapsAllocation { index });
            }

            for (previous_index, previous_slot) in self.free_blocks.iter().take(index).enumerate() {
                let Some(previous) = previous_slot.block() else {
                    continue;
                };
                let previous_frames = 1u64
                    .checked_shl(previous.order as u32)
                    .ok_or(BuddyAuditError::AccountingOverflow)?;
                let previous_end = previous
                    .start_frame
                    .checked_add(previous_frames)
                    .ok_or(BuddyAuditError::AccountingOverflow)?;
                if block.start_frame < previous_end && previous.start_frame < block_end {
                    return Err(BuddyAuditError::FreeBlocksOverlap {
                        first_index: previous_index,
                        second_index: index,
                    });
                }
            }

            observed_free_frames = observed_free_frames
                .checked_add(block_frames)
                .ok_or(BuddyAuditError::AccountingOverflow)?;
            free_block_count = free_block_count
                .checked_add(1)
                .ok_or(BuddyAuditError::AccountingOverflow)?;
            largest_free_order = Some(
                largest_free_order.map_or(block.order, |current: u8| current.max(block.order)),
            );
        }

        if observed_free_frames != expected_free_frames {
            return Err(BuddyAuditError::FreeFrameCountMismatch {
                expected: expected_free_frames,
                observed: observed_free_frames,
            });
        }

        let free_metadata_slots = self.free_metadata_slots();
        if u64::try_from(free_metadata_slots).map_err(|_| BuddyAuditError::AccountingOverflow)?
            < self.allocated_blocks
        {
            return Err(BuddyAuditError::MetadataReserveInsufficient);
        }

        Ok(BuddyAccounting {
            total_frames: self.frame_count,
            allocated_frames: self.allocated_frames,
            free_frames: expected_free_frames,
            allocated_blocks: self.allocated_blocks,
            free_block_count,
            free_metadata_slots,
            largest_free_order,
        })
    }

    fn find_free_block(&self, start_frame: u64, order: u8) -> Option<usize> {
        self.free_blocks.iter().position(|slot| {
            slot.block()
                .map(|block| block.start_frame == start_frame && block.order == order)
                .unwrap_or(false)
        })
    }

    fn bitmap_range_is_clear(&self, start_frame: u64, frame_count: u64) -> bool {
        self.bitmap_range_matches(start_frame, frame_count, false)
    }

    fn bitmap_range_is_set(&self, start_frame: u64, frame_count: u64) -> bool {
        self.bitmap_range_matches(start_frame, frame_count, true)
    }

    fn bitmap_range_matches(&self, start_frame: u64, frame_count: u64, expected: bool) -> bool {
        let mut cursor = start_frame;
        let end = start_frame + frame_count;
        while cursor < end {
            let word_index = (cursor / 64) as usize;
            let bit_offset = (cursor % 64) as u32;
            let chunk = ((64 - bit_offset) as u64).min(end - cursor) as u32;
            let mask = if chunk == 64 {
                u64::MAX
            } else {
                ((1u64 << chunk) - 1) << bit_offset
            };
            let bits = self.allocation_bitmap[word_index] & mask;
            if expected {
                if bits != mask {
                    return false;
                }
            } else if bits != 0 {
                return false;
            }
            cursor += chunk as u64;
        }
        true
    }

    fn set_bitmap_range(&mut self, start_frame: u64, frame_count: u64, allocated: bool) {
        let mut cursor = start_frame;
        let end = start_frame + frame_count;
        while cursor < end {
            let word_index = (cursor / 64) as usize;
            let bit_offset = (cursor % 64) as u32;
            let chunk = ((64 - bit_offset) as u64).min(end - cursor) as u32;
            let mask = if chunk == 64 {
                u64::MAX
            } else {
                ((1u64 << chunk) - 1) << bit_offset
            };
            if allocated {
                self.allocation_bitmap[word_index] |= mask;
            } else {
                self.allocation_bitmap[word_index] &= !mask;
            }
            cursor += chunk as u64;
        }
    }
}

impl BuddyAllocator<'_> {
    /// Find the best free block whose leftmost requested child satisfies all
    /// physical constraints and whose split can be committed with current
    /// metadata capacity.
    fn best_candidate_with_dma_constraints(
        &self,
        requested_order: u8,
        constraints: DmaAllocationConstraints,
    ) -> Result<Option<(usize, FreeBlock)>, BuddyAllocatorError> {
        if requested_order > self.max_order {
            return Err(BuddyAllocatorError::InvalidOrder);
        }

        let requested_frames = 1u64
            .checked_shl(requested_order as u32)
            .ok_or(BuddyAllocatorError::InvalidOrder)?;
        let requested_bytes = self
            .frame_size
            .bytes()
            .checked_mul(requested_frames)
            .ok_or(BuddyAllocatorError::RegionSizeOverflow)?;
        if constraints
            .max_allocation_bytes
            .is_some_and(|maximum| requested_bytes > maximum)
            || constraints
                .boundary_bytes
                .is_some_and(|boundary| requested_bytes > boundary)
        {
            return Ok(None);
        }

        let occupied_slots = self
            .free_blocks
            .iter()
            .filter(|slot| !slot.is_empty())
            .count();
        let empty_slots = self.free_blocks.len() - occupied_slots;
        let mut selected: Option<(usize, FreeBlock)> = None;
        let mut metadata_full = false;

        for (index, slot) in self.free_blocks.iter().enumerate() {
            let Some(block) = slot.block() else {
                continue;
            };
            if block.order > self.max_order {
                return Err(BuddyAllocatorError::CorruptMetadata);
            }
            if block.order < requested_order {
                continue;
            }

            let block_frames = 1u64
                .checked_shl(block.order as u32)
                .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            let block_end = block
                .start_frame
                .checked_add(block_frames)
                .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            if block.start_frame % block_frames != 0
                || block_end > self.frame_count
                || !self.bitmap_range_is_clear(block.start_frame, block_frames)
            {
                return Err(BuddyAllocatorError::CorruptMetadata);
            }

            let offset = block
                .start_frame
                .checked_mul(self.frame_size.bytes())
                .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            let physical_start = self
                .base_address
                .checked_add(offset)
                .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            let allocation_end = physical_start
                .checked_add(requested_bytes)
                .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            if !constraints.permits(physical_start, allocation_end, requested_bytes) {
                continue;
            }

            let split_slots = (block.order - requested_order) as u64;
            let required_empty_slots = split_slots
                .checked_add(self.allocated_blocks)
                .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            if required_empty_slots > empty_slots as u64 {
                metadata_full = true;
                continue;
            }

            let replace = match selected {
                None => true,
                Some((_, current)) => {
                    block.order < current.order
                        || (block.order == current.order && block.start_frame < current.start_frame)
                }
            };
            if replace {
                selected = Some((index, block));
            }
        }

        if selected.is_none() && metadata_full {
            return Err(BuddyAllocatorError::MetadataFull);
        }
        Ok(selected)
    }

    /// Read-only candidate summary used by domain-bound multi-zone managers.
    /// The returned order is the source block order before splitting; the
    /// physical address is the start of the candidate allocation.
    pub(crate) fn best_candidate_summary_with_dma_constraints(
        &self,
        requested_order: u8,
        constraints: DmaAllocationConstraints,
    ) -> Result<Option<(u8, u64)>, BuddyAllocatorError> {
        let Some((_, block)) =
            self.best_candidate_with_dma_constraints(requested_order, constraints)?
        else {
            return Ok(None);
        };
        let offset = block
            .start_frame
            .checked_mul(self.frame_size.bytes())
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        let physical_start = self
            .base_address
            .checked_add(offset)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        Ok(Some((block.order, physical_start)))
    }

    /// Return the best available block order when the request can be committed
    /// without exhausting the metadata reserve for outstanding allocations.
    fn best_fit_order_with_metadata(
        &self,
        requested_order: u8,
    ) -> Result<Option<u8>, BuddyAllocatorError> {
        if requested_order > self.max_order {
            return Err(BuddyAllocatorError::InvalidOrder);
        }

        let mut best_block: Option<FreeBlock> = None;
        let mut occupied_slots = 0usize;
        for slot in self.free_blocks.iter() {
            if let Some(block) = slot.block() {
                occupied_slots += 1;
                if block.order > self.max_order {
                    return Err(BuddyAllocatorError::CorruptMetadata);
                }
                if block.order >= requested_order
                    && best_block.is_none_or(|current| block.order < current.order)
                {
                    best_block = Some(block);
                }
            }
        }

        let Some(best_block) = best_block else {
            return Ok(None);
        };
        let best_order = best_block.order;
        let block_frame_count = 1u64
            .checked_shl(best_order as u32)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        let block_end = best_block
            .start_frame
            .checked_add(block_frame_count)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        if best_block.start_frame % block_frame_count != 0
            || block_end > self.frame_count
            || !self.bitmap_range_is_clear(best_block.start_frame, block_frame_count)
        {
            return Err(BuddyAllocatorError::CorruptMetadata);
        }

        let split_slots = (best_order - requested_order) as u64;
        let required_empty_slots = split_slots
            .checked_add(self.allocated_blocks)
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        let empty_slots = self.free_blocks.len() - occupied_slots;
        if required_empty_slots > empty_slots as u64 {
            return Err(BuddyAllocatorError::MetadataFull);
        }

        Ok(Some(best_order))
    }

    fn end_address_exclusive(&self) -> Option<u64> {
        self.frame_size
            .bytes()
            .checked_mul(self.frame_count)?
            .checked_add(self.base_address)
    }
}

/// Opaque caller-defined class for a buddy zone.
///
/// The platform adapter assigns meaning to each value (for example, a DMA-
/// capable or ordinary-memory class). The platform-neutral memory core does
/// not interpret the value or assume any architecture-specific zone layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BuddyZoneClass(u16);

impl BuddyZoneClass {
    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u16 {
        self.0
    }
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuddyRuntimeTelemetry {
    pub(crate) current_allocated_frames: u64,
    pub(crate) current_allocated_blocks: u64,
    pub(crate) current_free_block_slots_occupied: usize,
    pub(crate) peak_allocated_frames: u64,
    pub(crate) peak_allocated_blocks: u64,
    pub(crate) peak_free_block_slots_occupied: usize,
    pub(crate) successful_allocations: u64,
    pub(crate) successful_releases: u64,
    pub(crate) valid: bool,
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
impl BuddyRuntimeTelemetry {
    pub(crate) const fn empty() -> Self {
        Self {
            current_allocated_frames: 0,
            current_allocated_blocks: 0,
            current_free_block_slots_occupied: 0,
            peak_allocated_frames: 0,
            peak_allocated_blocks: 0,
            peak_free_block_slots_occupied: 0,
            successful_allocations: 0,
            successful_releases: 0,
            valid: true,
        }
    }

    pub const fn current_allocated_frames(self) -> u64 {
        self.current_allocated_frames
    }

    pub const fn current_allocated_blocks(self) -> u64 {
        self.current_allocated_blocks
    }

    pub const fn current_free_block_slots_occupied(self) -> usize {
        self.current_free_block_slots_occupied
    }

    pub const fn peak_allocated_frames(self) -> u64 {
        self.peak_allocated_frames
    }

    pub const fn peak_allocated_blocks(self) -> u64 {
        self.peak_allocated_blocks
    }

    pub const fn peak_free_block_slots_occupied(self) -> usize {
        self.peak_free_block_slots_occupied
    }

    pub const fn successful_allocations(self) -> u64 {
        self.successful_allocations
    }

    pub const fn successful_releases(self) -> u64 {
        self.successful_releases
    }

    pub const fn is_valid(self) -> bool {
        self.valid
    }

    fn record_allocation(
        &mut self,
        allocated_frames: u64,
        allocated_blocks: u64,
        occupied_free_block_slots: usize,
    ) {
        self.current_allocated_frames = allocated_frames;
        self.current_allocated_blocks = allocated_blocks;
        self.current_free_block_slots_occupied = occupied_free_block_slots;
        self.peak_allocated_frames = self.peak_allocated_frames.max(allocated_frames);
        self.peak_allocated_blocks = self.peak_allocated_blocks.max(allocated_blocks);
        self.peak_free_block_slots_occupied = self
            .peak_free_block_slots_occupied
            .max(occupied_free_block_slots);
        self.successful_allocations = self.successful_allocations.saturating_add(1);
    }

    fn record_release(
        &mut self,
        allocated_frames: u64,
        allocated_blocks: u64,
        occupied_free_block_slots: usize,
    ) {
        self.current_allocated_frames = allocated_frames;
        self.current_allocated_blocks = allocated_blocks;
        self.current_free_block_slots_occupied = occupied_free_block_slots;
        self.peak_allocated_frames = self.peak_allocated_frames.max(allocated_frames);
        self.peak_allocated_blocks = self.peak_allocated_blocks.max(allocated_blocks);
        self.peak_free_block_slots_occupied = self
            .peak_free_block_slots_occupied
            .max(occupied_free_block_slots);
        self.successful_releases = self.successful_releases.saturating_add(1);
    }
}

/// A buddy allocator registered in a multi-zone manager.
pub struct BuddyZone<'a> {
    class: BuddyZoneClass,
    allocator: BuddyAllocator<'a>,
}

impl<'a> BuddyZone<'a> {
    pub fn new(class: BuddyZoneClass, allocator: BuddyAllocator<'a>) -> Self {
        Self { class, allocator }
    }

    pub const fn class(&self) -> BuddyZoneClass {
        self.class
    }

    pub const fn base_address(&self) -> u64 {
        self.allocator.base_address()
    }

    pub const fn total_frames(&self) -> u64 {
        self.allocator.total_frames()
    }

    pub const fn free_frames(&self) -> u64 {
        self.allocator.free_frames()
    }
}

/// Errors detected while composing independent buddy zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuddyZoneManagerError {
    NoZones,
    FrameSizeMismatch,
    AddressOverflow,
    OverlappingZones,
}

impl BuddyZoneManagerError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoZones => "a buddy zone manager requires at least one zone",
            Self::FrameSizeMismatch => "all buddy zones must use the same frame size",
            Self::AddressOverflow => "a buddy zone end address overflows",
            Self::OverlappingZones => "buddy zones must have disjoint physical ranges",
        }
    }
}

/// Fixed-capacity manager that composes multiple independent buddy zones.
///
/// Each zone retains its own free-block metadata and allocation bitmap. Zones
/// must use the same minimum frame size and must cover disjoint physical
/// ranges. Allocation uses a global best-fit policy: among matching zones, it
/// chooses the smallest available block order, then the lowest physical base
/// address as a deterministic tie-breaker. A caller may optionally restrict
/// an allocation to one opaque [`BuddyZoneClass`].
///
/// The manager does not split arbitrary memory-map ranges or create zone
/// workspaces. The platform adapter remains responsible for decomposing usable
/// ranges into aligned power-of-two zones and constructing each underlying
/// [`BuddyAllocator`] with exclusive physical ownership.
pub struct BuddyZoneManager<'zones, 'workspace> {
    zones: &'zones mut [BuddyZone<'workspace>],
    frame_size: FrameSize,
}

impl<'zones, 'workspace> BuddyZoneManager<'zones, 'workspace> {
    /// Validate and compose a caller-owned set of independently constructed
    /// buddy zones.
    pub fn new(zones: &'zones mut [BuddyZone<'workspace>]) -> Result<Self, BuddyZoneManagerError> {
        let Some(first) = zones.first() else {
            return Err(BuddyZoneManagerError::NoZones);
        };
        let frame_size = first.allocator.frame_size();

        for (index, zone) in zones.iter().enumerate() {
            if zone.allocator.frame_size() != frame_size {
                return Err(BuddyZoneManagerError::FrameSizeMismatch);
            }
            let zone_end = zone
                .allocator
                .end_address_exclusive()
                .ok_or(BuddyZoneManagerError::AddressOverflow)?;

            for previous in zones.iter().take(index) {
                let previous_end = previous
                    .allocator
                    .end_address_exclusive()
                    .ok_or(BuddyZoneManagerError::AddressOverflow)?;
                if ranges_overlap(
                    zone.allocator.base_address(),
                    zone_end,
                    previous.allocator.base_address(),
                    previous_end,
                ) {
                    return Err(BuddyZoneManagerError::OverlappingZones);
                }
            }
        }

        Ok(Self { zones, frame_size })
    }

    /// Allocate from the globally best-fitting matching zone.
    ///
    /// `class = None` permits every zone. `Some(class)` restricts the search to
    /// zones with exactly that caller-defined class. A missing class or a
    /// matching zone with no suitable free block returns `Ok(None)`. If all
    /// matching zones are too small for the requested order, `InvalidOrder` is
    /// returned. Metadata exhaustion in one zone does not prevent trying a
    /// different matching zone with sufficient metadata capacity.
    pub fn allocate(
        &mut self,
        order: u8,
        class: Option<BuddyZoneClass>,
    ) -> Result<Option<BuddyAllocation<'workspace>>, BuddyAllocatorError> {
        self.allocate_filtered(order, class, None)
    }

    /// Allocate only from zones whose complete physical range ends at or below
    /// `max_address_exclusive`.
    ///
    /// The bound is exclusive, matching device address-mask semantics: a zone
    /// ending exactly at the limit is eligible. This method deliberately
    /// filters whole zones rather than allowing a zone to straddle the limit;
    /// use `MemoryMapZonePlanner::plan_with_address_classes` to split ranges
    /// at device-relevant boundaries before constructing zones.
    ///
    /// The method constrains physical reachability only. It does not establish
    /// DMA cache coherency, IOMMU mappings, pinning, or device ownership.
    pub fn allocate_below_address_limit(
        &mut self,
        order: u8,
        max_address_exclusive: u64,
    ) -> Result<Option<BuddyAllocation<'workspace>>, BuddyAllocatorError> {
        self.allocate_filtered(order, None, Some(max_address_exclusive))
    }

    /// Allocate with both an optional exact zone class and an exclusive
    /// physical-address ceiling.
    pub fn allocate_with_constraints(
        &mut self,
        order: u8,
        class: Option<BuddyZoneClass>,
        max_address_exclusive: Option<u64>,
    ) -> Result<Option<BuddyAllocation<'workspace>>, BuddyAllocatorError> {
        self.allocate_filtered(order, class, max_address_exclusive)
    }

    /// Allocate one contiguous block while satisfying DMA physical constraints.
    ///
    /// Unlike `allocate_below_address_limit`, the address ceiling is checked
    /// against the requested allocation's end, not the end of the complete
    /// zone. This allows a low-address allocation from a zone that extends
    /// above the device's address mask. `class` optionally restricts the
    /// search to one platform-defined zone class.
    ///
    /// This method only enforces physical placement constraints. It does not
    /// prepare cache attributes, IOMMU mappings, bus addresses, pinning, or
    /// device ownership.
    pub fn allocate_with_dma_constraints(
        &mut self,
        order: u8,
        class: Option<BuddyZoneClass>,
        constraints: DmaAllocationConstraints,
    ) -> Result<Option<BuddyAllocation<'workspace>>, BuddyAllocatorError> {
        let mut selected: Option<(usize, u8, u64)> = None;
        let mut matching_zones = 0usize;
        let mut order_capable_zones = 0usize;
        let mut metadata_full = false;

        for (index, zone) in self.zones.iter().enumerate() {
            if class.is_some_and(|required| required != zone.class) {
                continue;
            }
            matching_zones += 1;
            if order > zone.allocator.max_order() {
                continue;
            }
            order_capable_zones += 1;

            match zone
                .allocator
                .best_candidate_with_dma_constraints(order, constraints)
            {
                Ok(Some((_, block))) => {
                    let offset = block
                        .start_frame
                        .checked_mul(self.frame_size.bytes())
                        .ok_or(BuddyAllocatorError::CorruptMetadata)?;
                    let physical_start = zone
                        .allocator
                        .base_address()
                        .checked_add(offset)
                        .ok_or(BuddyAllocatorError::CorruptMetadata)?;
                    let replace = match selected {
                        None => true,
                        Some((best_index, best_order, best_start)) => {
                            block.order < best_order
                                || (block.order == best_order && physical_start < best_start)
                                || (block.order == best_order
                                    && physical_start == best_start
                                    && zone.allocator.base_address()
                                        < self.zones[best_index].allocator.base_address())
                        }
                    };
                    if replace {
                        selected = Some((index, block.order, physical_start));
                    }
                }
                Ok(None) => {}
                Err(BuddyAllocatorError::MetadataFull) => metadata_full = true,
                Err(BuddyAllocatorError::InvalidOrder) => {}
                Err(error) => return Err(error),
            }
        }

        if let Some((index, _, _)) = selected {
            return self.zones[index]
                .allocator
                .allocate_with_dma_constraints(order, constraints);
        }
        if metadata_full {
            return Err(BuddyAllocatorError::MetadataFull);
        }
        if matching_zones > 0 && order_capable_zones == 0 {
            return Err(BuddyAllocatorError::InvalidOrder);
        }
        Ok(None)
    }

    fn allocate_filtered(
        &mut self,
        order: u8,
        class: Option<BuddyZoneClass>,
        max_address_exclusive: Option<u64>,
    ) -> Result<Option<BuddyAllocation<'workspace>>, BuddyAllocatorError> {
        let mut selected: Option<(usize, u8)> = None;
        let mut matching_zones = 0usize;
        let mut order_capable_zones = 0usize;
        let mut metadata_full = false;

        for (index, zone) in self.zones.iter().enumerate() {
            if class.is_some_and(|required| required != zone.class) {
                continue;
            }
            if let Some(limit) = max_address_exclusive {
                let zone_end = zone
                    .allocator
                    .end_address_exclusive()
                    .ok_or(BuddyAllocatorError::RegionEndOverflow)?;
                if zone_end > limit {
                    continue;
                }
            }
            matching_zones += 1;
            if order > zone.allocator.max_order() {
                continue;
            }
            order_capable_zones += 1;

            match zone.allocator.best_fit_order_with_metadata(order) {
                Ok(Some(candidate_order)) => {
                    let replace = match selected {
                        None => true,
                        Some((best_index, best_order)) => {
                            candidate_order < best_order
                                || (candidate_order == best_order
                                    && zone.allocator.base_address()
                                        < self.zones[best_index].allocator.base_address())
                        }
                    };
                    if replace {
                        selected = Some((index, candidate_order));
                    }
                }
                Ok(None) => {}
                Err(BuddyAllocatorError::MetadataFull) => metadata_full = true,
                Err(BuddyAllocatorError::InvalidOrder) => {}
                Err(error) => return Err(error),
            }
        }

        if let Some((index, _)) = selected {
            return self.zones[index].allocator.allocate(order);
        }
        if metadata_full {
            return Err(BuddyAllocatorError::MetadataFull);
        }
        if matching_zones > 0 && order_capable_zones == 0 {
            return Err(BuddyAllocatorError::InvalidOrder);
        }
        Ok(None)
    }

    /// Return a block to the zone that issued its move-only allocation token.
    pub fn free(
        &mut self,
        allocation: BuddyAllocation<'workspace>,
    ) -> Result<(), BuddyFreeError<'workspace>> {
        let Some(index) = self
            .zones
            .iter()
            .position(|zone| zone.allocator.allocator_id == allocation.allocator_id)
        else {
            return Err(buddy_free_error(
                BuddyAllocatorError::AllocationFromDifferentAllocator,
                allocation,
            ));
        };
        self.zones[index].allocator.free(allocation)
    }

    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    pub fn zone_class(&self, index: usize) -> Option<BuddyZoneClass> {
        self.zones.get(index).map(|zone| zone.class)
    }

    pub fn zone_base_address(&self, index: usize) -> Option<u64> {
        self.zones
            .get(index)
            .map(|zone| zone.allocator.base_address())
    }

    pub fn zone_free_frames(&self, index: usize) -> Option<u64> {
        self.zones
            .get(index)
            .map(|zone| zone.allocator.free_frames())
    }

    pub fn zone_allocated_frames(&self, index: usize) -> Option<u64> {
        self.zones
            .get(index)
            .map(|zone| zone.allocator.allocated_frames())
    }

    pub fn total_frames(&self) -> Option<u64> {
        self.zones.iter().try_fold(0u64, |total, zone| {
            total.checked_add(zone.allocator.total_frames())
        })
    }

    pub fn free_frames(&self) -> Option<u64> {
        self.zones.iter().try_fold(0u64, |total, zone| {
            total.checked_add(zone.allocator.free_frames())
        })
    }

    pub fn allocated_frames(&self) -> Option<u64> {
        self.zones.iter().try_fold(0u64, |total, zone| {
            total.checked_add(zone.allocator.allocated_frames())
        })
    }
}

fn ranges_overlap(a_start: u64, a_end: u64, b_start: u64, b_end: u64) -> bool {
    a_start < b_end && b_start < a_end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_size() -> FrameSize {
        FrameSize::new(4096).expect("valid frame size")
    }

    fn allocator<'a>(
        base: u64,
        frame_count: u64,
        free_blocks: &'a mut [BuddyFreeBlockSlot],
        bitmap: &'a mut [u64],
    ) -> BuddyAllocator<'a> {
        // SAFETY: every test gives this allocator a synthetic, non-overlapping
        // region and does not create another allocator for that same region.
        unsafe { BuddyAllocator::new(base, frame_size(), frame_count, free_blocks, bitmap) }
            .expect("valid buddy allocator")
    }

    #[test]
    fn free_block_slot_uses_compact_explicit_occupancy_layout() {
        assert_eq!(core::mem::size_of::<BuddyFreeBlockSlot>(), 16);
        assert_eq!(core::mem::align_of::<BuddyFreeBlockSlot>(), 8);
        assert!(BuddyFreeBlockSlot::EMPTY.is_empty());
        assert_eq!(BuddyFreeBlockSlot::EMPTY.block(), None);

        // Every order value remains distinguishable from the empty state.
        // BuddyAllocator validates the order against its zone geometry before
        // using a stored block, so the slot representation needs no sentinel.
        for order in 0..=u8::MAX {
            let block = FreeBlock {
                start_frame: u64::MAX - u64::from(order),
                order,
            };
            let mut slot = BuddyFreeBlockSlot::EMPTY;
            slot.set_block(Some(block));

            assert!(!slot.is_empty());
            assert_eq!(slot.block(), Some(block));

            slot.set_block(None);
            assert!(slot.is_empty());
            assert_eq!(slot, BuddyFreeBlockSlot::EMPTY);
        }
    }

    #[test]
    fn allocator_audit_tracks_split_and_merge_accounting() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x8000, 8, &mut slots, &mut bitmap);

        let initial = buddy.audit().expect("initial Buddy metadata is consistent");
        assert_eq!(initial.total_frames(), 8);
        assert_eq!(initial.allocated_frames(), 0);
        assert_eq!(initial.free_frames(), 8);
        assert_eq!(initial.free_block_count(), 1);
        assert_eq!(initial.free_metadata_slots(), 7);
        assert_eq!(initial.largest_free_order(), Some(3));
        assert!(initial.is_quiescent());

        let first = buddy.allocate(0).unwrap().unwrap();
        let second = buddy.allocate(1).unwrap().unwrap();
        let active = buddy.audit().expect("split Buddy metadata is consistent");
        assert_eq!(active.allocated_frames(), 3);
        assert_eq!(active.free_frames(), 5);
        assert_eq!(active.allocated_blocks(), 2);
        assert_eq!(
            active.allocated_frames() + active.free_frames(),
            active.total_frames()
        );
        assert!(!active.is_quiescent());

        buddy.free(first).unwrap();
        let partial = buddy
            .audit()
            .expect("partial release metadata is consistent");
        assert_eq!(partial.allocated_frames(), 2);
        assert_eq!(partial.free_frames(), 6);

        buddy.free(second).unwrap();
        let restored = buddy
            .audit()
            .expect("coalesced Buddy metadata is consistent");
        assert_eq!(restored.allocated_frames(), 0);
        assert_eq!(restored.free_frames(), 8);
        assert_eq!(restored.allocated_blocks(), 0);
        assert_eq!(restored.free_block_count(), 1);
        assert_eq!(restored.largest_free_order(), Some(3));
        assert!(restored.is_quiescent());

        let whole_zone = buddy.allocate(3).unwrap().unwrap();
        let fully_allocated = buddy
            .audit()
            .expect("fully allocated zone remains consistent");
        assert_eq!(fully_allocated.allocated_frames(), 8);
        assert_eq!(fully_allocated.free_frames(), 0);
        assert_eq!(fully_allocated.allocated_blocks(), 1);
        assert_eq!(fully_allocated.free_block_count(), 0);
        assert_eq!(fully_allocated.free_metadata_slots(), 8);
        buddy.free(whole_zone).unwrap();
        assert!(buddy.audit().unwrap().is_quiescent());
    }

    #[test]
    fn allocator_audit_rejects_bitmap_padding_bits() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 2];
        let mut buddy = allocator(0x8000, 8, &mut slots, &mut bitmap);
        buddy.allocation_bitmap[0] |= 1 << 8;
        assert_eq!(buddy.audit(), Err(BuddyAuditError::BitmapPaddingBitsSet));
    }

    #[test]
    fn allocator_audit_rejects_overlapping_free_blocks() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x8000, 8, &mut slots, &mut bitmap);
        buddy.free_blocks[1].set_block(Some(FreeBlock {
            start_frame: 0,
            order: 3,
        }));
        assert_eq!(
            buddy.audit(),
            Err(BuddyAuditError::FreeBlocksOverlap {
                first_index: 0,
                second_index: 1,
            })
        );
    }

    #[test]
    fn constructor_rejects_invalid_zone_and_insufficient_workspaces() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];

        // SAFETY: constructor validation fails before claiming or accessing a
        // physical range; these values are synthetic test inputs.
        assert_eq!(
            unsafe { BuddyAllocator::new(0x8000, frame_size(), 6, &mut slots, &mut bitmap) }.err(),
            Some(BuddyAllocatorError::InvalidFrameCount)
        );
        // SAFETY: same as above; the misaligned zone is rejected at creation.
        assert_eq!(
            unsafe { BuddyAllocator::new(0x9000, frame_size(), 8, &mut slots, &mut bitmap) }.err(),
            Some(BuddyAllocatorError::MisalignedRegion)
        );
        // SAFETY: same synthetic, exclusively-unused region; only metadata is
        // examined before the insufficient bitmap is rejected.
        assert_eq!(
            unsafe { BuddyAllocator::new(0x8000, frame_size(), 8, &mut slots, &mut [0u64; 0],) }
                .err(),
            Some(BuddyAllocatorError::BitmapTooSmall)
        );
    }

    #[test]
    fn allocation_splits_and_free_coalesces_back_to_the_full_zone() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x8000, 8, &mut slots, &mut bitmap);

        let a = buddy.allocate(0).unwrap().unwrap();
        let b = buddy.allocate(0).unwrap().unwrap();
        let c = buddy.allocate(0).unwrap().unwrap();
        let d = buddy.allocate(0).unwrap().unwrap();
        assert_eq!(a.physical_start(), 0x8000);
        assert_eq!(b.physical_start(), 0x9000);
        assert_eq!(c.physical_start(), 0xa000);
        assert_eq!(d.physical_start(), 0xb000);
        assert_eq!(buddy.allocated_frames(), 4);
        assert_eq!(buddy.allocated_blocks(), 4);
        assert_eq!(buddy.free_frames(), 4);

        buddy.free(a).unwrap();
        buddy.free(b).unwrap();
        buddy.free(c).unwrap();
        buddy.free(d).unwrap();

        assert_eq!(buddy.allocated_frames(), 0);
        assert_eq!(buddy.allocated_blocks(), 0);
        assert_eq!(buddy.free_frames(), 8);
        assert_eq!(buddy.free_block_count(), 1);
        assert_eq!(buddy.largest_free_order(), Some(3));

        let whole_zone = buddy.allocate(3).unwrap().unwrap();
        assert_eq!(whole_zone.physical_start(), 0x8000);
        assert_eq!(whole_zone.frame_count(), 8);
    }

    #[test]
    fn mixed_order_allocations_return_to_one_coalesced_zone() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 16];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x4_0000, 64, &mut slots, &mut bitmap);

        let a = buddy.allocate(4).unwrap().unwrap();
        let b = buddy.allocate(2).unwrap().unwrap();
        let c = buddy.allocate(1).unwrap().unwrap();
        let d = buddy.allocate(0).unwrap().unwrap();
        let e = buddy.allocate(3).unwrap().unwrap();

        assert_eq!(a.physical_start(), 0x4_0000);
        assert_eq!(b.physical_start(), 0x5_0000);
        assert_eq!(c.physical_start(), 0x5_4000);
        assert_eq!(d.physical_start(), 0x5_6000);
        assert_eq!(e.physical_start(), 0x5_8000);
        assert_eq!(buddy.allocated_frames(), 31);
        assert_eq!(buddy.allocated_blocks(), 5);

        buddy.free(e).unwrap();
        buddy.free(d).unwrap();
        buddy.free(c).unwrap();
        buddy.free(b).unwrap();
        buddy.free(a).unwrap();

        assert_eq!(buddy.allocated_frames(), 0);
        assert_eq!(buddy.allocated_blocks(), 0);
        assert_eq!(buddy.free_frames(), 64);
        assert_eq!(buddy.free_block_count(), 1);
        assert_eq!(buddy.largest_free_order(), Some(6));
    }

    #[test]
    fn allocation_bitmap_tracks_ranges_across_word_boundaries() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 2];
        let mut buddy = allocator(0x8_0000, 128, &mut slots, &mut bitmap);

        let lower = buddy.allocate(6).unwrap().unwrap();
        let upper = buddy.allocate(6).unwrap().unwrap();
        assert_eq!(lower.physical_start(), 0x8_0000);
        assert_eq!(upper.physical_start(), 0xc_0000);
        assert_eq!(buddy.allocated_frames(), 128);
        assert_eq!(buddy.free_frames(), 0);

        buddy.free(lower).unwrap();
        buddy.free(upper).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
        assert_eq!(buddy.free_frames(), 128);
        assert_eq!(buddy.largest_free_order(), Some(7));
    }

    #[test]
    fn metadata_exhaustion_is_reported_before_allocator_state_changes() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 3];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x2_0000, 32, &mut slots, &mut bitmap);

        let first = buddy.allocate(3).unwrap().unwrap();
        assert_eq!(first.frame_count(), 8);
        let second = buddy.allocate(3).unwrap().unwrap();
        assert_eq!(second.frame_count(), 8);
        assert_eq!(buddy.allocated_frames(), 16);
        assert_eq!(buddy.allocated_blocks(), 2);
        let free_blocks_before = buddy.free_block_count();

        // A third live block would need one slot for its split buddy and one
        // return slot for each outstanding allocation token.
        assert_eq!(
            buddy.allocate(3).err(),
            Some(BuddyAllocatorError::MetadataFull)
        );
        assert_eq!(buddy.allocated_frames(), 16);
        assert_eq!(buddy.allocated_blocks(), 2);
        assert_eq!(buddy.free_block_count(), free_blocks_before);
        assert_eq!(buddy.free_frames(), 16);

        buddy.free(first).unwrap();
        buddy.free(second).unwrap();
        assert_eq!(buddy.allocated_blocks(), 0);
        assert_eq!(buddy.free_frames(), 32);
    }

    #[test]
    fn allocation_from_another_buddy_instance_is_rejected() {
        let mut slots_a = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap_a = [0u64; 1];
        let mut slots_b = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap_b = [0u64; 1];
        let mut allocator_a = allocator(0x8000, 8, &mut slots_a, &mut bitmap_a);
        let mut allocator_b = allocator(0x10000, 8, &mut slots_b, &mut bitmap_b);

        let allocation = allocator_a.allocate(0).unwrap().unwrap();
        let error = allocator_b.free(allocation).unwrap_err();
        assert_eq!(
            error.reason(),
            BuddyAllocatorError::AllocationFromDifferentAllocator
        );
        let allocation = error.into_allocation();
        allocator_a.free(allocation).unwrap();
        assert_eq!(allocator_a.allocated_frames(), 0);
        assert_eq!(allocator_a.allocated_blocks(), 0);
        assert_eq!(allocator_b.allocated_frames(), 0);
        assert_eq!(allocator_b.allocated_blocks(), 0);
    }

    #[test]
    fn bitmap_rejects_a_stale_duplicate_token() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x8000, 8, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let duplicate = BuddyAllocation {
            physical_start: allocation.physical_start,
            start_frame: allocation.start_frame,
            order: allocation.order,
            frame_size_bytes: allocation.frame_size_bytes,
            allocator_id: allocation.allocator_id,
            _workspace_lifetime: PhantomData,
        };

        buddy.free(allocation).unwrap();
        let error = buddy.free(duplicate).unwrap_err();
        assert_eq!(error.reason(), BuddyAllocatorError::AllocationNotActive);
        assert_eq!(buddy.allocated_frames(), 0);
        assert_eq!(buddy.allocated_blocks(), 0);
        assert_eq!(buddy.free_frames(), 8);
    }

    #[test]
    fn zone_manager_uses_global_best_fit_and_routes_releases() {
        let mut slots_a = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap_a = [0u64; 1];
        let mut slots_b = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap_b = [0u64; 1];
        let zone_a = BuddyZone::new(
            BuddyZoneClass::new(1),
            allocator(0x8000, 8, &mut slots_a, &mut bitmap_a),
        );
        let zone_b = BuddyZone::new(
            BuddyZoneClass::new(2),
            allocator(0x1_0000, 16, &mut slots_b, &mut bitmap_b),
        );
        let mut zones = [zone_a, zone_b];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        // The 8-frame zone has an order-3 block and is a better fit than the
        // 16-frame zone's order-4 block for an order-2 request.
        let best_fit = manager.allocate(2, None).unwrap().unwrap();
        assert_eq!(best_fit.physical_start(), 0x8000);

        // An explicit opaque class selects the second zone even though it is
        // not the global best fit.
        let class_restricted = manager
            .allocate(2, Some(BuddyZoneClass::new(2)))
            .unwrap()
            .unwrap();
        assert_eq!(class_restricted.physical_start(), 0x1_0000);
        assert_eq!(manager.zone_count(), 2);
        assert_eq!(manager.total_frames(), Some(24));
        assert_eq!(manager.allocated_frames(), Some(8));
        assert_eq!(manager.free_frames(), Some(16));

        manager.free(class_restricted).unwrap();
        manager.free(best_fit).unwrap();
        assert_eq!(manager.allocated_frames(), Some(0));
        assert_eq!(manager.free_frames(), Some(24));
        assert_eq!(manager.zone_free_frames(0), Some(8));
        assert_eq!(manager.zone_free_frames(1), Some(16));
    }

    #[test]
    fn zone_manager_breaks_equal_fit_ties_by_lowest_physical_base() {
        let mut high_slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut high_bitmap = [0u64; 1];
        let mut low_slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut low_bitmap = [0u64; 1];
        let high_zone = BuddyZone::new(
            BuddyZoneClass::new(5),
            allocator(0x1_0000, 8, &mut high_slots, &mut high_bitmap),
        );
        let low_zone = BuddyZone::new(
            BuddyZoneClass::new(5),
            allocator(0x8000, 8, &mut low_slots, &mut low_bitmap),
        );
        let mut zones = [high_zone, low_zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        let allocation = manager.allocate(2, None).unwrap().unwrap();
        assert_eq!(allocation.physical_start(), 0x8000);
        manager.free(allocation).unwrap();
    }

    #[test]
    fn zone_manager_rejects_an_empty_zone_list() {
        let mut zones: [BuddyZone<'static>; 0] = [];
        assert_eq!(
            BuddyZoneManager::new(&mut zones).err(),
            Some(BuddyZoneManagerError::NoZones)
        );
    }

    #[test]
    fn zone_manager_skips_a_metadata_exhausted_zone() {
        let mut small_slots = [BuddyFreeBlockSlot::EMPTY; 2];
        let mut small_bitmap = [0u64; 1];
        let mut large_slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut large_bitmap = [0u64; 1];
        let small_zone = BuddyZone::new(
            BuddyZoneClass::new(7),
            allocator(0x8000, 8, &mut small_slots, &mut small_bitmap),
        );
        let large_zone = BuddyZone::new(
            BuddyZoneClass::new(7),
            allocator(0x1_0000, 8, &mut large_slots, &mut large_bitmap),
        );
        let mut zones = [small_zone, large_zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        let allocation = manager
            .allocate(0, Some(BuddyZoneClass::new(7)))
            .unwrap()
            .unwrap();
        assert_eq!(allocation.physical_start(), 0x1_0000);
        manager.free(allocation).unwrap();
        assert_eq!(manager.allocated_frames(), Some(0));
    }

    #[test]
    fn zone_manager_rejects_mixed_frame_sizes() {
        let mut slots_a = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap_a = [0u64; 1];
        let mut slots_b = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap_b = [0u64; 1];
        let zone_a = BuddyZone::new(
            BuddyZoneClass::new(1),
            allocator(0x8000, 8, &mut slots_a, &mut bitmap_a),
        );
        let frame_size_8k = FrameSize::new(8192).unwrap();
        // SAFETY: this synthetic zone is disjoint from zone_a and has its own
        // metadata workspaces; the test only validates manager compatibility.
        let allocator_b =
            unsafe { BuddyAllocator::new(0x2_0000, frame_size_8k, 8, &mut slots_b, &mut bitmap_b) }
                .unwrap();
        let zone_b = BuddyZone::new(BuddyZoneClass::new(2), allocator_b);
        let mut zones = [zone_a, zone_b];
        assert_eq!(
            BuddyZoneManager::new(&mut zones).err(),
            Some(BuddyZoneManagerError::FrameSizeMismatch)
        );
    }

    #[test]
    fn zone_manager_reports_missing_classes_and_invalid_orders() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let zone = BuddyZone::new(
            BuddyZoneClass::new(3),
            allocator(0x8000, 8, &mut slots, &mut bitmap),
        );
        let mut zones = [zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        assert!(manager
            .allocate(0, Some(BuddyZoneClass::new(4)))
            .unwrap()
            .is_none());
        assert_eq!(
            manager.allocate(4, Some(BuddyZoneClass::new(3))).err(),
            Some(BuddyAllocatorError::InvalidOrder)
        );
    }

    #[test]
    fn address_limited_allocation_never_uses_a_zone_above_the_exclusive_limit() {
        let mut low_slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut low_bitmap = [0u64; 1];
        let mut high_slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut high_bitmap = [0u64; 1];

        let low_zone = BuddyZone::new(
            BuddyZoneClass::new(10),
            allocator(0x4000, 4, &mut low_slots, &mut low_bitmap),
        );
        let high_zone = BuddyZone::new(
            BuddyZoneClass::new(12),
            allocator(0x1_0000, 4, &mut high_slots, &mut high_bitmap),
        );
        let mut zones = [low_zone, high_zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        for expected in [0x4000, 0x5000, 0x6000, 0x7000] {
            let allocation = manager
                .allocate_below_address_limit(0, 0x8000)
                .unwrap()
                .expect("low-address zone has a free frame");
            assert_eq!(allocation.physical_start(), expected);
            // Dropping the move-only token intentionally leaves the frame
            // allocated, exhausting the low-address zone for this test.
        }

        assert!(manager
            .allocate_below_address_limit(0, 0x8000)
            .unwrap()
            .is_none());

        let high_allocation = manager
            .allocate_below_address_limit(0, 0x1_4000)
            .unwrap()
            .expect("the wider exclusive limit admits the high zone");
        assert_eq!(high_allocation.physical_start(), 0x1_0000);
    }

    #[test]
    fn address_limit_and_zone_class_constraints_are_applied_together() {
        let mut low_slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut low_bitmap = [0u64; 1];
        let mut high_slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut high_bitmap = [0u64; 1];

        let low_zone = BuddyZone::new(
            BuddyZoneClass::new(10),
            allocator(0x4000, 4, &mut low_slots, &mut low_bitmap),
        );
        let high_zone = BuddyZone::new(
            BuddyZoneClass::new(12),
            allocator(0x1_0000, 4, &mut high_slots, &mut high_bitmap),
        );
        let mut zones = [low_zone, high_zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        assert!(manager
            .allocate_with_constraints(0, Some(BuddyZoneClass::new(12)), Some(0x8000))
            .unwrap()
            .is_none());

        let allocation = manager
            .allocate_with_constraints(0, Some(BuddyZoneClass::new(12)), Some(0x1_4000))
            .unwrap()
            .unwrap();
        assert_eq!(allocation.physical_start(), 0x1_0000);
        manager.free(allocation).unwrap();
    }

    #[test]
    fn address_limit_is_exclusive_and_zone_end_must_not_exceed_it() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let zone = BuddyZone::new(
            BuddyZoneClass::new(1),
            allocator(0x4000, 4, &mut slots, &mut bitmap),
        );
        let mut zones = [zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        assert!(manager
            .allocate_below_address_limit(0, 0x7fff)
            .unwrap()
            .is_none());

        let allocation = manager
            .allocate_below_address_limit(0, 0x8000)
            .unwrap()
            .unwrap();
        assert_eq!(allocation.physical_start(), 0x4000);
        manager.free(allocation).unwrap();
    }

    #[test]
    fn dma_constraint_builder_rejects_invalid_alignment_boundary_and_limits() {
        assert_eq!(
            DmaAllocationConstraints::new().with_alignment_bytes(0),
            Err(DmaConstraintError::InvalidAlignment)
        );
        assert_eq!(
            DmaAllocationConstraints::new().with_alignment_bytes(3000),
            Err(DmaConstraintError::InvalidAlignment)
        );
        assert_eq!(
            DmaAllocationConstraints::new().with_boundary_bytes(0),
            Err(DmaConstraintError::InvalidBoundary)
        );
        assert_eq!(
            DmaAllocationConstraints::new().with_boundary_bytes(6000),
            Err(DmaConstraintError::InvalidBoundary)
        );
        assert_eq!(
            DmaAllocationConstraints::new().with_max_address_exclusive(0),
            Err(DmaConstraintError::InvalidAddressLimit)
        );
        assert_eq!(
            DmaAllocationConstraints::new().with_max_allocation_bytes(0),
            Err(DmaConstraintError::InvalidMaximumAllocationBytes)
        );
    }

    #[test]
    fn allocator_dma_alignment_skips_unaligned_free_blocks() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 24];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x1_0000, 16, &mut slots, &mut bitmap);

        let first = buddy.allocate(0).unwrap().unwrap();
        assert_eq!(first.physical_start(), 0x1_0000);
        let requirements = DmaAllocationConstraints::new()
            .with_alignment_bytes(0x4000)
            .unwrap();
        let aligned = buddy
            .allocate_with_dma_constraints(0, requirements)
            .unwrap()
            .unwrap();
        assert_eq!(aligned.physical_start(), 0x1_4000);
        assert_eq!(aligned.physical_start() % 0x4000, 0);

        buddy.free(aligned).unwrap();
        buddy.free(first).unwrap();
        assert_eq!(buddy.free_frames(), 16);
    }

    #[test]
    fn allocator_dma_address_limit_applies_to_the_allocation_end() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 24];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x1_0000, 16, &mut slots, &mut bitmap);
        let requirements = DmaAllocationConstraints::new()
            .with_max_address_exclusive(0x1_4000)
            .unwrap();

        for expected in [0x1_0000, 0x1_1000, 0x1_2000, 0x1_3000] {
            let allocation = buddy
                .allocate_with_dma_constraints(0, requirements)
                .unwrap()
                .expect("one frame below the exclusive address limit remains");
            assert_eq!(allocation.physical_start(), expected);
            assert_eq!(allocation.physical_start() + 0x1000 <= 0x1_4000, true);
            // Dropping the move-only token intentionally keeps this test frame
            // allocated so the next request advances to the next free frame.
        }
        assert!(buddy
            .allocate_with_dma_constraints(0, requirements)
            .unwrap()
            .is_none());
    }

    #[test]
    fn allocator_dma_boundary_and_maximum_size_are_enforced() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 16];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x1_0000, 8, &mut slots, &mut bitmap);

        let small_boundary = DmaAllocationConstraints::new()
            .with_boundary_bytes(0x1000)
            .unwrap();
        assert!(buddy
            .allocate_with_dma_constraints(1, small_boundary)
            .unwrap()
            .is_none());

        let maximum_one_frame = DmaAllocationConstraints::new()
            .with_max_allocation_bytes(0x1000)
            .unwrap();
        assert!(buddy
            .allocate_with_dma_constraints(1, maximum_one_frame)
            .unwrap()
            .is_none());

        let valid = DmaAllocationConstraints::new()
            .with_boundary_bytes(0x2000)
            .unwrap()
            .with_max_allocation_bytes(0x2000)
            .unwrap();
        let allocation = buddy
            .allocate_with_dma_constraints(1, valid)
            .unwrap()
            .unwrap();
        assert_eq!(allocation.physical_start(), 0x1_0000);
        assert_eq!(allocation.frame_count(), 2);
        assert_eq!(
            allocation.physical_start() % 0x2000 + 0x2000 <= 0x2000,
            true
        );
        buddy.free(allocation).unwrap();
    }

    #[test]
    fn manager_dma_constraints_combine_class_and_allocation_level_address_limit() {
        let mut low_slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut low_bitmap = [0u64; 1];
        let mut high_slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut high_bitmap = [0u64; 1];
        let low_zone = BuddyZone::new(
            BuddyZoneClass::new(10),
            allocator(0x1_0000, 4, &mut low_slots, &mut low_bitmap),
        );
        let high_zone = BuddyZone::new(
            BuddyZoneClass::new(12),
            allocator(0x2_0000, 4, &mut high_slots, &mut high_bitmap),
        );
        let mut zones = [low_zone, high_zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();

        let requirements = DmaAllocationConstraints::new()
            .with_alignment_bytes(0x1000)
            .unwrap()
            .with_boundary_bytes(0x1000)
            .unwrap()
            .with_max_address_exclusive(0x2_1000)
            .unwrap()
            .with_max_allocation_bytes(0x1000)
            .unwrap();
        let allocation = manager
            .allocate_with_dma_constraints(0, Some(BuddyZoneClass::new(12)), requirements)
            .unwrap()
            .expect("the first frame of the high zone ends exactly at the limit");
        assert_eq!(allocation.physical_start(), 0x2_0000);
        manager.free(allocation).unwrap();
        assert_eq!(manager.allocated_frames(), Some(0));
    }

    #[test]
    fn manager_dma_constraints_rejects_allocations_that_cross_address_limit() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let zone = BuddyZone::new(
            BuddyZoneClass::new(4),
            allocator(0x1_0000, 4, &mut slots, &mut bitmap),
        );
        let mut zones = [zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();
        let requirements = DmaAllocationConstraints::new()
            .with_max_address_exclusive(0x1_1800)
            .unwrap();

        assert!(manager
            .allocate_with_dma_constraints(1, None, requirements)
            .unwrap()
            .is_none());
        let allocation = manager
            .allocate_with_dma_constraints(0, None, requirements)
            .unwrap()
            .unwrap();
        assert_eq!(allocation.physical_start(), 0x1_0000);
        manager.free(allocation).unwrap();
    }

    #[test]
    fn zone_range_overlap_predicate_handles_adjacent_and_nested_ranges() {
        assert!(!ranges_overlap(0x1000, 0x3000, 0x3000, 0x5000));
        assert!(ranges_overlap(0x1000, 0x5000, 0x3000, 0x7000));
        assert!(ranges_overlap(0x1000, 0x7000, 0x2000, 0x3000));
        assert!(!ranges_overlap(0x1000, 0x2000, 0x3000, 0x4000));
    }
}
