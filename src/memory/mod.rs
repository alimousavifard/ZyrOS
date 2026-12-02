//! Small platform-neutral memory primitives.

pub mod frame;
pub mod map;
pub mod virtual_memory;

pub use frame::{
    FrameAllocatorError, FrameSize, PhysicalFrame, PhysicalFrameAllocator,
};
pub use map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};

pub use virtual_memory::{
    PageMapping, PagePermissions, PageSize, PhysicalAddress, VirtualAddress,
    VirtualMemoryError,
};
