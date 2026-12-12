// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral, allocation-free memory primitives for the ZyrOS kernel.
//!
//! This crate is deliberately `no_std` and does not depend on a boot protocol,
//! CPU architecture, page-table implementation, or operating-system ABI.
//! Platform adapters normalize their memory descriptions into these types and
//! retain responsibility for mapping, zeroing, cache attributes, TLB
//! invalidation, and synchronization.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod backend;
pub mod buddy;
pub mod dma;
pub mod frame;
pub mod map;
pub mod reservation;
pub mod shared_frame;
pub mod virtual_memory;
pub mod zone_planner;

pub use backend::{
    PhysicalFrameBackend, PhysicalFrameBackendAccounting, PhysicalFrameBackendAuditError,
    PhysicalFrameReleaseFailure, PhysicalFrameToken,
};
#[cfg(feature = "qemu-runtime-memory-telemetry")]
pub use buddy::BuddyRuntimeTelemetry;
pub use buddy::{
    BuddyAccounting, BuddyAllocation, BuddyAllocator, BuddyAllocatorError, BuddyAuditError,
    BuddyFreeBlockSlot, BuddyFreeError, BuddyZone, BuddyZoneClass, BuddyZoneManager,
    BuddyZoneManagerError, DmaAllocationConstraints, DmaConstraintError,
};
pub use dma::{
    DmaBuffer, DmaBufferBuildError, DmaBufferError, DmaBufferInfo, DmaBusAddress,
    DmaBusConstraintError, DmaBusConstraints, DmaCpuOwned, DmaDeviceBufferView, DmaDeviceId,
    DmaDeviceOwned, DmaMapRequest, DmaMappingBuildError, DmaMappingError, DmaMappingKind,
    DmaMappingState, DmaMappingStateError, DmaPlatformMapping, DmaPlatformOps,
    DmaPlatformUnmapError, DmaTransferDirection,
};
#[cfg(feature = "qemu-runtime-memory-telemetry")]
pub use frame::PhysicalFrameRuntimeTelemetry;
pub use frame::{
    BuddyZoneClaimError, BuddyZonePlanClaim, BuddyZonePlanClaimSet, ClaimedBuddyAllocation,
    ClaimedBuddyAllocator, ClaimedBuddyFreeError, ClaimedBuddyPhysicalFrame,
    ClaimedBuddyPhysicalFrameFreeError, ClaimedBuddyZoneAccounting, ClaimedBuddyZoneAllocation,
    ClaimedBuddyZoneAuditError, ClaimedBuddyZoneFreeError, ClaimedBuddyZoneManager,
    ClaimedBuddyZoneManagerError, FrameAllocatorError, FrameFreeError, FrameSize, PhysicalFrame,
    PhysicalFrameAccounting, PhysicalFrameAllocator, PhysicalFrameHandoffError,
    PhysicalFrameHandoffFailure, PhysicalMemoryDomain, PhysicalMemoryDomainOwner,
    PhysicalMemoryHandoffDomain, PreparedClaimedBuddyAllocator, PreparedClaimedBuddyZoneManager,
    PreparedClaimedBuddyZoneManagerError,
};
pub use map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};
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
pub use zone_planner::{
    MemoryMapZonePlanner, MemoryZoneAddressClassPolicy, MemoryZoneClassPolicy, MemoryZonePlan,
    MemoryZonePlanError, MemoryZonePlanSummary,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct SingleRegion {
        region: MemoryRegion,
    }

    impl MemoryRegionSource for SingleRegion {
        fn region_count(&self) -> usize {
            1
        }

        fn region_at(&self, index: usize) -> Option<MemoryRegion> {
            (index == 0).then_some(self.region)
        }
    }

    fn usable_region() -> SingleRegion {
        SingleRegion {
            region: MemoryRegion {
                base: 0x1000,
                length: 0x4000,
                kind: MemoryRegionKind::Usable,
            },
        }
    }

    #[test]
    fn page_size_requires_a_nonzero_power_of_two() {
        assert_eq!(PageSize::new(4096).unwrap().bytes(), 4096);
        assert_eq!(PageSize::new(0), Err(VirtualMemoryError::InvalidPageSize));
        assert_eq!(
            PageSize::new(3000),
            Err(VirtualMemoryError::InvalidPageSize)
        );
    }

    #[test]
    fn writable_executable_permissions_are_rejected() {
        assert_eq!(
            PagePermissions::new(true, true, true),
            Err(VirtualMemoryError::WritableExecutable)
        );
        assert_eq!(
            PagePermissions::new(false, false, false),
            Err(VirtualMemoryError::NoPermissions)
        );
    }

    #[test]
    fn page_mapping_checks_alignment_and_translates_within_bounds() {
        let page_size = PageSize::new(4096).unwrap();
        let permissions = PagePermissions::new(true, false, false).unwrap();
        let mapping = PageMapping::new(
            VirtualAddress::new(0x4000),
            PhysicalAddress::new(0x8000),
            page_size,
            permissions,
        )
        .unwrap();

        assert_eq!(
            mapping.physical_address_at(VirtualAddress::new(0x4123)),
            Some(PhysicalAddress::new(0x8123))
        );
        assert_eq!(
            mapping.physical_address_at(VirtualAddress::new(0x5000)),
            None
        );
        assert_eq!(
            PageMapping::new(
                VirtualAddress::new(0x4001),
                PhysicalAddress::new(0x8000),
                page_size,
                permissions,
            ),
            Err(VirtualMemoryError::MisalignedVirtualAddress)
        );
    }

    #[test]
    fn reservations_are_ordered_and_reject_conflicting_owners() {
        let mut slots = [MemoryReservationSlot::EMPTY; 3];
        let mut registry = MemoryReservationRegistry::new(&mut slots);

        registry
            .reserve(
                0x3000,
                0x1000,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Kernel,
                ReservationLifetime::Permanent,
            )
            .unwrap();
        registry
            .reserve(
                0x1000,
                0x1000,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Kernel,
                ReservationLifetime::Permanent,
            )
            .unwrap();

        assert_eq!(registry.reservation_at(0).unwrap().base(), 0x1000);
        assert_eq!(registry.reservation_at(1).unwrap().base(), 0x3000);
        assert_eq!(
            registry.reserve(
                0x1800,
                0x1000,
                MemoryReservationKind::Device,
                MemoryReservationOwner::Device,
                ReservationLifetime::Permanent,
            ),
            Err(MemoryReservationError::ConflictingOwners)
        );
    }

    #[test]
    fn one_shot_memory_domain_claim_can_be_retried_only_before_transfer() {
        let owner = PhysicalMemoryDomainOwner::new();
        // SAFETY: this test uses one stable, ordered, non-overlapping synthetic
        // region and does not create any other owner for the same range.
        let first = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, usable_region()) };
        assert!(first.is_ok());

        // SAFETY: this deliberately attempts a second claim through the same
        // owner; it must be rejected before another allocator can be created.
        let second = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, usable_region()) };
        assert_eq!(
            second.err(),
            Some(FrameAllocatorError::PhysicalMemoryDomainAlreadyClaimed)
        );

        drop(first);
        // SAFETY: the first untransferred claim was dropped, releasing its
        // one-shot claim bit; this is the sole live owner for this test range.
        let retry = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, usable_region()) };
        assert!(retry.is_ok());
    }

    #[test]
    fn allocator_issues_a_frame_from_its_exclusive_domain() {
        let owner = PhysicalMemoryDomainOwner::new();
        // SAFETY: the synthetic region is stable, ordered, and exclusive to
        // this single owner for the duration of the test.
        let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, usable_region()) }
            .expect("exclusive synthetic domain");
        let frame_size = FrameSize::new(4096).unwrap();
        let mut free_storage = [0u64; 2];
        let mut allocator = PhysicalFrameAllocator::new(domain, frame_size, &mut free_storage)
            .expect("allocator construction");

        let frame = allocator
            .allocate_frame()
            .expect("frame allocation")
            .expect("available frame");
        assert_eq!(frame.start_address(), 0x1000);
        assert!(allocator.free_frame(frame).is_ok());
    }

    #[test]
    fn pmm_handoff_refuses_live_tokens_and_returns_the_allocator() {
        let owner = PhysicalMemoryDomainOwner::new();
        // SAFETY: the synthetic region is stable, ordered, and exclusive to
        // this one owner. The test never maps or accesses the physical range.
        let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, usable_region()) }
            .expect("exclusive synthetic domain");
        let frame_size = FrameSize::new(4096).unwrap();
        let mut free_storage = [0u64; 4];
        let mut allocator = PhysicalFrameAllocator::new(domain, frame_size, &mut free_storage)
            .expect("allocator construction");
        let frame = allocator
            .allocate_frame()
            .expect("allocate frame")
            .expect("frame available");

        // SAFETY: the synthetic range has no external mappings, aliases, or
        // device references; the PMM token check is expected to reject the
        // handoff while this one frame token remains outstanding.
        let failure = match unsafe { allocator.into_handoff_domain() } {
            Ok(_) => panic!("handoff must reject an outstanding frame token"),
            Err(failure) => failure,
        };
        assert_eq!(
            failure.reason(),
            PhysicalFrameHandoffError::OutstandingFrameTokens { count: 1 }
        );

        let mut allocator = failure.into_allocator();
        allocator
            .free_frame(frame)
            .expect("return outstanding token");
        assert!(allocator.accounting_snapshot().is_quiescent());

        // SAFETY: the synthetic range remains exclusively owned and has no
        // external references; all PMM-issued tokens have been returned.
        let handoff = unsafe { allocator.into_handoff_domain() }.expect("quiescent PMM handoff");
        assert!(handoff.accounting().is_quiescent());
        assert_eq!(handoff.total_frames(), 4);
    }

    #[test]
    fn pmm_handoff_can_roll_back_into_a_new_allocator() {
        let owner = PhysicalMemoryDomainOwner::new();
        // SAFETY: the synthetic region is stable, ordered, and exclusive to
        // this one owner. The test never maps or accesses the physical range.
        let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, usable_region()) }
            .expect("exclusive synthetic domain");
        let frame_size = FrameSize::new(4096).unwrap();
        let mut free_storage = [0u64; 4];
        let allocator = PhysicalFrameAllocator::new(domain, frame_size, &mut free_storage)
            .expect("allocator construction");

        // SAFETY: the synthetic range has no external mappings, aliases, or
        // device references and no frame tokens have been issued.
        let handoff = unsafe { allocator.into_handoff_domain() }.expect("quiescent PMM handoff");
        let mut plans = [MemoryZonePlan::EMPTY; 8];
        let plan_count = handoff
            .plan_zones(
                4,
                MemoryZoneClassPolicy::new(BuddyZoneClass::new(0), BuddyZoneClass::new(0)),
                &mut plans,
            )
            .expect("plan transferred domain");
        assert!(plan_count > 0);
        assert_eq!(
            plans[..plan_count]
                .iter()
                .map(|plan| plan.frame_count())
                .sum::<u64>(),
            handoff.total_frames()
        );

        let (domain, reservations, transferred_frame_size, accounting) = handoff
            .into_domain_parts()
            .expect("uncommitted handoff can roll back");
        assert!(reservations.is_none());
        assert_eq!(transferred_frame_size, frame_size);
        assert!(accounting.is_quiescent());

        let mut retry_storage = [0u64; 4];
        let mut retried =
            PhysicalFrameAllocator::new(domain, transferred_frame_size, &mut retry_storage)
                .expect("rebuild PMM from returned domain");
        assert_eq!(retried.total_frames(), 4);
        let frame = retried
            .allocate_frame()
            .expect("allocate after rollback")
            .expect("frame available after rollback");
        assert_eq!(frame.start_address(), 0x1000);
        retried
            .free_frame(frame)
            .expect("return frame after rollback");
    }

    #[test]
    fn pmm_accounting_snapshot_tracks_live_and_reusable_frame_tokens() {
        let owner = PhysicalMemoryDomainOwner::new();
        // SAFETY: the synthetic region is stable, ordered, and exclusive to
        // this single owner for the duration of the test.
        let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, usable_region()) }
            .expect("exclusive synthetic domain");
        let frame_size = FrameSize::new(4096).unwrap();
        let mut free_storage = [0u64; 2];
        let mut allocator = PhysicalFrameAllocator::new(domain, frame_size, &mut free_storage)
            .expect("allocator construction");

        let initial = allocator.accounting_snapshot();
        assert!(initial.is_consistent());
        assert!(initial.is_quiescent());
        assert_eq!(initial.total_frames(), 4);
        assert_eq!(initial.issued_frames(), 0);
        assert_eq!(initial.allocated_frames(), 0);
        assert_eq!(initial.reusable_frames(), 0);
        assert_eq!(initial.never_issued_frames(), Some(4));

        let frame = allocator
            .allocate_frame()
            .expect("allocate one frame")
            .expect("one frame is available");
        let allocated = allocator.accounting_snapshot();
        assert!(allocated.is_consistent());
        assert!(!allocated.is_quiescent());
        assert_eq!(allocated.issued_frames(), 1);
        assert_eq!(allocated.allocated_frames(), 1);
        assert_eq!(allocated.reusable_frames(), 0);
        assert_eq!(allocated.never_issued_frames(), Some(3));

        allocator.free_frame(frame).expect("return frame token");
        let returned = allocator.accounting_snapshot();
        assert!(returned.is_consistent());
        assert!(returned.is_quiescent());
        assert_eq!(returned.issued_frames(), 1);
        assert_eq!(returned.allocated_frames(), 0);
        assert_eq!(returned.reusable_frames(), 1);
        assert_eq!(returned.never_issued_frames(), Some(3));

        let reused = allocator
            .allocate_frame()
            .expect("reuse frame")
            .expect("returned frame is reusable");
        let reallocated = allocator.accounting_snapshot();
        assert!(reallocated.is_consistent());
        assert!(!reallocated.is_quiescent());
        assert_eq!(reallocated.issued_frames(), 1);
        assert_eq!(reallocated.allocated_frames(), 1);
        assert_eq!(reallocated.reusable_frames(), 0);
        allocator.free_frame(reused).expect("return reused frame");
        assert!(allocator.accounting_snapshot().is_quiescent());
    }
}

#[cfg(test)]
mod integration_tests;
