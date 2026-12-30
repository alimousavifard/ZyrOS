// SPDX-License-Identifier: MIT OR Apache-2.0
//! Kernel-facing memory facade.
//!
//! Platform-neutral allocation and mapping primitives are implemented by the
//! standalone `zyros-memory-core` crate. Address-space lifecycle bookkeeping
//! and bootloader-reclaim admission remain kernel-side adapters because they
//! currently participate in architecture-specific destruction and audit flows.

pub mod address_space;
pub mod buddy;
pub mod frame;
#[cfg(any(
    feature = "qemu-kernel-heap-test",
    feature = "qemu-kernel-threads-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-cr3-sustained-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub mod heap;
pub mod map;
pub mod reclaim;
pub mod reservation;
pub mod shared_frame;
pub mod virtual_memory;

pub use address_space::{
    AddressSpaceError, AddressSpaceId, AddressSpaceInfo, AddressSpaceRecordHandle,
    AddressSpaceRegistry, AddressSpaceSlot, AddressSpaceState,
};
pub use buddy::{BuddyFreeBlockSlot, BuddyZoneClass};
pub use frame::{
    BuddyZoneClaimError, FrameAllocatorError, FrameSize, PhysicalFrame, PhysicalFrameAccounting,
    PhysicalFrameAllocator, PhysicalFrameHandoffError, PhysicalMemoryDomain,
    PhysicalMemoryDomainOwner, PhysicalMemoryHandoffDomain, PreparedClaimedBuddyAllocator,
    PreparedClaimedBuddyZoneManager,
};
pub use map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};
pub use reclaim::{BootloaderReclaimEvidence, BootloaderReclaimMap};
pub use reservation::{
    MemoryReservationError, MemoryReservationKind, MemoryReservationOwner,
    MemoryReservationRegistry, MemoryReservationSlot, MemoryReservationSource, ReservationLifetime,
};
pub use shared_frame::{
    SharedPhysicalFrameError, SharedPhysicalFrameRef, SharedPhysicalFrameRegistry,
    SharedPhysicalFrameRelease, SharedPhysicalFrameSlot,
};
pub use virtual_memory::{
    PageMapping, PagePermissions, PageSize, PhysicalAddress, VirtualAddress, VirtualMemoryError,
};
pub use zyros_memory_core::{
    PhysicalFrameBackend, PhysicalFrameBackendAccounting, PhysicalFrameReleaseFailure,
    PhysicalFrameToken,
};

pub use zyros_memory_core::{
    ClaimedBuddyZoneAllocation, ClaimedBuddyZoneManager, MemoryMapZonePlanner,
    MemoryZoneClassPolicy, MemoryZonePlan, MemoryZonePlanError, MemoryZonePlanSummary,
};

#[cfg(feature = "qemu-runtime-memory-telemetry")]
pub use zyros_memory_core::{BuddyRuntimeTelemetry, PhysicalFrameRuntimeTelemetry};
