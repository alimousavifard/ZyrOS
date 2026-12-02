//! Minimal monotonic physical frame allocator.
//!
//! This milestone allocates 4 KiB physical frames from Limine USABLE regions
//! only. It deliberately does not map, clear, free, or reclaim any frame.

use crate::boot::limine::MEMMAP_USABLE;

use super::map::MemoryMapView;

/// x86-64 base page size used by this early allocator.
pub const PAGE_SIZE: u64 = 4096;

/// A physical 4 KiB frame. This is a physical address, not a dereferenceable
/// virtual pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalFrame {
    pub start_address: u64,
}

/// Errors detected while preparing or using the early physical frame allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAllocatorError {
    InvalidMemoryMapEntry,
    AddressOverflow,
    FrameCountOverflow,
    NoUsableFrames,
}

impl FrameAllocatorError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidMemoryMapEntry => "validated memory-map entry became unreadable",
            Self::AddressOverflow => "physical memory range overflows the address space",
            Self::FrameCountOverflow => "usable physical frame count overflows",
            Self::NoUsableFrames => "memory map contains no allocatable usable frames",
        }
    }
}

/// A deliberately simple, allocation-free, monotonic physical frame allocator.
///
/// It borrows the validated Limine memory map and walks its entries in order.
/// Only `MEMMAP_USABLE` regions are considered. Bootloader-reclaimable, ACPI,
/// reserved, kernel/module, framebuffer, and unknown regions are never used.
///
/// There is no free operation in this milestone. Allocated frames are not
/// mapped or cleared; callers receive physical addresses only.
pub struct PhysicalFrameAllocator<'a> {
    memory_map: &'a MemoryMapView,
    region_index: usize,
    next_address: u64,
    total_frames: u64,
    allocated_frames: u64,
}

impl<'a> PhysicalFrameAllocator<'a> {
    /// Prepare the allocator without allocating or modifying physical memory.
    pub fn new(memory_map: &'a MemoryMapView) -> Result<Self, FrameAllocatorError> {
        let mut total_frames = 0u64;

        for index in 0..memory_map.len() {
            let region = memory_map
                .get(index)
                .ok_or(FrameAllocatorError::InvalidMemoryMapEntry)?;

            if region.kind != MEMMAP_USABLE {
                continue;
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;

            // MemoryMapView has already validated 4 KiB alignment for
            // usable regions, so no additional rounding is required.
            let start = region.base.max(PAGE_SIZE);
            let end = region_end;

            if start >= end {
                continue;
            }

            let frames_in_region = (end - start) / PAGE_SIZE;
            total_frames = total_frames
                .checked_add(frames_in_region)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;
        }

        if total_frames == 0 {
            return Err(FrameAllocatorError::NoUsableFrames);
        }

        Ok(Self {
            memory_map,
            region_index: 0,
            next_address: 0,
            total_frames,
            allocated_frames: 0,
        })
    }

    /// Allocate the next 4 KiB physical frame.
    ///
    /// Returns `Ok(None)` when all usable frames have been handed out.
    /// The returned address must not be dereferenced as a virtual pointer.
    pub fn allocate_frame(
        &mut self,
    ) -> Result<Option<PhysicalFrame>, FrameAllocatorError> {
        if self.allocated_frames >= self.total_frames {
            return Ok(None);
        }

        while self.region_index < self.memory_map.len() {
            let region = self
                .memory_map
                .get(self.region_index)
                .ok_or(FrameAllocatorError::InvalidMemoryMapEntry)?;

            if region.kind != MEMMAP_USABLE {
                self.region_index += 1;
                continue;
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;

            // MemoryMapView has already validated 4 KiB alignment for
            // usable regions, so no additional rounding is required.
            let start = region.base.max(PAGE_SIZE);
            let end = region_end;
            let candidate = if self.next_address == 0 {
                start
            } else {
                self.next_address.max(start)
            };

            if candidate < end {
                let next_address = candidate
                    .checked_add(PAGE_SIZE)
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

