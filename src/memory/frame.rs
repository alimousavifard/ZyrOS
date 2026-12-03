//! Platform-neutral physical-frame ownership and reuse.
//!
//! The allocator works with ZyrOS memory-region descriptions and a caller-
//! supplied metadata workspace. It does not map, clear, or dereference frames.

use core::marker::PhantomData;

use super::map::MemoryRegionSource;

/// Size of one physical allocation unit, expressed in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSize(u64);

impl FrameSize {
    /// Create a frame size. Frame sizes must be non-zero powers of two.
    pub fn new(bytes: u64) -> Result<Self, FrameAllocatorError> {
        if bytes != 0 && (bytes & (bytes - 1)) == 0 {
            Ok(Self(bytes))
        } else {
            Err(FrameAllocatorError::InvalidFrameSize)
        }
    }

    pub const fn bytes(self) -> u64 {
        self.0
    }
}

/// An owned physical-frame token.
///
/// This token is deliberately not `Copy` or `Clone`. Returning it to the
/// allocator consumes the token, preventing ordinary safe Rust code from
/// releasing the same token twice.
#[must_use = "a physical frame remains allocated until returned to its allocator"]
#[derive(Debug, PartialEq, Eq)]
pub struct PhysicalFrame<'a> {
    start_address: u64,
    allocator_id: usize,
    _lifetime: PhantomData<&'a ()>,
}

impl<'a> PhysicalFrame<'a> {
    pub const fn start_address(&self) -> u64 {
        self.start_address
    }
}

/// Errors detected while preparing or using the physical-frame allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAllocatorError {
    InvalidFrameSize,
    InvalidMemoryRegion,
    AddressOverflow,
    FrameCountOverflow,
    NoUsableFrames,
    InvalidFrameAddress,
    FrameNotAllocatable,
    FrameNotIssued,
    FrameNotAllocated,
    FrameAlreadyFree,
    FrameFromDifferentAllocator,
    FreeStorageFull,
}

impl FrameAllocatorError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidFrameSize => "frame size must be a non-zero power of two",
            Self::InvalidMemoryRegion => "memory-region source returned an invalid entry",
            Self::AddressOverflow => "physical memory range overflows the address space",
            Self::FrameCountOverflow => "physical frame count overflows",
            Self::NoUsableFrames => "memory map contains no allocatable usable frames",
            Self::InvalidFrameAddress => "physical frame address is zero or misaligned",
            Self::FrameNotAllocatable => "physical frame is outside usable memory",
            Self::FrameNotIssued => "physical frame was not issued by this allocator",
            Self::FrameNotAllocated => "physical frame is not currently allocated",
            Self::FrameAlreadyFree => "physical frame is already in the reuse workspace",
            Self::FrameFromDifferentAllocator => "physical frame belongs to a different allocator",
            Self::FreeStorageFull => "frame reuse workspace is full",
        }
    }
}

/// A failed release returns the original ownership token to the caller.
#[must_use = "handle the failed release and retain its returned frame token"]
#[derive(Debug)]
pub struct FrameFreeError<'a> {
    reason: FrameAllocatorError,
    frame: PhysicalFrame<'a>,
}

impl<'a> FrameFreeError<'a> {
    pub const fn reason(&self) -> FrameAllocatorError {
        self.reason
    }

    pub fn into_frame(self) -> PhysicalFrame<'a> {
        self.frame
    }
}

/// An allocation-free physical-frame allocator with bounded reuse.
///
/// `free_storage` is caller-owned metadata storage. Its length determines how
/// many released frames can be held for reuse. If it is full, `free_frame`
/// returns the still-owned frame token alongside `FreeStorageFull`.
///
/// The allocator returns physical addresses only. It does not map, clear,
/// dereference, or reclaim the memory it manages.
pub struct PhysicalFrameAllocator<'a, S: MemoryRegionSource + ?Sized> {
    memory_map: &'a S,
    frame_size: FrameSize,
    region_index: usize,
    next_address: u64,
    total_frames: u64,
    issued_frames: u64,
    allocated_frames: u64,
    free_storage: &'a mut [u64],
    free_count: usize,
    allocator_id: usize,
}

impl<'a, S: MemoryRegionSource + ?Sized> PhysicalFrameAllocator<'a, S> {
    /// Prepare the allocator without allocating or modifying physical memory.
    ///
    /// The memory-map source is borrowed immutably because allocation only
    /// reads its validated region descriptions. The caller supplies a mutable
    /// reusable-frame metadata workspace. An empty workspace is valid but
    /// disables frame release/reuse.
    pub fn new(
        memory_map: &'a S,
        frame_size: FrameSize,
        free_storage: &'a mut [u64],
    ) -> Result<Self, FrameAllocatorError> {
        let size = frame_size.bytes();
        let mut total_frames = 0u64;
        let mut previous_end = 0u64;

        for index in 0..memory_map.region_count() {
            let region = memory_map
                .region_at(index)
                .ok_or(FrameAllocatorError::InvalidMemoryRegion)?;

            if region.length == 0 {
                return Err(FrameAllocatorError::InvalidMemoryRegion);
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;

            if index > 0 && region.base < previous_end {
                return Err(FrameAllocatorError::InvalidMemoryRegion);
            }
            previous_end = region_end;

            if !region.kind.is_usable() {
                continue;
            }

            let start = align_up(region.base.max(size), size)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let end = align_down(region_end, size);

            if start >= end {
                continue;
            }

            let frames_in_region = (end - start) / size;
            total_frames = total_frames
                .checked_add(frames_in_region)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;
        }

        if total_frames == 0 {
            return Err(FrameAllocatorError::NoUsableFrames);
        }

        let allocator_id = free_storage.as_mut_ptr() as usize;

        Ok(Self {
            memory_map,
            frame_size,
            region_index: 0,
            next_address: 0,
            total_frames,
            issued_frames: 0,
            allocated_frames: 0,
            free_storage,
            free_count: 0,
            allocator_id,
        })
    }

    /// Allocate a physical frame, preferring a previously released frame.
    ///
    /// Returns `Ok(None)` when every eligible frame has been issued and none
    /// is waiting in the reuse workspace.
    pub fn allocate_frame(
        &mut self,
    ) -> Result<Option<PhysicalFrame<'a>>, FrameAllocatorError> {
        if self.free_count > 0 {
            let address = self.free_storage[self.free_count - 1];
            let allocated_frames = self
                .allocated_frames
                .checked_add(1)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;

            self.free_count -= 1;
            self.allocated_frames = allocated_frames;

            return Ok(Some(PhysicalFrame {
                start_address: address,
                allocator_id: self.allocator_id,
                _lifetime: PhantomData,
            }));
        }

        if self.issued_frames >= self.total_frames {
            return Ok(None);
        }

        let size = self.frame_size.bytes();

        while self.region_index < self.memory_map.region_count() {
            let region = self
                .memory_map
                .region_at(self.region_index)
                .ok_or(FrameAllocatorError::InvalidMemoryRegion)?;

            if !region.kind.is_usable() {
                self.region_index += 1;
                self.next_address = 0;
                continue;
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;

            let start = align_up(region.base.max(size), size)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let end = align_down(region_end, size);
            let candidate = if self.next_address == 0 {
                start
            } else {
                self.next_address.max(start)
            };

            if candidate < end {
                let next_address = candidate
                    .checked_add(size)
                    .ok_or(FrameAllocatorError::AddressOverflow)?;
                let issued_frames = self
                    .issued_frames
                    .checked_add(1)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;
                let allocated_frames = self
                    .allocated_frames
                    .checked_add(1)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;

                self.next_address = next_address;
                self.issued_frames = issued_frames;
                self.allocated_frames = allocated_frames;

                return Ok(Some(PhysicalFrame {
                    start_address: candidate,
                    allocator_id: self.allocator_id,
                    _lifetime: PhantomData,
                }));
            }

            self.region_index += 1;
            self.next_address = 0;
        }

        Ok(None)
    }

    /// Return an owned frame token to this allocator for later reuse.
    ///
    /// On failure, the original token is returned inside `FrameFreeError`.
    /// The caller must only release a frame when it has stopped using the
    /// frame and removed every mapping or alias to it.
    pub fn free_frame(
        &mut self,
        frame: PhysicalFrame<'a>,
    ) -> Result<(), FrameFreeError<'a>> {
        let address = frame.start_address;

        if frame.allocator_id != self.allocator_id {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::FrameFromDifferentAllocator,
                frame,
            });
        }

        if address == 0 || address % self.frame_size.bytes() != 0 {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::InvalidFrameAddress,
                frame,
            });
        }

        match self.validate_issued_frame(address) {
            Ok(()) => {}
            Err(reason) => return Err(FrameFreeError { reason, frame }),
        }

        if self.free_storage[..self.free_count].contains(&address) {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::FrameAlreadyFree,
                frame,
            });
        }

        if self.free_count >= self.free_storage.len() {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::FreeStorageFull,
                frame,
            });
        }

        let allocated_frames = match self.allocated_frames.checked_sub(1) {
            Some(count) => count,
            None => {
                return Err(FrameFreeError {
                    reason: FrameAllocatorError::FrameNotAllocated,
                    frame,
                });
            }
        };

        self.free_storage[self.free_count] = address;
        self.free_count += 1;
        self.allocated_frames = allocated_frames;
        Ok(())
    }

    fn validate_issued_frame(&self, address: u64) -> Result<(), FrameAllocatorError> {
        let size = self.frame_size.bytes();

        for index in 0..self.memory_map.region_count() {
            let region = self
                .memory_map
                .region_at(index)
                .ok_or(FrameAllocatorError::InvalidMemoryRegion)?;

            if !region.kind.is_usable() {
                continue;
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let start = align_up(region.base.max(size), size)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let end = align_down(region_end, size);
            let frame_end = address
                .checked_add(size)
                .ok_or(FrameAllocatorError::InvalidFrameAddress)?;

            if address < start || frame_end > end {
                continue;
            }

            let was_issued = index < self.region_index
                || (index == self.region_index
                    && self.next_address != 0
                    && address < self.next_address);

            return if was_issued {
                Ok(())
            } else {
                Err(FrameAllocatorError::FrameNotIssued)
            };
        }

        Err(FrameAllocatorError::FrameNotAllocatable)
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    pub const fn total_frames(&self) -> u64 {
        self.total_frames
    }

    /// Number of frames currently held by callers.
    pub const fn allocated_frames(&self) -> u64 {
        self.allocated_frames
    }

    /// Number of frames available, including never-issued and reusable frames.
    pub const fn remaining_frames(&self) -> u64 {
        self.total_frames - self.allocated_frames
    }

    /// Number of released frames currently waiting in the reuse workspace.
    pub const fn reusable_frames(&self) -> usize {
        self.free_count
    }

    /// Number of distinct frames issued from the memory map so far.
    pub const fn issued_frames(&self) -> u64 {
        self.issued_frames
    }
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    let mask = alignment - 1;
    value.checked_add(mask).map(|value| value & !mask)
}

fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}
