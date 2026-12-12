// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cross-component validation for the physical-frame allocator, memory-map
//! zone planner, and buddy-zone manager.
//!
//! These tests use synthetic physical ranges only. They never dereference or
//! map the addresses. The PMM and Buddy phases run sequentially so the same
//! synthetic range is never claimed by two live allocators at once.

use core::mem::MaybeUninit;
use core::sync::atomic::AtomicUsize;

use crate::backend::PhysicalFrameToken;

use crate::{
    BuddyAllocation, BuddyAllocatorError, BuddyFreeBlockSlot, BuddyZone, BuddyZoneClaimError,
    BuddyZoneClass, BuddyZoneManager, ClaimedBuddyZoneManager, ClaimedBuddyZoneManagerError,
    DmaAllocationConstraints, FrameSize, MemoryMapZonePlanner, MemoryRegion, MemoryRegionKind,
    MemoryRegionSource, MemoryReservationKind, MemoryReservationOwner, MemoryReservationRegistry,
    MemoryReservationSlot, MemoryZoneClassPolicy, MemoryZonePlan, MemoryZonePlanError,
    PhysicalFrame, PhysicalFrameAllocator, PhysicalFrameBackend, PhysicalMemoryDomain,
    PhysicalMemoryDomainOwner, PreparedClaimedBuddyZoneManager,
    PreparedClaimedBuddyZoneManagerError, ReservationLifetime,
};

#[derive(Clone, Copy)]
struct SyntheticMap;

#[derive(Clone, Copy)]
struct SyntheticMapAt {
    base: u64,
}

#[derive(Clone, Copy)]
struct SyntheticMap32Frames;

impl MemoryRegionSource for SyntheticMap32Frames {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        (index == 0).then_some(MemoryRegion {
            base: 0x20_0000,
            length: 32 * 4096,
            kind: MemoryRegionKind::Usable,
        })
    }
}

impl MemoryRegionSource for SyntheticMapAt {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        (index == 0).then_some(MemoryRegion {
            base: self.base,
            length: 0x1_0000,
            kind: MemoryRegionKind::Usable,
        })
    }
}

impl MemoryRegionSource for SyntheticMap {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        (index == 0).then_some(MemoryRegion {
            base: 0x1000,
            length: 0x1_0000,
            kind: MemoryRegionKind::Usable,
        })
    }
}

fn frame_size() -> FrameSize {
    FrameSize::new(4096).expect("valid frame size")
}

fn exercise_frame_backend<B>(backend: &mut B)
where
    B: PhysicalFrameBackend,
    B::AllocationError: core::fmt::Debug,
    B::FreeError: core::fmt::Debug,
    B::AuditError: core::fmt::Debug,
{
    let before = backend.audit().expect("audit backend before allocation");
    assert!(before.is_consistent());
    assert_eq!(before.frame_size(), backend.frame_size());
    assert!(before.available_frames() > 0);

    let frame = backend
        .allocate_frame()
        .expect("allocate through generic backend contract")
        .expect("backend has an available frame");
    let address = frame.start_address();
    assert_ne!(address, 0);
    assert_eq!(address % backend.frame_size().bytes(), 0);

    let active = backend.audit().expect("audit backend with live token");
    assert!(active.is_consistent());
    assert_eq!(active.total_frames(), before.total_frames());
    assert_eq!(active.allocated_frames(), before.allocated_frames() + 1);
    assert_eq!(active.available_frames() + 1, before.available_frames());

    backend
        .free_frame(frame)
        .expect("return token through the same generic backend");
    let restored = backend.audit().expect("audit backend after release");
    assert!(restored.is_consistent());
    assert_eq!(restored.total_frames(), before.total_frames());
    assert_eq!(restored.allocated_frames(), before.allocated_frames());
    assert_eq!(restored.available_frames(), before.available_frames());
}

#[test]
fn planner_pmm_and_buddy_manager_agree_on_exact_allocatable_frames() {
    let frame_size = frame_size();
    let map = SyntheticMap;
    let mut reservation_slots = [MemoryReservationSlot::EMPTY; 1];
    let mut reservations = MemoryReservationRegistry::new(&mut reservation_slots);
    reservations
        .reserve(
            0x4001,
            1,
            MemoryReservationKind::Device,
            MemoryReservationOwner::Device,
            ReservationLifetime::Permanent,
        )
        .expect("record synthetic device reservation");

    let mut plans = [MemoryZonePlan::EMPTY; 8];
    let plan_count = MemoryMapZonePlanner::plan(
        &map,
        Some(&reservations),
        frame_size,
        4,
        MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2)),
        &mut plans,
    )
    .expect("plan allocatable zones");
    assert_eq!(plan_count, 6);

    let planned_frames = plans[..plan_count]
        .iter()
        .map(|plan| plan.frame_count())
        .sum::<u64>();
    assert_eq!(planned_frames, 15);

    let summary = MemoryMapZonePlanner::summarize(
        &map,
        Some(&reservations),
        frame_size,
        4,
        MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2)),
    )
    .expect("summarize allocatable zones");
    let largest_zone_frames = plans[..plan_count]
        .iter()
        .map(|plan| plan.frame_count())
        .max()
        .expect("at least one planned zone");
    let max_order = plans[..plan_count].iter().map(|plan| plan.order()).max();
    assert_eq!(summary.zone_count(), plan_count);
    assert_eq!(summary.frame_count(), planned_frames);
    assert_eq!(summary.largest_zone_frames(), largest_zone_frames);
    assert_eq!(summary.max_order(), max_order);
    assert_eq!(summary.frame_size_bytes(), frame_size.bytes());

    // Phase one: independently measure and enumerate the exact PMM frame set.
    let pmm_owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: the test uses one synthetic, stable, non-overlapping map. This
    // is the sole live PMM claim for the fake range in this phase.
    let pmm_domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&pmm_owner, SyntheticMap) }
        .expect("claim synthetic PMM domain");
    let mut pmm_reuse = [0u64; 15];
    let mut pmm = PhysicalFrameAllocator::new_with_reservations(
        pmm_domain,
        frame_size,
        &mut pmm_reuse,
        &reservations,
    )
    .expect("construct reservation-aware PMM");
    assert_eq!(pmm.total_frames(), planned_frames);
    assert_eq!(pmm.reserved_frames(), 1);

    let mut pmm_addresses = [0u64; 15];
    let mut pmm_tokens: [Option<PhysicalFrame<'_>>; 15] = core::array::from_fn(|_| None);
    for index in 0..pmm_tokens.len() {
        let token = pmm
            .allocate_frame()
            .expect("allocate PMM frame")
            .expect("expected one of the 15 allocatable frames");
        pmm_addresses[index] = token.start_address();
        pmm_tokens[index] = Some(token);
    }
    assert!(matches!(pmm.allocate_frame(), Ok(None)));
    for token in pmm_tokens.iter_mut() {
        let frame = token.take().expect("retained PMM frame token");
        pmm.free_frame(frame).expect("return PMM frame token");
    }
    assert_eq!(pmm.allocated_frames(), 0);
    let pmm_accounting = pmm.accounting_snapshot();
    assert!(pmm_accounting.is_consistent());
    assert!(pmm_accounting.is_quiescent());
    assert_eq!(pmm_accounting.total_frames(), planned_frames);
    assert_eq!(pmm_accounting.issued_frames(), planned_frames);
    assert_eq!(pmm_accounting.allocated_frames(), 0);
    assert_eq!(pmm_accounting.reusable_frames() as u64, planned_frames);
    assert_eq!(pmm_accounting.never_issued_frames(), Some(0));
    drop(pmm_tokens);

    // Transfer the one-shot physical-domain claim out of the quiescent PMM.
    // SAFETY: this synthetic range is never mapped or accessed and has no
    // external aliases, DMA references, or device users in this host test.
    let handoff =
        unsafe { pmm.into_handoff_domain() }.expect("prepare transactional PMM-to-domain handoff");
    let mut handoff_plans = [MemoryZonePlan::EMPTY; 8];
    let handoff_plan_count = handoff
        .plan_zones(
            4,
            MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2)),
            &mut handoff_plans,
        )
        .expect("re-plan zones from transferred domain");
    assert_eq!(handoff_plan_count, plan_count);
    assert_eq!(handoff_plans[..handoff_plan_count], plans[..plan_count]);
    assert_eq!(handoff.accounting(), pmm_accounting);

    let validated_summary = handoff
        .validate_zone_plans(
            4,
            MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2)),
            &handoff_plans[..handoff_plan_count],
        )
        .expect("validate exact source-derived handoff plan set");
    assert_eq!(validated_summary.zone_count(), handoff_plan_count);
    assert_eq!(
        validated_summary.frame_count(),
        handoff.accounting().total_frames()
    );

    assert_eq!(
        handoff.validate_zone_plans(
            4,
            MemoryZoneClassPolicy::new(BuddyZoneClass::new(9), BuddyZoneClass::new(9)),
            &handoff_plans[..handoff_plan_count],
        ),
        Err(MemoryZonePlanError::PlanMismatch { index: 0 })
    );
    assert_eq!(
        handoff.validate_zone_plans(
            4,
            MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2)),
            &handoff_plans[..handoff_plan_count - 1],
        ),
        Err(MemoryZonePlanError::PlanCountMismatch {
            generated: handoff_plan_count,
            supplied: handoff_plan_count - 1,
        })
    );

    // Phase two: the PMM has been consumed and the exclusive domain claim is
    // retained by `handoff`. Each planned zone receives dedicated metadata.
    // Eight free-block slots cover the largest zone in this test; one bitmap
    // word covers <= 64 frames. The existing unsafe Buddy constructor still
    // requires the caller to use each descriptive plan exactly once.
    let mut free0 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free1 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free2 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free3 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free4 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free5 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut bitmap0 = [0u64; 1];
    let mut bitmap1 = [0u64; 1];
    let mut bitmap2 = [0u64; 1];
    let mut bitmap3 = [0u64; 1];
    let mut bitmap4 = [0u64; 1];
    let mut bitmap5 = [0u64; 1];

    // SAFETY: the PMM was consumed into `handoff` after all frame tokens were
    // returned. The six re-planned ranges are disjoint and reservation-free;
    // this test uses each plan once and retains the domain claim until after
    // all Buddy allocators are dropped. Workspaces are dedicated.
    let allocator0 =
        unsafe { handoff_plans[0].into_buddy_allocator(frame_size, &mut free0, &mut bitmap0) }
            .expect("construct buddy zone 0");
    let allocator1 =
        unsafe { handoff_plans[1].into_buddy_allocator(frame_size, &mut free1, &mut bitmap1) }
            .expect("construct buddy zone 1");
    let allocator2 =
        unsafe { handoff_plans[2].into_buddy_allocator(frame_size, &mut free2, &mut bitmap2) }
            .expect("construct buddy zone 2");
    let allocator3 =
        unsafe { handoff_plans[3].into_buddy_allocator(frame_size, &mut free3, &mut bitmap3) }
            .expect("construct buddy zone 3");
    let allocator4 =
        unsafe { handoff_plans[4].into_buddy_allocator(frame_size, &mut free4, &mut bitmap4) }
            .expect("construct buddy zone 4");
    let allocator5 =
        unsafe { handoff_plans[5].into_buddy_allocator(frame_size, &mut free5, &mut bitmap5) }
            .expect("construct buddy zone 5");

    let mut zones = [
        BuddyZone::new(handoff_plans[0].class(), allocator0),
        BuddyZone::new(handoff_plans[1].class(), allocator1),
        BuddyZone::new(handoff_plans[2].class(), allocator2),
        BuddyZone::new(handoff_plans[3].class(), allocator3),
        BuddyZone::new(handoff_plans[4].class(), allocator4),
        BuddyZone::new(handoff_plans[5].class(), allocator5),
    ];
    let mut manager = BuddyZoneManager::new(&mut zones).expect("compose planned zones");
    assert_eq!(manager.total_frames(), Some(planned_frames));
    assert_eq!(manager.free_frames(), Some(planned_frames));

    let mut buddy_addresses = [0u64; 15];
    let mut buddy_tokens: [Option<BuddyAllocation<'_>>; 15] = core::array::from_fn(|_| None);
    for index in 0..buddy_tokens.len() {
        let token = manager
            .allocate(0, None)
            .expect("allocate buddy order-zero block")
            .expect("expected one of the 15 planned frames");
        buddy_addresses[index] = token.physical_start();
        buddy_tokens[index] = Some(token);
    }
    assert!(matches!(manager.allocate(0, None), Ok(None)));

    buddy_addresses.sort_unstable();
    pmm_addresses.sort_unstable();
    assert_eq!(buddy_addresses, pmm_addresses);
    // The 0x4000 frame intersects the synthetic reservation at 0x4001;
    // allocation must resume at the first unreserved frame, 0x5000.
    assert!(!pmm_addresses.contains(&0x4000));
    assert!(pmm_addresses.contains(&0x5000));
    assert!(!buddy_addresses.contains(&0x4000));

    for token in buddy_tokens.iter_mut() {
        let allocation = token.take().expect("retained buddy allocation token");
        manager.free(allocation).expect("return buddy allocation");
    }
    assert_eq!(manager.allocated_frames(), Some(0));
    assert_eq!(manager.free_frames(), Some(planned_frames));

    drop(manager);
    drop(zones);
    drop(handoff);
    drop(pmm_owner);
}

#[test]
fn buddy_zone_claims_are_exclusive_and_commit_the_domain_once() {
    let frame_size = frame_size();
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: the synthetic range is stable and exclusively owned by this test.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, SyntheticMap) }
        .expect("claim synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let mut pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    exercise_frame_backend(&mut pmm);
    // SAFETY: every PMM token issued by the generic backend exercise was
    // returned. The synthetic range has no external mappings, aliases, DMA
    // references, or device users.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 8];
    let plan_count = handoff
        .plan_zones(4, classes, &mut plans)
        .expect("plan source-derived zones");
    assert!(plan_count > 1);
    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(4, classes, &plans[..plan_count], &mut claim_words)
        .expect("create exclusive claim set");
    assert_eq!(claims.summary().zone_count(), plan_count);
    assert_eq!(claims.plan_count(), plan_count);

    let mut competing_words = [AtomicUsize::new(0)];
    assert!(matches!(
        handoff.claim_zone_plans(4, classes, &plans[..plan_count], &mut competing_words,),
        Err(BuddyZoneClaimError::ClaimSetAlreadyActive)
    ));

    let claim = claims.claim(0).expect("claim first zone");
    assert!(matches!(
        claims.claim(0),
        Err(BuddyZoneClaimError::PlanAlreadyClaimed { index: 0 })
    ));
    assert!(matches!(
        claims.claim(plan_count),
        Err(BuddyZoneClaimError::PlanIndexOutOfRange { .. })
    ));
    let second_claim = claims.claim(1).expect("claim a distinct zone");
    assert_eq!(claims.claimed_count(), 2);

    let plan = claim.plan();
    let second_plan = second_claim.plan();
    let mut free_blocks0 = [BuddyFreeBlockSlot::EMPTY; 16];
    let mut free_blocks1 = [BuddyFreeBlockSlot::EMPTY; 16];
    let mut bitmap0 = [0u64; 1];
    let mut bitmap1 = [0u64; 1];
    let mut allocator0 = claim
        .into_buddy_allocator(&mut free_blocks0, &mut bitmap0)
        .expect("construct claimed Buddy allocator 0");
    let mut allocator1 = second_claim
        .into_buddy_allocator(&mut free_blocks1, &mut bitmap1)
        .expect("construct claimed Buddy allocator 1");
    assert_eq!(allocator0.plan(), plan);
    assert_eq!(allocator0.total_frames(), plan.frame_count());
    assert_eq!(allocator0.free_frames(), plan.frame_count());
    assert_eq!(allocator1.plan(), second_plan);
    assert_eq!(allocator1.total_frames(), second_plan.frame_count());
    assert_eq!(allocator1.free_frames(), second_plan.frame_count());

    let foreign_allocation = allocator1
        .allocate(0)
        .expect("allocate second claimed zone")
        .expect("second zone has a free frame");
    let free_error = allocator0
        .free(foreign_allocation)
        .expect_err("a zone must reject another zone's allocation token");
    assert_eq!(
        free_error.reason(),
        BuddyAllocatorError::AllocationFromDifferentAllocator
    );
    allocator1
        .free(free_error.into_allocation())
        .expect("the originating zone can still release its token");

    // A returned allocation token independently retains the claim-set borrow,
    // even if its allocator wrapper is dropped first. This may strand capacity,
    // but cannot release the physical-domain owner while the token is alive.
    let outstanding = allocator1
        .allocate(0)
        .expect("allocate second claimed zone")
        .expect("second zone has a free frame");
    drop(allocator1);
    assert_eq!(claims.claimed_count(), 2);
    drop(outstanding);

    let allocation = allocator0
        .allocate(0)
        .expect("allocate through claimed wrapper")
        .expect("first zone has a free frame");
    assert_eq!(allocation.frame_count(), 1);
    assert_eq!(allocator0.allocated_frames(), 1);
    allocator0
        .free(allocation)
        .expect("free through claimed wrapper");
    assert_eq!(allocator0.allocated_frames(), 0);

    drop(allocator0);
    drop(claims);

    // A successful Buddy construction is a one-way commit. Neither a second
    // claim set nor PMM rollback may reopen this physical domain.
    let mut second_claim_words = [AtomicUsize::new(0)];
    assert!(matches!(
        handoff.claim_zone_plans(4, classes, &plans[..plan_count], &mut second_claim_words,),
        Err(BuddyZoneClaimError::ClaimSetAlreadyActive)
    ));
    assert!(matches!(handoff.into_domain_parts(), Err(_)));
    // The handoff-domain drop must preserve the original one-shot owner after
    // a successful Buddy construction, even though the wrappers are gone.
    assert!(owner.is_claimed());
}

#[test]
fn claimed_buddy_zone_manager_composes_zones_and_routes_domain_bound_tokens() {
    let frame_size = frame_size();
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: this test uses one stable synthetic map and claims its physical
    // range through exactly one owner. No physical addresses are dereferenced.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, SyntheticMap) }
        .expect("claim synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: the synthetic map has no external mappings, aliases, DMA
    // references, or device users in this host test.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 8];
    let plan_count = handoff
        .plan_zones(4, classes, &mut plans)
        .expect("plan source-derived zones");
    assert!(plan_count >= 3);

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(4, classes, &plans[..plan_count], &mut claim_words)
        .expect("create exclusive claim set");
    let claim0 = claims.claim(0).expect("claim zone 0");
    let claim1 = claims.claim(1).expect("claim zone 1");
    let claim2 = claims.claim(2).expect("claim zone 2");

    let mut free0 = [BuddyFreeBlockSlot::EMPTY; 16];
    let mut free1 = [BuddyFreeBlockSlot::EMPTY; 16];
    let mut free2 = [BuddyFreeBlockSlot::EMPTY; 16];
    let mut bitmap0 = [0u64; 1];
    let mut bitmap1 = [0u64; 1];
    let mut bitmap2 = [0u64; 1];
    let zone0 = claim0
        .into_buddy_allocator(&mut free0, &mut bitmap0)
        .expect("construct claimed zone 0");
    let zone1 = claim1
        .into_buddy_allocator(&mut free1, &mut bitmap1)
        .expect("construct claimed zone 1");
    let zone2 = claim2
        .into_buddy_allocator(&mut free2, &mut bitmap2)
        .expect("construct claimed zone 2");

    let mut zones = [zone0, zone1];
    let mut other_zones = [zone2];
    let mut manager =
        ClaimedBuddyZoneManager::new(&mut zones).expect("compose zones from one claim set");
    exercise_frame_backend(&mut manager);
    let mut other_manager = ClaimedBuddyZoneManager::new(&mut other_zones)
        .expect("compose independent subset manager from the same claim set");

    let expected_frames = plans[0].frame_count() + plans[1].frame_count();
    assert_eq!(manager.zone_count(), 2);
    assert_eq!(manager.total_frames(), Some(expected_frames));
    assert_eq!(manager.free_frames(), Some(expected_frames));
    assert_eq!(manager.allocated_frames(), Some(0));

    // The global best-fit policy chooses the smallest candidate block across
    // both zones; the first plan is the smallest source-derived zone here.
    let allocation = manager
        .allocate(0, None)
        .expect("allocate across claimed zones")
        .expect("a claimed zone has a free frame");
    assert_eq!(allocation.physical_start(), plans[0].base_address());
    assert_eq!(manager.allocated_frames(), Some(1));
    manager
        .free(allocation)
        .expect("route token to its originating zone");
    assert_eq!(manager.allocated_frames(), Some(0));
    assert_eq!(manager.free_frames(), Some(expected_frames));

    let low_zone_end = plans[0]
        .base_address()
        .checked_add(plans[0].frame_count() * frame_size.bytes())
        .expect("first planned zone end");
    let constrained = manager
        .allocate_with_dma_constraints(
            0,
            None,
            DmaAllocationConstraints::new()
                .with_max_address_exclusive(low_zone_end)
                .expect("valid exclusive DMA address limit"),
        )
        .expect("allocate under a physical address limit")
        .expect("first zone is below the exclusive address limit");
    assert_eq!(constrained.physical_start(), plans[0].base_address());
    manager
        .free(constrained)
        .expect("release constrained allocation");

    assert!(manager
        .allocate(0, Some(BuddyZoneClass::new(99)))
        .expect("missing class is not an allocator failure")
        .is_none());
    assert!(manager
        .allocate_frame(Some(BuddyZoneClass::new(99)))
        .expect("missing frame class is not an allocator failure")
        .is_none());

    // The frame-granular adapter is the kernel-facing order-zero path. It
    // preserves class filtering and returns a move-only token with exactly
    // one frame of physical extent.
    let frame = manager
        .allocate_frame(Some(plans[0].class()))
        .expect("allocate one frame through the Buddy frame adapter")
        .expect("the selected class has an available frame");
    assert_eq!(frame.start_address(), plans[0].base_address());
    assert_eq!(frame.frame_size_bytes(), frame_size.bytes());
    assert_eq!(frame.frame_count(), 1);
    assert_eq!(frame.order(), 0);
    let frame_active = manager.audit().expect("audit one active frame token");
    assert_eq!(frame_active.allocated_frames(), 1);
    assert_eq!(frame_active.free_frames(), expected_frames - 1);
    manager
        .free_frame(frame)
        .expect("return the frame through the frame-granular adapter");
    let frame_restored = manager.audit().expect("audit after frame-token release");
    assert!(frame_restored.is_quiescent());
    assert_eq!(frame_restored.free_frames(), expected_frames);

    // A frame token from a zone outside this manager is preserved on failure
    // and can still be returned through its originating manager.
    let foreign_frame = other_manager
        .allocate_frame(None)
        .expect("allocate a frame from the third claimed zone")
        .expect("the third zone has a free frame");
    let frame_free_error = manager
        .free_frame(foreign_frame)
        .expect_err("a manager must reject a foreign frame token");
    assert_eq!(
        frame_free_error.reason(),
        BuddyAllocatorError::AllocationFromDifferentAllocator
    );
    other_manager
        .free_frame(frame_free_error.into_frame())
        .expect("the originating manager can release the preserved frame token");
    assert_eq!(other_manager.allocated_frames(), Some(0));

    // A token from a zone outside this manager must be returned unchanged so
    // its originating manager can still release it.
    let foreign = other_manager
        .allocate(0, None)
        .expect("allocate from third claimed zone")
        .expect("third zone has a free frame");
    let free_error = manager
        .free(foreign)
        .expect_err("manager must reject a token outside its zone set");
    assert_eq!(
        free_error.reason(),
        BuddyAllocatorError::AllocationFromDifferentAllocator
    );
    other_manager
        .free(free_error.into_allocation())
        .expect("originating manager retains the foreign token");
    assert_eq!(other_manager.allocated_frames(), Some(0));

    drop(manager);
    drop(other_manager);
    drop(zones);
    drop(other_zones);
    drop(claims);
    drop(handoff);
    assert!(owner.is_claimed());
}

#[test]
fn claimed_buddy_zone_manager_audit_tracks_full_multi_zone_allocation_cycles() {
    let frame_size = frame_size();
    let map = SyntheticMapAt { base: 0x8000 };
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: this stable synthetic range is aligned, non-overlapping, and
    // exclusively claimed by this test. No physical address is dereferenced.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, map) }
        .expect("claim aligned synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: the synthetic range has no mappings, aliases, DMA references,
    // or device users; the PMM has issued no outstanding tokens.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 2];
    let plan_count = handoff
        .plan_zones(3, classes, &mut plans)
        .expect("plan two aligned Buddy zones");
    assert_eq!(plan_count, 2);
    assert_eq!(plans[0].frame_count(), 8);
    assert_eq!(plans[1].frame_count(), 8);

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(3, classes, &plans[..plan_count], &mut claim_words)
        .expect("claim exact source-derived zone plans");
    let claim0 = claims.claim(0).expect("claim first zone");
    let claim1 = claims.claim(1).expect("claim second zone");

    let mut free0 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free1 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut bitmap0 = [0u64; 1];
    let mut bitmap1 = [0u64; 1];
    let zone0 = claim0
        .into_buddy_allocator(&mut free0, &mut bitmap0)
        .expect("construct first claimed Buddy zone");
    let zone1 = claim1
        .into_buddy_allocator(&mut free1, &mut bitmap1)
        .expect("construct second claimed Buddy zone");
    let mut zones = [zone0, zone1];
    let mut manager =
        ClaimedBuddyZoneManager::new(&mut zones).expect("compose claimed Buddy zones");

    let initial = manager.audit().expect("initial multi-zone audit");
    assert_eq!(initial.zone_count(), 2);
    assert_eq!(initial.total_frames(), 16);
    assert_eq!(initial.free_frames(), 16);
    assert_eq!(initial.allocated_frames(), 0);
    assert!(initial.is_quiescent());
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    {
        let telemetry = manager.runtime_telemetry_snapshot();
        assert!(telemetry.is_valid());
        assert_eq!(telemetry.current_allocated_frames(), 0);
        assert_eq!(telemetry.current_allocated_blocks(), 0);
        assert_eq!(telemetry.current_free_block_slots_occupied(), 2);
        assert_eq!(telemetry.peak_free_block_slots_occupied(), 2);
    }

    let mut allocations: [Option<_>; 16] = core::array::from_fn(|_| None);
    for index in 0..allocations.len() {
        let allocation = manager
            .allocate(0, None)
            .expect("allocate across all eligible zones")
            .expect("one frame remains available");
        allocations[index] = Some(allocation);
        let accounting = manager.audit().expect("audit after allocation");
        assert_eq!(accounting.allocated_frames(), (index + 1) as u64);
        assert_eq!(accounting.free_frames(), 15 - index as u64);
        assert_eq!(accounting.total_frames(), 16);
    }
    assert!(manager
        .allocate(0, None)
        .expect("fully allocated manager")
        .is_none());
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    {
        let telemetry = manager.runtime_telemetry_snapshot();
        assert!(telemetry.is_valid());
        assert_eq!(telemetry.current_allocated_frames(), 16);
        assert_eq!(telemetry.current_allocated_blocks(), 16);
        assert_eq!(telemetry.peak_allocated_frames(), 16);
        assert_eq!(telemetry.peak_allocated_blocks(), 16);
        assert_eq!(telemetry.successful_allocations(), 16);
        for index in 0..manager.zone_count() {
            let zone = manager
                .zone_runtime_telemetry(index)
                .expect("per-zone Buddy telemetry");
            assert!(zone.is_valid());
            assert_eq!(zone.peak_allocated_frames(), 8);
            assert_eq!(zone.peak_allocated_blocks(), 8);
        }
    }

    for index in (0..allocations.len()).rev() {
        let allocation = allocations[index].take().expect("retain allocation token");
        manager
            .free(allocation)
            .expect("free through originating zone");
        let accounting = manager.audit().expect("audit after release");
        assert_eq!(accounting.allocated_frames(), index as u64);
        assert_eq!(accounting.free_frames(), 16 - index as u64);
    }

    let restored = manager.audit().expect("final coalesced multi-zone audit");
    assert!(restored.is_quiescent());
    assert_eq!(restored.free_frames(), restored.total_frames());
    assert_eq!(restored.allocated_blocks(), 0);
    assert_eq!(restored.largest_free_order(), Some(3));
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    {
        let telemetry = manager.runtime_telemetry_snapshot();
        assert!(telemetry.is_valid());
        assert_eq!(telemetry.current_allocated_frames(), 0);
        assert_eq!(telemetry.current_allocated_blocks(), 0);
        assert_eq!(telemetry.current_free_block_slots_occupied(), 2);
        assert!(telemetry.peak_free_block_slots_occupied() >= 4);
        assert_eq!(telemetry.peak_allocated_frames(), 16);
        assert_eq!(telemetry.peak_allocated_blocks(), 16);
        assert_eq!(telemetry.successful_allocations(), 16);
        assert_eq!(telemetry.successful_releases(), 16);
        for index in 0..manager.zone_count() {
            let zone = manager
                .zone_runtime_telemetry(index)
                .expect("per-zone Buddy telemetry after coalescing");
            assert!(zone.is_valid());
            assert_eq!(zone.current_free_block_slots_occupied(), 1);
            assert!(zone.peak_free_block_slots_occupied() >= 3);
            assert_eq!(zone.successful_allocations(), 8);
            assert_eq!(zone.successful_releases(), 8);
        }
    }

    drop(manager);
    drop(zones);
    drop(claims);
    drop(handoff);
    assert!(owner.is_claimed());
}

#[test]
fn claimed_buddy_zone_manager_metadata_exhaustion_is_atomic_and_recoverable() {
    let frame_size = frame_size();
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: this synthetic 32-frame region is stable, exclusively claimed,
    // and never dereferenced or mapped by the host test.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, SyntheticMap32Frames) }
        .expect("claim synthetic 32-frame domain");
    let mut pmm_reuse = [0u64; 32];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: no external aliases, DMA references, mappings, or device users
    // exist for this synthetic host-test region.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 1];
    let plan_count = handoff
        .plan_zones(5, classes, &mut plans)
        .expect("plan one 32-frame Buddy zone");
    assert_eq!(plan_count, 1);
    assert_eq!(plans[0].frame_count(), 32);
    assert_eq!(plans[0].order(), 5);

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(5, classes, &plans[..plan_count], &mut claim_words)
        .expect("claim the exact 32-frame zone");
    let claim = claims.claim(0).expect("claim planned zone");

    // Three slots deliberately permit the first order-3 split and two live
    // blocks, but not the metadata needed for a third simultaneous block.
    let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; 3];
    let mut bitmap = [0u64; 1];
    let zone = claim
        .into_buddy_allocator(&mut free_blocks, &mut bitmap)
        .expect("construct claimed zone with bounded free metadata");
    let mut zones = [zone];
    let mut manager =
        ClaimedBuddyZoneManager::new(&mut zones).expect("compose the single claimed zone");

    let initial = manager.audit().expect("initial manager audit");
    assert_eq!(initial.total_frames(), 32);
    assert_eq!(initial.free_frames(), 32);
    assert_eq!(initial.allocated_frames(), 0);
    assert!(initial.is_quiescent());

    assert_eq!(
        manager.allocate(6, None).err(),
        Some(BuddyAllocatorError::InvalidOrder),
        "an order above every matching zone must be rejected"
    );
    assert!(
        manager
            .allocate(0, Some(BuddyZoneClass::new(99)))
            .expect("a missing class is not a manager failure")
            .is_none(),
        "a class with no matching zones must return no allocation"
    );
    let after_rejected_requests = manager.audit().expect("audit after rejected requests");
    assert_eq!(
        after_rejected_requests.total_frames(),
        initial.total_frames()
    );
    assert_eq!(after_rejected_requests.free_frames(), initial.free_frames());
    assert_eq!(after_rejected_requests.allocated_frames(), 0);

    let first = manager
        .allocate(3, None)
        .expect("first order-3 allocation")
        .expect("first order-3 block is available");
    let second = manager
        .allocate(3, None)
        .expect("second order-3 allocation")
        .expect("second order-3 block is available");
    assert_eq!(first.frame_count(), 8);
    assert_eq!(second.frame_count(), 8);

    let before_exhaustion = manager.audit().expect("audit before metadata exhaustion");
    assert_eq!(before_exhaustion.total_frames(), 32);
    assert_eq!(before_exhaustion.allocated_frames(), 16);
    assert_eq!(before_exhaustion.free_frames(), 16);
    assert_eq!(before_exhaustion.allocated_blocks(), 2);

    assert_eq!(
        manager.allocate(3, None).err(),
        Some(BuddyAllocatorError::MetadataFull),
        "the third block must fail before changing allocator state"
    );

    let after_exhaustion = manager.audit().expect("audit after metadata exhaustion");
    assert_eq!(
        after_exhaustion.total_frames(),
        before_exhaustion.total_frames()
    );
    assert_eq!(
        after_exhaustion.allocated_frames(),
        before_exhaustion.allocated_frames()
    );
    assert_eq!(
        after_exhaustion.free_frames(),
        before_exhaustion.free_frames()
    );
    assert_eq!(
        after_exhaustion.allocated_blocks(),
        before_exhaustion.allocated_blocks()
    );

    manager.free(second).expect("release second live block");
    manager.free(first).expect("release first live block");
    let recovered = manager.audit().expect("audit after metadata recovery");
    assert_eq!(recovered.total_frames(), 32);
    assert_eq!(recovered.free_frames(), 32);
    assert_eq!(recovered.allocated_frames(), 0);
    assert_eq!(recovered.allocated_blocks(), 0);
    assert_eq!(recovered.largest_free_order(), Some(5));
    assert!(recovered.is_quiescent());

    drop(manager);
    drop(zones);
    drop(claims);
    drop(handoff);
    assert!(owner.is_claimed());
}

#[test]
fn claimed_buddy_zone_manager_rejects_mixed_domain_claim_sets() {
    let frame_size = frame_size();
    let map_a = SyntheticMapAt { base: 0x1000 };
    let map_b = SyntheticMapAt { base: 0x20_0000 };
    let owner_a = PhysicalMemoryDomainOwner::new();
    let owner_b = PhysicalMemoryDomainOwner::new();
    // SAFETY: the two synthetic maps cover disjoint physical ranges and each
    // is claimed by exactly one owner. No physical address is dereferenced.
    let domain_a = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner_a, map_a) }
        .expect("claim first synthetic domain");
    let domain_b = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner_b, map_b) }
        .expect("claim second synthetic domain");
    let mut reuse_a = [0u64; 16];
    let mut reuse_b = [0u64; 16];
    let pmm_a = PhysicalFrameAllocator::new(domain_a, frame_size, &mut reuse_a)
        .expect("construct first PMM");
    let pmm_b = PhysicalFrameAllocator::new(domain_b, frame_size, &mut reuse_b)
        .expect("construct second PMM");
    // SAFETY: both test maps have no external mappings, aliases, DMA
    // references, or device users.
    let handoff_a = unsafe { pmm_a.into_handoff_domain() }.expect("first handoff");
    let handoff_b = unsafe { pmm_b.into_handoff_domain() }.expect("second handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans_a = [MemoryZonePlan::EMPTY; 8];
    let mut plans_b = [MemoryZonePlan::EMPTY; 8];
    let count_a = handoff_a
        .plan_zones(4, classes, &mut plans_a)
        .expect("plan first domain");
    let count_b = handoff_b
        .plan_zones(4, classes, &mut plans_b)
        .expect("plan second domain");
    assert!(count_a > 0 && count_b > 0);

    let mut words_a = [AtomicUsize::new(0)];
    let mut words_b = [AtomicUsize::new(0)];
    let claims_a = handoff_a
        .claim_zone_plans(4, classes, &plans_a[..count_a], &mut words_a)
        .expect("claim first plan set");
    let claims_b = handoff_b
        .claim_zone_plans(4, classes, &plans_b[..count_b], &mut words_b)
        .expect("claim second plan set");
    let claim_a = claims_a.claim(0).expect("claim first zone");
    let claim_b = claims_b.claim(0).expect("claim second zone");

    let mut free_a = [BuddyFreeBlockSlot::EMPTY; 16];
    let mut free_b = [BuddyFreeBlockSlot::EMPTY; 16];
    let mut bitmap_a = [0u64; 1];
    let mut bitmap_b = [0u64; 1];
    let allocator_a = claim_a
        .into_buddy_allocator(&mut free_a, &mut bitmap_a)
        .expect("construct first claimed allocator");
    let allocator_b = claim_b
        .into_buddy_allocator(&mut free_b, &mut bitmap_b)
        .expect("construct second claimed allocator");
    let mut mixed_zones = [allocator_a, allocator_b];

    assert_eq!(
        ClaimedBuddyZoneManager::new(&mut mixed_zones).err(),
        Some(ClaimedBuddyZoneManagerError::DifferentClaimSets)
    );

    drop(mixed_zones);
    drop(claims_a);
    drop(claims_b);
    drop(handoff_a);
    drop(handoff_b);
    assert!(owner_a.is_claimed());
    assert!(owner_b.is_claimed());
}

#[test]
fn failed_buddy_construction_releases_plan_claim_and_allows_pmm_rollback() {
    let frame_size = frame_size();
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: the synthetic range is stable and exclusively owned by this test.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, SyntheticMap) }
        .expect("claim synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: no external users exist and the PMM has no outstanding tokens.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 8];
    let plan_count = handoff
        .plan_zones(4, classes, &mut plans)
        .expect("plan source-derived zones");
    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(4, classes, &plans[..plan_count], &mut claim_words)
        .expect("create exclusive claim set");

    let claim = claims.claim(0).expect("claim first zone");
    let mut bitmap = [0u64; 1];
    assert!(matches!(
        claim.into_buddy_allocator(&mut [], &mut bitmap),
        Err(BuddyAllocatorError::FreeListTooSmall)
    ));
    assert_eq!(claims.claimed_count(), 0);

    // A bitmap-only capacity shortage must also release its reversible claim.
    let claim = claims
        .claim(0)
        .expect("claim first zone for bitmap shortage");
    let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; 64];
    assert!(matches!(
        claim.into_buddy_allocator(&mut free_blocks, &mut []),
        Err(BuddyAllocatorError::BitmapTooSmall)
    ));
    assert_eq!(claims.claimed_count(), 0);

    // A failed constructor releases its uncommitted bit, so retry is possible.
    let retry = claims
        .claim(0)
        .expect("retry claim after failed construction");
    drop(retry);
    assert_eq!(claims.claimed_count(), 0);
    drop(claims);

    let (domain, reservations, restored_frame_size, accounting) = handoff
        .into_domain_parts()
        .expect("uncommitted domain can roll back to PMM");
    assert!(reservations.is_none());
    assert_eq!(restored_frame_size, frame_size);
    assert!(accounting.is_quiescent());
    let mut restored_reuse = [0u64; 16];
    let mut restored = PhysicalFrameAllocator::new(domain, frame_size, &mut restored_reuse)
        .expect("reconstruct PMM after failed Buddy construction");
    assert_eq!(restored.total_frames(), accounting.total_frames());
    let before_probe = restored.accounting_snapshot();
    assert!(before_probe.is_consistent());
    let probe = restored
        .allocate_frame()
        .expect("allocate from restored PMM")
        .expect("restored PMM has a free frame");
    assert_eq!(probe.start_address() % frame_size.bytes(), 0);
    restored.free_frame(probe).expect("release PMM probe frame");
    let after_probe = restored.accounting_snapshot();
    assert!(after_probe.is_consistent());
    assert!(after_probe.is_quiescent());
    assert_eq!(after_probe.issued_frames(), 1);
    assert_eq!(after_probe.reusable_frames(), 1);
}

#[test]
fn all_planned_buddy_zones_can_be_prepared_and_audited_before_domain_commit() {
    let frame_size = frame_size();
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: the synthetic range is stable and exclusively owned by this test.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, SyntheticMap) }
        .expect("claim synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: the PMM has no outstanding tokens and the synthetic range has no
    // external mappings, aliases, DMA references, or device users.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 8];
    let plan_count = handoff
        .plan_zones(4, classes, &mut plans)
        .expect("plan source-derived zones");
    assert!(plan_count > 0);

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(4, classes, &plans[..plan_count], &mut claim_words)
        .expect("create exclusive claim set");

    let mut prepared_zones = 0usize;
    let mut prepared_frames = 0u64;
    for index in 0..plan_count {
        let plan = plans[index];
        let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; 16];
        let free_block_capacity = free_blocks.len();
        let mut bitmap = [0u64; 1];
        let claim = claims.claim(index).expect("claim planned zone");
        let prepared = claim
            .prepare_buddy_allocator(&mut free_blocks, &mut bitmap)
            .expect("prepare planned Buddy allocator without committing domain");

        assert_eq!(prepared.plan(), plan);
        let accounting = prepared.audit().expect("audit prepared Buddy allocator");
        assert_eq!(accounting.total_frames(), plan.frame_count());
        assert_eq!(accounting.free_frames(), plan.frame_count());
        assert_eq!(accounting.allocated_frames(), 0);
        assert_eq!(accounting.allocated_blocks(), 0);
        assert_eq!(
            accounting.free_metadata_slots(),
            free_block_capacity.saturating_sub(1)
        );

        prepared_zones += 1;
        prepared_frames = prepared_frames
            .checked_add(accounting.total_frames())
            .expect("prepared frame total must not overflow");
        drop(prepared);

        // Dropping an uncommitted prepared allocator releases only its plan
        // claim; it must not commit or transfer the physical-memory domain.
        assert_eq!(claims.claimed_count(), 0);
    }

    assert_eq!(prepared_zones, plan_count);
    assert_eq!(prepared_frames, handoff.total_frames());
    drop(claims);

    let (domain, reservations, restored_frame_size, accounting) = handoff
        .into_domain_parts()
        .expect("all prepared zones were dropped without committing the domain");
    assert!(reservations.is_none());
    assert_eq!(restored_frame_size, frame_size);
    assert!(accounting.is_quiescent());

    let mut restored_reuse = [0u64; 16];
    let restored = PhysicalFrameAllocator::new(domain, frame_size, &mut restored_reuse)
        .expect("restore PMM after complete multi-zone construction rehearsal");
    assert_eq!(restored.total_frames(), accounting.total_frames());
}

#[test]
fn prepared_claimed_buddy_manager_commits_all_zones_after_complete_preflight() {
    let frame_size = frame_size();
    let map = SyntheticMapAt { base: 0x8000 };
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: this stable synthetic range is aligned, non-overlapping, and
    // exclusively claimed by this test. No physical address is dereferenced.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, map) }
        .expect("claim aligned synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: the synthetic range has no mappings, aliases, DMA references,
    // or device users; the PMM has issued no outstanding tokens.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 2];
    let plan_count = handoff
        .plan_zones(3, classes, &mut plans)
        .expect("plan two aligned Buddy zones");
    assert_eq!(plan_count, 2);

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(3, classes, &plans[..plan_count], &mut claim_words)
        .expect("claim exact source-derived zone plans");

    let mut free0 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free1 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut bitmap0 = [0u64; 1];
    let mut bitmap1 = [0u64; 1];

    let prepared0 = claims
        .claim(0)
        .expect("claim first zone")
        .prepare_buddy_allocator(&mut free0, &mut bitmap0)
        .expect("prepare first zone without committing");
    let prepared1 = claims
        .claim(1)
        .expect("claim second zone")
        .prepare_buddy_allocator(&mut free1, &mut bitmap1)
        .expect("prepare second zone without committing");

    let mut prepared_zones = [Some(prepared0), Some(prepared1)];
    let mut committed_zones: [MaybeUninit<_>; 2] = core::array::from_fn(|_| MaybeUninit::uninit());

    let prepared_manager =
        PreparedClaimedBuddyZoneManager::new(&mut prepared_zones, &mut committed_zones)
            .expect("preflight complete multi-zone batch before commit");
    assert_eq!(prepared_manager.zone_count(), 2);
    assert_eq!(prepared_manager.total_frames(), 16);

    let mut manager = prepared_manager.commit();
    let initial = manager
        .audit()
        .expect("audit committed global Buddy manager");
    assert_eq!(initial.zone_count(), 2);
    assert_eq!(initial.total_frames(), 16);
    assert_eq!(initial.free_frames(), 16);
    assert_eq!(initial.allocated_frames(), 0);
    assert!(initial.is_quiescent());
    assert_eq!(claims.claimed_count(), 2);

    let allocation = manager
        .allocate(0, None)
        .expect("allocate across committed zone set")
        .expect("global manager has a free frame");
    assert_eq!(allocation.frame_count(), 1);
    assert_eq!(manager.audit().unwrap().allocated_frames(), 1);
    manager
        .free(allocation)
        .expect("return allocation through its originating global manager");
    let restored = manager
        .audit()
        .expect("audit after global allocation cycle");
    assert!(restored.is_quiescent());
    assert_eq!(restored.free_frames(), 16);
    assert_eq!(restored.largest_free_order(), Some(3));

    drop(manager);
    // The manager borrows the initialized prefix; after it is dropped, the
    // caller destroys each claimed allocator stored in MaybeUninit.
    for zone in &mut committed_zones {
        // SAFETY: commit initialized every slot in this exact two-zone array.
        unsafe { zone.assume_init_drop() };
    }
    drop(prepared_zones);
    drop(claims);
    assert!(handoff.into_domain_parts().is_err());
    assert!(owner.is_claimed());
}

#[test]
fn incomplete_prepared_buddy_batch_is_rejected_before_commit_and_allows_pmm_rollback() {
    let frame_size = frame_size();
    let map = SyntheticMapAt { base: 0x8000 };
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: this stable synthetic range is aligned, non-overlapping, and
    // exclusively claimed by this test. No physical address is dereferenced.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, map) }
        .expect("claim aligned synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: no external users exist and the PMM has no outstanding tokens.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 2];
    let plan_count = handoff
        .plan_zones(3, classes, &mut plans)
        .expect("plan two aligned Buddy zones");
    assert_eq!(plan_count, 2);

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(3, classes, &plans[..plan_count], &mut claim_words)
        .expect("claim source-derived plans");

    let mut free0 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut bitmap0 = [0u64; 1];
    let prepared0 = claims
        .claim(0)
        .expect("claim first zone")
        .prepare_buddy_allocator(&mut free0, &mut bitmap0)
        .expect("prepare first zone");
    let mut prepared_zones = [Some(prepared0), None];
    let mut committed_zones: [MaybeUninit<_>; 2] = core::array::from_fn(|_| MaybeUninit::uninit());

    assert_eq!(
        PreparedClaimedBuddyZoneManager::new(&mut prepared_zones, &mut committed_zones,).err(),
        Some(PreparedClaimedBuddyZoneManagerError::PreparedZoneMissing { index: 1 })
    );

    // The failed preflight did not consume or commit the prepared zone.
    drop(prepared_zones);
    assert_eq!(claims.claimed_count(), 0);
    drop(claims);

    let (domain, reservations, restored_frame_size, accounting) = handoff
        .into_domain_parts()
        .expect("failed batch preflight leaves the domain reversible");
    assert!(reservations.is_none());
    assert_eq!(restored_frame_size, frame_size);
    assert!(accounting.is_quiescent());

    let mut restored_reuse = [0u64; 16];
    let restored = PhysicalFrameAllocator::new(domain, frame_size, &mut restored_reuse)
        .expect("restore PMM after rejected batch");
    assert_eq!(restored.total_frames(), accounting.total_frames());
    drop(restored);
    // The one-shot owner claim remains permanent after successful PMM construction.
    assert!(owner.is_claimed());
}

#[test]
fn buddy_claim_workspace_must_be_zeroed_and_sufficient() {
    let frame_size = frame_size();
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: the synthetic range is stable and exclusively owned by this test.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, SyntheticMap) }
        .expect("claim synthetic domain");
    let mut pmm_reuse = [0u64; 16];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .expect("construct synthetic PMM");
    // SAFETY: no external users exist and the PMM has no outstanding tokens.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent handoff");
    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 8];
    let plan_count = handoff
        .plan_zones(4, classes, &mut plans)
        .expect("plan source-derived zones");

    let mut too_small = [];
    assert!(matches!(
        handoff.claim_zone_plans(4, classes, &plans[..plan_count], &mut too_small),
        Err(BuddyZoneClaimError::ClaimWorkspaceTooSmall { .. })
    ));
    let mut dirty = [AtomicUsize::new(1)];
    assert!(matches!(
        handoff.claim_zone_plans(4, classes, &plans[..plan_count], &mut dirty),
        Err(BuddyZoneClaimError::ClaimWorkspaceNotEmpty)
    ));

    let mut clean = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(4, classes, &plans[..plan_count], &mut clean)
        .expect("workspace validation failures do not poison the domain gate");
    drop(claims);
    assert!(handoff.into_domain_parts().is_ok());
}

#[test]
fn zone_plan_metadata_bounds_cover_bitmap_and_full_return_capacity() {
    let frame_size = frame_size();
    let map = SyntheticMap;
    let mut plans = [MemoryZonePlan::EMPTY; 8];
    let count = MemoryMapZonePlanner::plan(
        &map,
        None,
        frame_size,
        4,
        MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2)),
        &mut plans,
    )
    .expect("plan zones");

    assert!(count > 0);
    for plan in &plans[..count] {
        assert_eq!(
            plan.required_bitmap_words(),
            Some(((plan.frame_count() + 63) / 64) as usize)
        );
        assert_eq!(
            plan.full_capacity_free_block_slots(),
            Some(plan.frame_count() as usize)
        );
    }
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
#[test]
fn pmm_runtime_telemetry_tracks_peaks_and_survives_domain_restoration() {
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: this synthetic map is stable, exclusively claimed by this test,
    // and no physical address is dereferenced or shared with another allocator.
    let domain = unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, SyntheticMap) }
        .expect("claim synthetic PMM telemetry domain");
    let mut reuse = [0u64; 16];
    let mut pmm = PhysicalFrameAllocator::new(domain, frame_size(), &mut reuse)
        .expect("construct telemetry PMM");

    let mut frames: [Option<PhysicalFrame<'_>>; 5] = core::array::from_fn(|_| None);
    for slot in frames.iter_mut().take(4) {
        *slot = Some(
            pmm.allocate_frame()
                .expect("allocate PMM telemetry frame")
                .expect("synthetic frame is available"),
        );
    }
    for index in 0..2 {
        pmm.free_frame(frames[index].take().expect("retain PMM token"))
            .expect("release PMM telemetry frame");
    }
    frames[4] = Some(
        pmm.allocate_frame()
            .expect("reuse PMM telemetry frame")
            .expect("released frame is reusable"),
    );
    for index in 2..5 {
        pmm.free_frame(frames[index].take().expect("retain PMM token"))
            .expect("release PMM telemetry frame");
    }

    let before_handoff = owner.runtime_telemetry_snapshot();
    assert_eq!(before_handoff.current_allocated_frames(), 0);
    assert_eq!(before_handoff.peak_allocated_frames(), 4);
    assert_eq!(before_handoff.peak_reusable_slots(), 4);
    assert_eq!(before_handoff.peak_issued_frames(), 4);
    assert_eq!(before_handoff.successful_allocations(), 5);
    assert_eq!(before_handoff.successful_releases(), 5);

    // SAFETY: every PMM token has been returned and the synthetic range has no
    // mappings, aliases, DMA references, or device users.
    let handoff = unsafe { pmm.into_handoff_domain() }.expect("quiescent telemetry handoff");
    let (restored_domain, reservations, restored_frame_size, accounting) = handoff
        .into_domain_parts()
        .expect("uncommitted handoff preserves the original domain");
    assert!(reservations.is_none());
    assert!(accounting.is_quiescent());

    let mut restored_reuse = [0u64; 16];
    let mut restored = PhysicalFrameAllocator::new(
        restored_domain,
        restored_frame_size,
        &mut restored_reuse,
    )
    .expect("restore PMM with the same domain owner");
    let frame = restored
        .allocate_frame()
        .expect("allocate after PMM restoration")
        .expect("restored PMM retains its full inventory");
    restored
        .free_frame(frame)
        .expect("release after PMM restoration");

    let after_restore = owner.runtime_telemetry_snapshot();
    assert_eq!(after_restore.current_allocated_frames(), 0);
    assert_eq!(after_restore.peak_allocated_frames(), 4);
    assert_eq!(after_restore.peak_reusable_slots(), 4);
    assert_eq!(after_restore.peak_issued_frames(), 4);
    assert_eq!(after_restore.successful_allocations(), 6);
    assert_eq!(after_restore.successful_releases(), 6);
}
