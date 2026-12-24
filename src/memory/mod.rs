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
pub use buddy::{
    BuddyAllocation, BuddyAllocator, BuddyAllocatorError, BuddyFreeBlockSlot, BuddyFreeError,
    BuddyZone, BuddyZoneClass, BuddyZoneManager, BuddyZoneManagerError,
};
pub use frame::{
    BuddyZoneClaimError, FrameAllocatorError, FrameFreeError, FrameSize, PhysicalFrame,
    PhysicalFrameAccounting, PhysicalFrameAllocator, PhysicalFrameHandoffError,
    PhysicalFrameHandoffFailure, PhysicalMemoryDomain, PhysicalMemoryDomainOwner,
    PhysicalMemoryHandoffDomain, PreparedClaimedBuddyAllocator, PreparedClaimedBuddyZoneManager,
    PreparedClaimedBuddyZoneManagerError,
};
pub use map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};
pub use reclaim::{BootloaderReclaimEvidence, BootloaderReclaimMap};
pub use reservation::{
    MemoryReservation, MemoryReservationError, MemoryReservationId, MemoryReservationKind,
    MemoryReservationOwner, MemoryReservationRegistry, MemoryReservationSlot,
    MemoryReservationSource, ReservationLifetime,
};
pub use shared_frame::{
    SharedPhysicalFrameError, SharedPhysicalFrameInfo, SharedPhysicalFrameRef,
    SharedPhysicalFrameRegistrationError, SharedPhysicalFrameRegistry, SharedPhysicalFrameRelease,
    SharedPhysicalFrameReleaseError, SharedPhysicalFrameSlot,
};
pub use virtual_memory::{
    PageMapping, PagePermissions, PageSize, PhysicalAddress, VirtualAddress, VirtualMemoryError,
};
pub use zyros_memory_core::{
    PhysicalFrameBackend, PhysicalFrameBackendAccounting, PhysicalFrameBackendAuditError,
    PhysicalFrameReleaseFailure, PhysicalFrameToken,
};

pub use zyros_memory_core::{
    ClaimedBuddyPhysicalFrame, ClaimedBuddyPhysicalFrameFreeError, ClaimedBuddyZoneAllocation,
    ClaimedBuddyZoneManager, MemoryMapZonePlanner, MemoryZoneClassPolicy, MemoryZonePlan,
    MemoryZonePlanError, MemoryZonePlanSummary,
};

#[cfg(feature = "qemu-runtime-memory-telemetry")]
pub use zyros_memory_core::{BuddyRuntimeTelemetry, PhysicalFrameRuntimeTelemetry};
