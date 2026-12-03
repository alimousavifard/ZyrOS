//! Small platform-neutral memory primitives.

pub mod address_space;
pub mod frame;
pub mod map;
pub mod reservation;
pub mod virtual_memory;

pub use address_space::{
    AddressSpaceError, AddressSpaceId, AddressSpaceInfo, AddressSpaceRecordHandle,
    AddressSpaceRegistry, AddressSpaceSlot, AddressSpaceState,
};
pub use frame::{
    FrameAllocatorError, FrameSize, PhysicalFrame, PhysicalFrameAllocator,
};
pub use map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};
pub use reservation::{
    MemoryReservation, MemoryReservationError, MemoryReservationId,
    MemoryReservationKind, MemoryReservationOwner, MemoryReservationRegistry,
    MemoryReservationSlot, MemoryReservationSource, ReservationLifetime,
};

pub use virtual_memory::{
    PageMapping, PagePermissions, PageSize, PhysicalAddress, VirtualAddress,
    VirtualMemoryError,
};
