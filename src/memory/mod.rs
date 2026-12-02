//! Small platform-neutral memory primitives.

pub mod frame;
pub mod map;

pub use frame::{
    FrameAllocatorError, FrameFreeError, FrameSize, PhysicalFrame, PhysicalFrameAllocator,
};
pub use map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};
