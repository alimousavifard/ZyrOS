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
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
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
/// Initialize every unused slot with [`BuddyFreeBlockSlot::EMPTY`]. The block
/// representation is private so callers cannot forge or mutate allocator state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuddyFreeBlockSlot {
    block: Option<FreeBlock>,
}

impl BuddyFreeBlockSlot {
    pub const EMPTY: Self = Self { block: None };
}

/// Errors detected while constructing or using a buddy allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuddyAllocatorError {
    InvalidBaseAddress,
    InvalidFrameCount,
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
            Self::RegionSizeOverflow => "buddy zone byte length overflows",
            Self::RegionEndOverflow => "buddy zone end address overflows",
            Self::MisalignedRegion => "buddy zone base is not aligned to its full size",
            Self::BitmapTooSmall => "buddy allocation bitmap does not cover every frame",
            Self::FreeListTooSmall => {
                "buddy free-block workspace must contain at least one slot"
            }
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
        if base_address % zone_bytes != 0 {
            return Err(BuddyAllocatorError::MisalignedRegion);
        }

        let bitmap_words_u64 = frame_count
            .checked_add(63)
            .ok_or(BuddyAllocatorError::BitmapTooSmall)?
            / 64;
        let bitmap_words = usize::try_from(bitmap_words_u64)
            .map_err(|_| BuddyAllocatorError::BitmapTooSmall)?;
        if allocation_bitmap.len() < bitmap_words {
            return Err(BuddyAllocatorError::BitmapTooSmall);
        }

        let allocator_id =
            next_allocator_id().ok_or(BuddyAllocatorError::AllocatorIdExhausted)?;
        for slot in free_blocks.iter_mut() {
            slot.block = None;
        }
        allocation_bitmap.fill(0);
        free_blocks[0].block = Some(FreeBlock {
            start_frame: 0,
            order: frame_count.trailing_zeros() as u8,
        });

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
        })
    }

    /// Allocate the smallest available block whose order is at least `order`.
    ///
    /// Returns `Ok(None)` when no free block can satisfy the request. Metadata
    /// exhaustion is reported before any free-list or bitmap state is changed.
    pub fn allocate(
        &mut self,
        order: u8,
    ) -> Result<Option<BuddyAllocation<'a>>, BuddyAllocatorError> {
        if order > self.max_order {
            return Err(BuddyAllocatorError::InvalidOrder);
        }

        let mut selected_index = None;
        let mut selected_order = u8::MAX;
        let mut occupied = 0usize;
        for (index, slot) in self.free_blocks.iter().enumerate() {
            if let Some(block) = slot.block {
                occupied += 1;
                if block.order >= order && block.order < selected_order {
                    selected_index = Some(index);
                    selected_order = block.order;
                }
            }
        }

        let Some(selected_index) = selected_index else {
            return Ok(None);
        };

        let selected = self.free_blocks[selected_index]
            .block
            .ok_or(BuddyAllocatorError::CorruptMetadata)?;
        if selected.order > self.max_order {
            return Err(BuddyAllocatorError::CorruptMetadata);
        }
        let selected_frame_count = 1u64
            .checked_shl(selected.order as u32)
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
        let split_count = (selected.order - order) as usize;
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
                if slot.block.is_none() && next_slot < split_count {
                    split_slots[next_slot] = index;
                    next_slot += 1;
                }
            }
            if next_slot != split_count {
                return Err(BuddyAllocatorError::MetadataFull);
            }

            let mut split_order = selected.order;
            for split_index in 0..split_count {
                split_order -= 1;
                split_starts[split_index] = selected
                    .start_frame
                    .checked_add(1u64 << split_order)
                    .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            }
        }

        self.free_blocks[selected_index].block = None;
        for split_index in 0..split_count {
            self.free_blocks[split_slots[split_index]].block = Some(FreeBlock {
                start_frame: split_starts[split_index],
                order: selected.order - (split_index as u8) - 1,
            });
        }

        self.set_bitmap_range(selected.start_frame, allocated_frame_count, true);
        self.allocated_frames = next_allocated_frames;
        self.allocated_blocks = next_allocated_blocks;

        Ok(Some(BuddyAllocation {
            physical_start,
            start_frame: selected.start_frame,
            order,
            allocator_id: self.allocator_id,
            _workspace_lifetime: PhantomData,
        }))
    }

    /// Return a block and coalesce every available free buddy up to the zone's
    /// maximum order. A failed operation returns the original ownership token.
    pub fn free(
        &mut self,
        allocation: BuddyAllocation<'a>,
    ) -> Result<(), BuddyFreeError<'a>> {
        if allocation.allocator_id != self.allocator_id {
            return Err(buddy_free_error(
                BuddyAllocatorError::AllocationFromDifferentAllocator,
                allocation,
            ));
        }
        if allocation.order > self.max_order {
            return Err(buddy_free_error(BuddyAllocatorError::InvalidOrder, allocation));
        }

        let block_frames = 1u64 << allocation.order;
        let Some(end_frame) = allocation.start_frame.checked_add(block_frames) else {
            return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation));
        };
        if allocation.start_frame % block_frames != 0 || end_frame > self.frame_count {
            return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation));
        }

        let expected_offset = match allocation
            .start_frame
            .checked_mul(self.frame_size.bytes())
        {
            Some(offset) => offset,
            None => return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation)),
        };
        let expected_address = match self.base_address.checked_add(expected_offset) {
            Some(address) => address,
            None => return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation)),
        };
        if allocation.physical_start != expected_address {
            return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation));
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
            None => return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation)),
        };
        let next_allocated_blocks = match self.allocated_blocks.checked_sub(1) {
            Some(count) => count,
            None => return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation)),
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
                return Err(buddy_free_error(BuddyAllocatorError::CorruptMetadata, allocation));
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
            .position(|slot| slot.block.is_none())
            .or_else(|| (merge_count > 0).then_some(merge_indices[0]));
        let Some(insertion_index) = insertion_index else {
            return Err(buddy_free_error(BuddyAllocatorError::MetadataFull, allocation));
        };

        // All indices were discovered before mutation, so no fallible search
        // or early return remains in the commit portion of the operation.
        for index in merge_indices.iter().take(merge_count) {
            self.free_blocks[*index].block = None;
        }

        self.set_bitmap_range(allocation.start_frame, block_frames, false);
        self.allocated_frames = next_allocated_frames;
        self.allocated_blocks = next_allocated_blocks;
        self.free_blocks[insertion_index].block = Some(FreeBlock {
            start_frame: merged_start,
            order: merged_order,
        });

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

    pub const fn free_frames(&self) -> u64 {
        self.frame_count - self.allocated_frames
    }

    pub const fn max_order(&self) -> u8 {
        self.max_order
    }

    pub fn free_block_count(&self) -> usize {
        self.free_blocks
            .iter()
            .filter(|slot| slot.block.is_some())
            .count()
    }

    pub fn free_metadata_slots(&self) -> usize {
        self.free_blocks
            .iter()
            .filter(|slot| slot.block.is_none())
            .count()
    }

    pub fn largest_free_order(&self) -> Option<u8> {
        self.free_blocks
            .iter()
            .filter_map(|slot| slot.block.map(|block| block.order))
            .max()
    }

    fn find_free_block(&self, start_frame: u64, order: u8) -> Option<usize> {
        self.free_blocks.iter().position(|slot| {
            slot.block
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
    fn constructor_rejects_invalid_zone_and_insufficient_workspaces() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];

        // SAFETY: constructor validation fails before claiming or accessing a
        // physical range; these values are synthetic test inputs.
        assert_eq!(
            unsafe { BuddyAllocator::new(0x8000, frame_size(), 6, &mut slots, &mut bitmap) }
                .err(),
            Some(BuddyAllocatorError::InvalidFrameCount)
        );
        // SAFETY: same as above; the misaligned zone is rejected at creation.
        assert_eq!(
            unsafe { BuddyAllocator::new(0x9000, frame_size(), 8, &mut slots, &mut bitmap) }
                .err(),
            Some(BuddyAllocatorError::MisalignedRegion)
        );
        // SAFETY: same synthetic, exclusively-unused region; only metadata is
        // examined before the insufficient bitmap is rejected.
        assert_eq!(
            unsafe {
                BuddyAllocator::new(
                    0x8000,
                    frame_size(),
                    8,
                    &mut slots,
                    &mut [0u64; 0],
                )
            }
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
}
