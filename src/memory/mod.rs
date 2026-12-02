//! Early memory-map inspection and physical frame allocation.

pub mod frame;
pub mod map;

pub use frame::{FrameAllocatorError, PhysicalFrame, PhysicalFrameAllocator, PAGE_SIZE};
pub use map::{MemoryMapError, MemoryMapView};
