//! Small platform-neutral memory primitives.

pub mod address_space;
pub mod frame;
pub mod map;
pub mod reservation;
pub mod shared_frame;
pub mod reclaim;
pub mod virtual_memory;

pub use address_space::{
    AddressSpaceError, AddressSpaceId, AddressSpaceInfo, AddressSpaceRecordHandle,
    AddressSpaceRegistry, AddressSpaceSlot, AddressSpaceState,
};
pub use frame::{
    FrameAllocatorError, FrameSize, PhysicalFrame, PhysicalFrameAllocator,
    PhysicalMemoryDomain, PhysicalMemoryDomainOwner,
};
pub use map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};
pub use reclaim::{BootloaderReclaimEvidence, BootloaderReclaimMap};
pub use reservation::{
    MemoryReservationError, MemoryReservationKind, MemoryReservationOwner,
    MemoryReservationRegistry, MemoryReservationSlot, MemoryReservationSource,
    ReservationLifetime,
};

pub use shared_frame::{
    SharedPhysicalFrameError, SharedPhysicalFrameInfo, SharedPhysicalFrameRef,
    SharedPhysicalFrameRegistry, SharedPhysicalFrameRelease,
    SharedPhysicalFrameReleaseError, SharedPhysicalFrameRegistrationError,
    SharedPhysicalFrameSlot,
};

pub use virtual_memory::{
    PageMapping, PagePermissions, PageSize, PhysicalAddress, VirtualAddress,
    VirtualMemoryError,
};
