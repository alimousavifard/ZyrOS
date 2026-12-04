//! Cross-component validation for the physical-frame allocator, memory-map
//! zone planner, and buddy-zone manager.
//!
//! These tests use synthetic physical ranges only. They never dereference or
//! map the addresses. The PMM and Buddy phases run sequentially so the same
//! synthetic range is never claimed by two live allocators at once.

use crate::{
    BuddyAllocation, BuddyFreeBlockSlot, BuddyZone, BuddyZoneClass,
    BuddyZoneManager, FrameSize, MemoryMapZonePlanner, MemoryRegion, MemoryRegionKind,
    MemoryRegionSource, MemoryReservationKind, MemoryReservationOwner,
    MemoryReservationRegistry, MemoryReservationSlot, MemoryZoneClassPolicy,
    MemoryZonePlan, PhysicalFrame, PhysicalFrameAllocator, PhysicalMemoryDomain,
    PhysicalMemoryDomainOwner, ReservationLifetime,
};

#[derive(Clone, Copy)]
struct SyntheticMap;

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
    let max_order = plans[..plan_count]
        .iter()
        .map(|plan| plan.order())
        .max();
    assert_eq!(summary.zone_count(), plan_count);
    assert_eq!(summary.frame_count(), planned_frames);
    assert_eq!(summary.largest_zone_frames(), largest_zone_frames);
    assert_eq!(summary.max_order(), max_order);
    assert_eq!(summary.frame_size_bytes(), frame_size.bytes());

    // Phase one: independently measure and enumerate the exact PMM frame set.
    let pmm_owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: the test uses one synthetic, stable, non-overlapping map. This
    // is the sole live PMM claim for the fake range in this phase.
    let pmm_domain = unsafe {
        PhysicalMemoryDomain::claim_exclusive(&pmm_owner, SyntheticMap)
    }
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
    let mut pmm_tokens: [Option<PhysicalFrame<'_>>; 15] =
        core::array::from_fn(|_| None);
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
    drop(pmm);
    drop(pmm_owner);

    // Phase two: the PMM and its tokens are gone. The same synthetic physical
    // range is now exclusively assigned to the Buddy allocators. Each planned
    // zone receives dedicated caller-owned metadata. Eight free-block slots
    // cover the largest zone in this test; one bitmap word covers <= 64 frames.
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

    // SAFETY: the preceding PMM and all its frame tokens were dropped. The
    // six planner outputs are disjoint, reserved-frame-free ranges; this test
    // is their sole owner during the Buddy phase. Workspaces are dedicated.
    let allocator0 = unsafe {
        plans[0].into_buddy_allocator(frame_size, &mut free0, &mut bitmap0)
    }
    .expect("construct buddy zone 0");
    let allocator1 = unsafe {
        plans[1].into_buddy_allocator(frame_size, &mut free1, &mut bitmap1)
    }
    .expect("construct buddy zone 1");
    let allocator2 = unsafe {
        plans[2].into_buddy_allocator(frame_size, &mut free2, &mut bitmap2)
    }
    .expect("construct buddy zone 2");
    let allocator3 = unsafe {
        plans[3].into_buddy_allocator(frame_size, &mut free3, &mut bitmap3)
    }
    .expect("construct buddy zone 3");
    let allocator4 = unsafe {
        plans[4].into_buddy_allocator(frame_size, &mut free4, &mut bitmap4)
    }
    .expect("construct buddy zone 4");
    let allocator5 = unsafe {
        plans[5].into_buddy_allocator(frame_size, &mut free5, &mut bitmap5)
    }
    .expect("construct buddy zone 5");

    let mut zones = [
        BuddyZone::new(plans[0].class(), allocator0),
        BuddyZone::new(plans[1].class(), allocator1),
        BuddyZone::new(plans[2].class(), allocator2),
        BuddyZone::new(plans[3].class(), allocator3),
        BuddyZone::new(plans[4].class(), allocator4),
        BuddyZone::new(plans[5].class(), allocator5),
    ];
    let mut manager = BuddyZoneManager::new(&mut zones).expect("compose planned zones");
    assert_eq!(manager.total_frames(), Some(planned_frames));
    assert_eq!(manager.free_frames(), Some(planned_frames));

    let mut buddy_addresses = [0u64; 15];
    let mut buddy_tokens: [Option<BuddyAllocation<'_>>; 15] =
        core::array::from_fn(|_| None);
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
    assert!(!buddy_addresses.contains(&0x4000));

    for token in buddy_tokens.iter_mut() {
        let allocation = token.take().expect("retained buddy allocation token");
        manager.free(allocation).expect("return buddy allocation");
    }
    assert_eq!(manager.allocated_frames(), Some(0));
    assert_eq!(manager.free_frames(), Some(planned_frames));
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
