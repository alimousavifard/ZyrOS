//! Small physical frame allocator independent of any boot protocol or CPU.
//!
//! The caller supplies a validated MemoryRegionSource and the frame granularity
//! selected by the active architecture backend. This milestone remains
//! monotonic: frames are handed out but are not freed, mapped, cleared, or
//! dereferenced.

use super::map::MemoryRegionSource;

/// Size of one physical allocation unit, expressed in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSize(u64);

impl FrameSize {
    /// Create a frame size. Physical frame sizes must be non-zero powers of two.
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

/// A physical frame. Its address is not a dereferenceable virtual pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalFrame {
    pub start_address: u64,
}

/// Errors detected while preparing or using the early physical frame allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAllocatorError {
    InvalidFrameSize,
    InvalidMemoryRegion,
    AddressOverflow,
    FrameCountOverflow,
    NoUsableFrames,
}

impl FrameAllocatorError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidFrameSize => "frame size must be a non-zero power of two",
            Self::InvalidMemoryRegion => "memory-region source returned an invalid entry",
            Self::AddressOverflow => "physical memory range overflows the address space",
            Self::FrameCountOverflow => "usable physical frame count overflows",
            Self::NoUsableFrames => "memory map contains no allocatable usable frames",
        }
    }
}

/// A simple allocation-free, monotonic physical frame allocator.
///
/// It knows only the ZyrOS MemoryRegionSource contract. It does not know
/// whether regions came from Limine, firmware, a hypervisor, or another source.
/// Only regions classified as `MemoryRegionKind::Usable` are eligible.
///
/// The frame granularity is supplied by the architecture backend. This avoids
/// embedding x86-64's 4 KiB base-page assumption in the generic memory core.
pub struct PhysicalFrameAllocator<'a, S: MemoryRegionSource + ?Sized> {
    memory_map: &'a S,
    frame_size: FrameSize,
    region_index: usize,
    next_address: u64,
    total_frames: u64,
    allocated_frames: u64,
}

impl<'a, S: MemoryRegionSource + ?Sized> PhysicalFrameAllocator<'a, S> {
    /// Prepare the allocator without allocating or modifying physical memory.
    pub fn new(
        memory_map: &'a S,
        frame_size: FrameSize,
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

        Ok(Self {
            memory_map,
            frame_size,
            region_index: 0,
            next_address: 0,
            total_frames,
            allocated_frames: 0,
        })
    }

    /// Allocate the next physical frame.
    ///
    /// Returns `Ok(None)` when all eligible frames have been handed out.
    /// The returned address must not be dereferenced as a virtual pointer.
    pub fn allocate_frame(
        &mut self,
    ) -> Result<Option<PhysicalFrame>, FrameAllocatorError> {
        if self.allocated_frames >= self.total_frames {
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
                let allocated_frames = self
                    .allocated_frames
                    .checked_add(1)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;

                self.next_address = next_address;
                self.allocated_frames = allocated_frames;

                return Ok(Some(PhysicalFrame {
                    start_address: candidate,
                }));
            }

            self.region_index += 1;
            self.next_address = 0;
        }

        Ok(None)
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    pub const fn total_frames(&self) -> u64 {
        self.total_frames
    }

    pub const fn allocated_frames(&self) -> u64 {
        self.allocated_frames
    }

    pub const fn remaining_frames(&self) -> u64 {
        self.total_frames - self.allocated_frames
    }
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    let mask = alignment - 1;
    value.checked_add(mask).map(|value| value & !mask)
}

fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}
