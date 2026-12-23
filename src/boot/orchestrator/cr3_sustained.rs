// SPDX-License-Identifier: MIT OR Apache-2.0
//! CR3-01 sustained candidate-root operation proof (ADR-078).
//!
//! Isolated `cr3-sustained` profile only. After the read-only 21-blocker
//! readiness audit (mask must be exactly the production NO-GO blocker),
//! the kernel switches to the detached candidate root, runs a
//! deterministic heap/Buddy/serial workload under it, recovers exactly
//! one authorized guard `#PF`, switches back, and returns to the normal
//! flow, which then reclaims the candidate frames with exact accounting.
//! Production activation remains NO-GO; the default boot is unchanged.

#[cfg(any(
    feature = "qemu-cr3-rollback-test",
    feature = "qemu-kernel-heap-test",
    feature = "qemu-kernel-threads-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-lapic-delivery-test",
))]
compile_error!("cr3-sustained profile is isolated from rollback/heap/thread/sched/timer profiles");

use core::sync::atomic::AtomicUsize;

use super::debugcon_write_str;
use crate::arch;
use crate::arch::x86_64::{
    activation::{self, PagingCpuState},
    paging_build::DetachedPageTable,
    paging_inspect::PageTableInspector,
    serial,
};
use crate::boot::orchestrator::activation_readiness::ActivationReadinessPhaseEvidence;
use crate::cr3s::{Cr3sModel, ARENA_FRAMES, BUDDY_PAIRS, HEAP_BLOCKS, ZONE_FRAMES};
use crate::memory::heap::{HeapError, KernelHeap, SIZE_CLASSES};
use crate::memory::{
    BuddyFreeBlockSlot, BuddyZoneClass, ClaimedBuddyZoneManager, FrameSize, MemoryRegion,
    MemoryRegionKind, MemoryRegionSource, MemoryZoneClassPolicy, MemoryZonePlan,
    PhysicalFrameAllocator, PhysicalMemoryDomain, PhysicalMemoryDomainOwner, VirtualAddress,
};

const PAGE_BYTES: u64 = 4096;
const ZONE_BYTES: usize = (ZONE_FRAMES * PAGE_BYTES) as usize;
const ARENA_ORDER: u8 = 4;
const GUARD_ADDRESS: u64 = 0x0000_7fff_ffff_f000;

#[repr(align(131072))]
struct ZoneBuffer([u8; ZONE_BYTES]);

static mut CR3S_ZONE_BUFFER: ZoneBuffer = ZoneBuffer([0; ZONE_BYTES]);
static CR3S_DOMAIN_OWNER: PhysicalMemoryDomainOwner = PhysicalMemoryDomainOwner::new();

#[derive(Clone, Copy)]
struct DedicatedZoneRegion {
    region: MemoryRegion,
}

impl MemoryRegionSource for DedicatedZoneRegion {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        if index == 0 {
            Some(self.region)
        } else {
            None
        }
    }
}

fn fail(class: &str, detail: u64) -> ! {
    serial::write_str("[CR3S-FAIL] class=");
    serial::write_str(class);
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CR3_SUSTAINED_FAILED\r\n");
    arch::x86_64::halt_forever();
}

pub(super) struct Cr3SustainedInputs<'ctx, 'active_view, 'candidate_view, 'slots, 'allocator, S>
where
    S: MemoryRegionSource + 'ctx,
    'active_view: 'ctx,
    'candidate_view: 'ctx,
    'slots: 'ctx,
    'allocator: 'ctx,
    'allocator: 'slots,
{
    pub(super) frame_allocator: &'ctx PhysicalFrameAllocator<'allocator, S>,
    pub(super) handoff_claim_words: &'ctx [AtomicUsize],
    pub(super) cpu_paging_state: PagingCpuState,
    pub(super) readiness: ActivationReadinessPhaseEvidence,
    pub(super) critical_page_table:
        &'ctx mut DetachedPageTable<'candidate_view, 'slots, 'allocator>,
    pub(super) page_table_inspector: &'ctx PageTableInspector<'active_view>,
    pub(super) hhdm_offset: u64,
}

/// Run the sustained candidate-root proof. Returns only on success, with
/// the original root restored and all workload accounting at baseline;
/// the caller then reclaims the candidate frames through the normal path.
#[inline(never)]
pub(super) fn run<S: MemoryRegionSource>(inputs: Cr3SustainedInputs<'_, '_, '_, '_, '_, S>) {
    let Cr3SustainedInputs {
        frame_allocator,
        handoff_claim_words,
        cpu_paging_state,
        readiness,
        critical_page_table,
        page_table_inspector,
        hhdm_offset,
    } = inputs;

    let mut model = Cr3sModel::new();

    // --- Baseline audit (old root) -------------------------------------
    if activation::interrupts_enabled() {
        fail("audit", 0);
    }
    let mut blocker_mask: u32 = 0;
    for blocker in arch::x86_64::activation_readiness::ActivationBlocker::ALL {
        if readiness.report.has_blocker(blocker) {
            blocker_mask |= 1u32 << (blocker as u32);
        }
    }
    if model.audit(blocker_mask).is_err() || !readiness.expected_no_go() {
        fail("blocker-mask", blocker_mask as u64);
    }
    let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
    let candidate_cr3 = readiness.report.candidate_cr3_value();
    let candidate_root = critical_page_table.root_physical_address();
    let capacity = critical_page_table.table_frame_capacity() as u64;
    let used = critical_page_table.used_table_frames() as u64;
    let mappings = critical_page_table.mapping_count() as u64;
    if candidate_cr3 == 0
        || (candidate_cr3 & !0xfff) != candidate_root
        || (old_cr3 & !0xfff) != cpu_paging_state.active_root_physical_address()
        || candidate_root == cpu_paging_state.active_root_physical_address()
    {
        fail("audit", candidate_cr3);
    }
    let pmm_baseline = frame_allocator.accounting_snapshot();
    if !pmm_baseline.is_consistent() || pmm_baseline.allocated_frames() != capacity {
        fail("audit", pmm_baseline.allocated_frames());
    }
    if handoff_claim_words
        .iter()
        .any(|word| word.load(core::sync::atomic::Ordering::Acquire) != 0)
    {
        fail("audit", 1);
    }
    // Guard address must be unmapped in the candidate root.
    match critical_page_table.translate(VirtualAddress::new(GUARD_ADDRESS)) {
        Ok(None) => {}
        _ => fail("guard-mapped", GUARD_ADDRESS),
    }
    // Zone buffer: kernel-image VA, physically contiguous, mapped in both
    // roots (candidate translation present for first and last page).
    // SAFETY: profile-only static, exclusively owned by this one-shot run.
    let zone_virtual = core::ptr::addr_of_mut!(CR3S_ZONE_BUFFER) as u64;
    if zone_virtual % PAGE_BYTES != 0 {
        fail("zone", zone_virtual);
    }
    let zone_physical = match page_table_inspector.translate(VirtualAddress::new(zone_virtual)) {
        Ok(Some(translation)) => translation.physical_address().value(),
        _ => fail("zone", 0),
    };
    for page in 0..ZONE_FRAMES {
        let va = zone_virtual + page * PAGE_BYTES;
        match page_table_inspector.translate(VirtualAddress::new(va)) {
            Ok(Some(translation))
                if translation.physical_address().value() == zone_physical + page * PAGE_BYTES => {}
            _ => fail("zone", page),
        }
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(Some(_)) => {}
            _ => fail("zone-candidate", page),
        }
    }

    // Dedicated Buddy zone over the buffer's physical frames. The buffer
    // is inside the kernel-image reservation, so the normal PMM cannot
    // issue these frames; the domain owner is one-shot and exclusive.
    let frame_size = match FrameSize::new(PAGE_BYTES) {
        Ok(size) => size,
        Err(_) => fail("zone", 2),
    };
    let source = DedicatedZoneRegion {
        region: MemoryRegion {
            base: zone_physical,
            length: ZONE_BYTES as u64,
            kind: MemoryRegionKind::Usable,
        },
    };
    // SAFETY: disjoint kernel-reserved subrange, proven contiguous above;
    // no other allocator owns it and interrupts are disabled.
    let domain = match unsafe { PhysicalMemoryDomain::claim_exclusive(&CR3S_DOMAIN_OWNER, source) }
    {
        Ok(domain) => domain,
        Err(_) => fail("zone", 3),
    };
    let mut pmm_reuse = [0u64; 1];
    let pmm = match PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse) {
        Ok(pmm) => pmm,
        Err(_) => fail("zone", 4),
    };
    // SAFETY: quiescent PMM over the exclusive test pool only.
    let handoff = match unsafe { pmm.into_handoff_domain() } {
        Ok(handoff) => handoff,
        Err(_) => fail("zone", 5),
    };
    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 1];
    let plan_count = match handoff.plan_zones(5, classes, &mut plans) {
        Ok(count) => count,
        Err(_) => fail("zone", 6),
    };
    if plan_count != 1
        || plans[0].base_address() != zone_physical
        || plans[0].frame_count() != ZONE_FRAMES
        || plans[0].order() != 5
    {
        fail("zone", plan_count as u64);
    }
    let mut claim_words = [AtomicUsize::new(0)];
    let claims = match handoff.claim_zone_plans(5, classes, &plans[..plan_count], &mut claim_words)
    {
        Ok(claims) => claims,
        Err(_) => fail("zone", 7),
    };
    let claim = match claims.claim(0) {
        Ok(claim) => claim,
        Err(_) => fail("zone", 8),
    };
    let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; 64];
    let mut allocation_bitmap = [0u64; 1];
    let zone = match claim.into_buddy_allocator(&mut free_blocks, &mut allocation_bitmap) {
        Ok(zone) => zone,
        Err(_) => fail("zone", 9),
    };
    let mut zones = [zone];
    let mut manager = match ClaimedBuddyZoneManager::new(&mut zones) {
        Ok(manager) => manager,
        Err(_) => fail("zone", 10),
    };
    match manager.audit() {
        Ok(accounting)
            if accounting.total_frames() == ZONE_FRAMES
                && accounting.free_frames() == ZONE_FRAMES
                && accounting.allocated_frames() == 0
                && accounting.is_quiescent() => {}
        _ => fail("zone", 11),
    }

    // HHDM readback reference: candidate root PML4 first entry via HHDM,
    // compared under the candidate with A/D bits masked.
    let hhdm_root_va = match hhdm_offset.checked_add(candidate_root + 511 * 8) {
        Some(address) => address,
        None => fail("hhdm", 0),
    };
    // SAFETY: candidate root frame is HHDM-reachable (readiness blocker 12
    // clear) and exclusively owned; read-only observation.
    let root_entry_before = unsafe { core::ptr::read_volatile(hhdm_root_va as *const u64) };
    if root_entry_before == 0 {
        fail("hhdm", 1);
    }

    let (smep_advertised, smap_advertised) = activation::smep_smap_advertised();

    serial::write_str("[CR3S-BASE] blocker_mask=");
    serial::write_dec_u64(blocker_mask as u64);
    serial::write_str(" blockers=21 candidate_capacity=");
    serial::write_dec_u64(capacity);
    serial::write_str(" candidate_used=");
    serial::write_dec_u64(used);
    serial::write_str(" mappings=");
    serial::write_dec_u64(mappings);
    serial::write_str(" pmm_allocated=");
    serial::write_dec_u64(pmm_baseline.allocated_frames());
    serial::write_str(" zone_frames=");
    serial::write_dec_u64(ZONE_FRAMES);
    serial::write_str(" guard_unmapped=1 smep_advertised=");
    serial::write_dec_u64(smep_advertised as u64);
    serial::write_str(" smap_advertised=");
    serial::write_dec_u64(smap_advertised as u64);
    serial::write_str(" production_no_go=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CR3_SUSTAINED_BASE\r\n");

    // --- Switch to candidate -------------------------------------------
    // SAFETY: 21-blocker audit passed with only the production NO-GO
    // blocker; candidate preserves kernel text/data/stack/descriptors/
    // HHDM/serial; IF=0; single BSP. SMEP/SMAP enabled only if advertised.
    let prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
    let cr4_under = activation::current_cr4();
    if model.switch_to_candidate().is_err() {
        fail("state", 0);
    }
    // SAFETY: see above; flush policy matches the readiness TLB plan.
    unsafe { activation::load_cr3_sustained(candidate_cr3) };
    if activation::observed_cr3() != candidate_cr3 || activation::interrupts_enabled() {
        fail("switch", activation::observed_cr3());
    }
    serial::write_str("[CR3S-LOAD] candidate_active=1 if=0 smep_enabled=");
    serial::write_dec_u64((cr4_under & (1 << 20) != 0) as u64);
    serial::write_str(" smap_enabled=");
    serial::write_dec_u64((cr4_under & (1 << 21) != 0) as u64);
    serial::write_str(" serial_under_candidate=1\r\n");

    // HHDM readback under candidate.
    // SAFETY: same HHDM reachability, now through candidate tables.
    let root_entry_under = unsafe { core::ptr::read_volatile(hhdm_root_va as *const u64) };
    if root_entry_under & !0x60 != root_entry_before & !0x60 {
        fail("hhdm", root_entry_under);
    }

    // --- Workload under candidate: Buddy arena + heap + Buddy pairs ----
    let arena_allocation = match manager.allocate(ARENA_ORDER, None) {
        Ok(Some(allocation)) => allocation,
        _ => fail("buddy-arena", 0),
    };
    if arena_allocation.frame_count() != ARENA_FRAMES {
        fail("buddy-arena", arena_allocation.frame_count());
    }
    let arena_offset = match arena_allocation.physical_start().checked_sub(zone_physical) {
        Some(offset) if offset % PAGE_BYTES == 0 => offset as usize,
        _ => fail("buddy-arena", arena_allocation.physical_start()),
    };
    let arena_bytes = (ARENA_FRAMES * PAGE_BYTES) as usize;
    // SAFETY: arena frames exclusively owned via Buddy token; accessed
    // through the kernel-image alias mapped identically in both roots.
    let arena = unsafe {
        core::slice::from_raw_parts_mut(
            (zone_virtual as usize + arena_offset) as *mut u8,
            arena_bytes,
        )
    };
    arena.fill(0);
    let mut heap = KernelHeap::new(arena);
    let mut offsets = [0usize; HEAP_BLOCKS as usize];
    for (index, offset_slot) in offsets.iter_mut().enumerate() {
        let class = [0usize, 2, 4, 6][index % 4];
        let offset = match heap.allocate(SIZE_CLASSES[class], 16) {
            Ok(offset) => offset,
            Err(error) => fail("heap-alloc", error as u64),
        };
        match heap.payload_mut(offset) {
            Some(payload) => {
                for (byte_index, byte) in payload.iter_mut().enumerate() {
                    *byte = (index.wrapping_mul(31).wrapping_add(byte_index) & 0xff) as u8;
                }
            }
            None => fail("heap-pattern", index as u64),
        }
        *offset_slot = offset;
    }
    for (index, &offset) in offsets.iter().enumerate() {
        match heap.payload_mut(offset) {
            Some(payload) => {
                for (byte_index, &byte) in payload.iter().enumerate() {
                    if byte != (index.wrapping_mul(31).wrapping_add(byte_index) & 0xff) as u8 {
                        fail("heap-pattern", index as u64);
                    }
                }
            }
            None => fail("heap-pattern", index as u64),
        }
    }
    for &offset in offsets.iter() {
        if heap.free(offset).is_err() {
            fail("heap-free", offset as u64);
        }
    }
    let double_free_rejected = heap.free(offsets[0]) == Err(HeapError::DoubleFree);
    let heap_accounting = heap.accounting();
    if !double_free_rejected
        || heap_accounting.live_blocks != 0
        || heap_accounting.live_bytes != 0
        || heap_accounting.allocations != HEAP_BLOCKS
        || heap_accounting.frees != HEAP_BLOCKS
    {
        fail("heap-accounting", heap_accounting.allocations);
    }
    drop(heap);

    let mut buddy_pairs_done = 0u64;
    for pair in 0..BUDDY_PAIRS {
        let order = (pair % 2) as u8;
        let allocation = match manager.allocate(order, None) {
            Ok(Some(allocation)) => allocation,
            _ => fail("buddy-pair", pair),
        };
        if manager.free(allocation).is_err() {
            fail("buddy-pair", pair);
        }
        buddy_pairs_done += 1;
    }
    if manager.free(arena_allocation).is_err() {
        fail("buddy-arena", 1);
    }
    match manager.audit() {
        Ok(accounting)
            if accounting.free_frames() == ZONE_FRAMES
                && accounting.allocated_frames() == 0
                && accounting.is_quiescent() => {}
        _ => fail("buddy-accounting", 0),
    }
    if model
        .record_workload(HEAP_BLOCKS, HEAP_BLOCKS, buddy_pairs_done, buddy_pairs_done)
        .is_err()
    {
        fail("accounting", buddy_pairs_done);
    }
    serial::write_str("[CR3S-UNDER] heap_allocations=");
    serial::write_dec_u64(heap_accounting.allocations);
    serial::write_str(" heap_frees=");
    serial::write_dec_u64(heap_accounting.frees);
    serial::write_str(" heap_live=0 double_free_rejected=1 buddy_pairs=");
    serial::write_dec_u64(buddy_pairs_done);
    serial::write_str(" buddy_free=");
    serial::write_dec_u64(ZONE_FRAMES);
    serial::write_str(" hhdm_readback=1\r\n");

    // --- One authorized guard #PF under candidate -----------------------
    if !activation::arm_sustained_guard_fault(candidate_cr3, GUARD_ADDRESS) {
        fail("fault-arm", 0);
    }
    // SAFETY: authorization armed for exact guard/candidate/RIP; guard
    // proven unmapped in candidate; IF=0; dispatcher resumes only on
    // exact vector/error/CR2/RIP/CS/CR3 match.
    unsafe { activation::run_sustained_guard_probe(GUARD_ADDRESS) };
    let (fault_cr2, fault_error) = activation::sustained_fault_evidence();
    if !activation::sustained_guard_fault_recovered()
        || fault_cr2 != GUARD_ADDRESS
        || fault_error != 0
        || activation::observed_cr3() != candidate_cr3
    {
        fail("fault", fault_cr2);
    }
    if model.guard_fault_recovered(true).is_err() {
        fail("state", 1);
    }

    // --- Switch back -----------------------------------------------------
    if model.switch_back().is_err() {
        fail("state", 2);
    }
    // SAFETY: rollback root audited reachable through candidate HHDM
    // (blocker 13 clear); IF=0; exact old CR3 restored with flush policy.
    unsafe { activation::load_cr3_sustained(old_cr3) };
    // SAFETY: prior_cr4 came from enable_smep_smap_if_advertised above.
    unsafe { activation::restore_cr4(prior_cr4) };
    if activation::observed_cr3() != old_cr3
        || activation::interrupts_enabled()
        || activation::current_cr4() != prior_cr4
    {
        fail("switch-back", activation::observed_cr3());
    }
    let pmm_after = frame_allocator.accounting_snapshot();
    if !pmm_after.is_consistent()
        || pmm_after.allocated_frames() != pmm_baseline.allocated_frames()
        || handoff_claim_words
            .iter()
            .any(|word| word.load(core::sync::atomic::Ordering::Acquire) != 0)
    {
        fail("baseline", pmm_after.allocated_frames());
    }

    serial::write_str("[CR3S-RESULT] switches_to_candidate=1 switches_back=1 heap_allocations=");
    serial::write_dec_u64(heap_accounting.allocations);
    serial::write_str(" heap_frees=");
    serial::write_dec_u64(heap_accounting.frees);
    serial::write_str(" buddy_claims=");
    serial::write_dec_u64(buddy_pairs_done);
    serial::write_str(" buddy_returns=");
    serial::write_dec_u64(buddy_pairs_done);
    serial::write_str(" guard_faults=1 fault_error=0 old_root_restored=1 pmm_allocated=");
    serial::write_dec_u64(pmm_after.allocated_frames());
    serial::write_str(" candidate_capacity=");
    serial::write_dec_u64(capacity);
    serial::write_str(" reclaim_pending=1 production_no_go=1 retained=0\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CR3_SUSTAINED_PASSED\r\n");
    core::hint::black_box(&manager);
    core::hint::black_box(&claims);
    core::hint::black_box(&handoff);
}
