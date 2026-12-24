// SPDX-License-Identifier: MIT OR Apache-2.0
//! GATE-02 live production runtime (ADR-084/085).
//!
//! Normal boot only (cfg-gated by the orchestrator; every isolated
//! QEMU test feature implies one of the excluded features). Runs
//! after the final Buddy commit on the GATE-01 production root:
//! claim and retain the KH-01 heap arena, publish the APIC MMIO
//! window permanently into the active root (atomic PTE CAS,
//! exact-UC PAT alias audit, no unmap, no baseline restore),
//! calibrate and audit the LAPIC with IF clear, install permanent
//! 0x40/0xFF gates, run the schedpol policy engine (Q=4, four
//! kernel compute workers on guarded stacks, sleep/yield/heap-lock
//! script, boot as `sti; hlt` idle), then controlled stop:
//! initial count 0, LVTT masked, IF clear, final audit, and
//! return to `terminal_checks::finalize_bootstrap` (one terminal
//! path). Window, gates, arena, stacks and table frames stay
//! retained (`retained=1`); only the tick stops. Every failure is
//! classed `[RT-FAIL]`, retained, and halts in place: post-commit
//! there is no rollback.
//!
//! Timing evidence is count-based only: tick/EOI/ISR identities,
//! classification sum, preemption floors, sleep lower bounds and
//! the 512-tick watchdog cap. No elapsed-time bound is asserted.

use core::cell::RefCell;
use core::sync::atomic::{AtomicU64, Ordering};

use super::apic_resources::CandidateResources;
use crate::arch;
use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::arch::x86_64::direct_map::DirectMapView;
use crate::arch::x86_64::exceptions::schedpol as gates;
use crate::arch::x86_64::exceptions::userpreempt as init_gates;
use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
use crate::arch::x86_64::interrupts::active_apic_transaction::{
    calibration, delivery_prep, isr, timer,
};
use crate::arch::x86_64::paging_inspect::{PageTableInspector, PageTableLeafRecord};
use crate::arch::x86_64::pat::PatSnapshot;
use crate::arch::x86_64::{activation, serial};
use crate::memory::{self, VirtualAddress};
use crate::runtime::{RuntimeEvidence, RuntimeModel, TickClass};
use crate::schedpol;

const PAGE_BYTES: u64 = 4096;
const ARENA_ORDER: u8 = 6;
const ARENA_FRAMES: u64 = 1 << ARENA_ORDER;
const ARENA_BYTES: usize = (ARENA_FRAMES * PAGE_BYTES) as usize;
/// Guarded worker-stack window (CR3-02 window, now permanent in
/// the production root): guard page below each 16 KiB stack plus
/// one trailing guard, all non-present.
const STACK_WINDOW_BASE: u64 = 0xffff_fe02_0000_0000;
const STACK_SLOT_BYTES: u64 = 20 * 1024;
const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const NX_BIT: u64 = 1 << 63;
const TABLE_ENTRY_FLAGS: u64 = PRESENT | WRITABLE | NX_BIT;
const MASKED: u32 = 1 << 16;
const PERIODIC: u32 = 1 << 17;
const STAGED: u32 = MASKED | PERIODIC | 0x40;
const UNMASKED: u32 = PERIODIC | 0x40;
const SVR_ENABLE: u32 = 0x1ff;

fn fail(class: &str, detail: u64) -> ! {
    // Best-effort tick stop only when the window is already
    // published and gates installed is unknowable here; pre-live
    // failures have IF clear and a masked LVTT by construction,
    // and a guessed EOI is never attempted. Halt retained.
    serial::write_str("[RT-FAIL] class=");
    serial::write_str(class);
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_FAILED\r\n");
    arch::x86_64::halt_forever();
}

fn mmio_read(offset: usize) -> u32 {
    // SAFETY: caller audited the exact-UC APIC alias at
    // APIC_MMIO_WINDOW_BASE; offsets are aligned LAPIC registers.
    unsafe {
        core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
            (APIC_MMIO_WINDOW_BASE as usize) + offset,
        ))
    }
}

fn mmio_write(offset: usize, value: u32) {
    // SAFETY: as mmio_read; writes are the audited arm/stop
    // sequence only (LVTT, initial count, SVR, masked LVTs).
    unsafe {
        core::ptr::write_volatile(
            core::ptr::without_provenance_mut::<u32>((APIC_MMIO_WINDOW_BASE as usize) + offset),
            value,
        );
    }
}

fn invlpg(address: u64) {
    // SAFETY: local invalidation of a just-published or guard
    // page on the single BSP with IF clear; no other CPU exists.
    unsafe {
        core::arch::asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
    }
}

/// Write one offline table entry through the HHDM alias of a
/// claimed, zeroed table frame and verify the readback.
fn write_entry(hhdm_offset: u64, table_physical: u64, index: usize, value: u64) {
    let slot = (hhdm_offset + table_physical) as *mut u64;
    // SAFETY: table_physical is an exclusively claimed Buddy frame
    // covered by the audited HHDM; index < 512; IF clear.
    unsafe {
        core::ptr::write_volatile(slot.add(index), value);
        if core::ptr::read_volatile(slot.add(index)) != value {
            fail("publication", table_physical);
        }
    }
}

fn read_entry(hhdm_offset: u64, table_physical: u64, index: usize) -> u64 {
    let slot = (hhdm_offset + table_physical) as *const u64;
    // SAFETY: as write_entry; read-only.
    unsafe { core::ptr::read_volatile(slot.add(index)) }
}

/// Atomic publication of one parent entry (ADR-052/053 shape):
/// CAS the exact zero slot to the desired entry; a competing or
/// pre-existing entry is a retained failure, never overwritten.
fn publish_entry(
    direct_map: &DirectMapView,
    table_physical: u64,
    index: usize,
    desired: u64,
) -> bool {
    // SAFETY: table_physical is a live page-table frame mapped by
    // the audited HHDM (production root or retained runtime
    // table); IF clear, single BSP, no other writer.
    let entries = match unsafe { direct_map.mapped_page_entries(table_physical) } {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    let slot = entries.as_ptr().wrapping_add(index);
    if slot as usize % core::mem::align_of::<AtomicU64>() != 0 {
        return false;
    }
    // SAFETY: aligned in-page word; borrow ends with the CAS.
    let word = unsafe { AtomicU64::from_ptr(slot) };
    word.compare_exchange(0, desired, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

pub(super) struct RuntimeInputs<'a> {
    pub(super) hhdm_offset: u64,
    pub(super) direct_map: &'a DirectMapView,
    pub(super) gate_retained_addresses: &'a [u64],
    pub(super) apic_resources: Option<CandidateResources>,
}

/// Run the GATE-02a runtime. Returns only on the clean terminal
/// state (tick stopped, IF clear, everything retained); the
/// caller then runs the one terminal path. Failure halts here.
#[inline(never)]
pub(super) fn run<S: memory::MemoryRegionSource>(
    manager: &mut memory::ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    inputs: RuntimeInputs<'_>,
) {
    let RuntimeInputs {
        hhdm_offset,
        direct_map,
        gate_retained_addresses,
        apic_resources,
    } = inputs;
    let mut model = RuntimeModel::new();
    if activation::interrupts_enabled() {
        fail("audit", 0);
    }
    let root = activation::observed_cr3() & !0xfff;
    if root == 0 || !gate_retained_addresses.contains(&root) {
        fail("audit", root);
    }
    let baseline = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 1),
    };
    let buddy_free_before = baseline.free_frames();
    let buddy_alloc_before = baseline.allocated_frames();
    if buddy_alloc_before != gate_retained_addresses.len() as u64 {
        fail("audit", buddy_alloc_before);
    }
    let Some((apic_physical, clock, cpu_features)) =
        apic_resources.and_then(|resources| resources.production_runtime_inputs())
    else {
        fail("apic-resources", 0);
    };

    // Heap arena: KH-01 64-frame claim, retained for the boot.
    let arena_allocation = match manager.allocate(ARENA_ORDER, None) {
        Ok(Some(allocation)) => allocation,
        _ => fail("arena-claim", 0),
    };
    if arena_allocation.frame_count() != ARENA_FRAMES
        || arena_allocation.physical_start() % ARENA_BYTES as u64 != 0
    {
        fail("arena-claim", arena_allocation.physical_start());
    }
    let arena_virtual = match hhdm_offset.checked_add(arena_allocation.physical_start()) {
        Some(address) => address,
        None => fail("arena-claim", 1),
    };
    // SAFETY: exclusively claimed Buddy frames under the audited
    // HHDM; zeroed before the heap is constructed over them.
    unsafe {
        core::ptr::write_bytes(arena_virtual as *mut u8, 0, ARENA_BYTES);
    }

    // Table frames for both windows: PDPT + PD + PT (APIC) and
    // PD + PT (guarded stacks), claimed and zeroed offline.
    let mut table_physical = [0u64; 5];
    let mut table_allocations: [Option<_>; 5] = [const { None }; 5];
    for slot in 0..5 {
        let allocation = match manager.allocate(0, None) {
            Ok(Some(allocation)) => allocation,
            _ => fail("table-claim", slot as u64),
        };
        if allocation.frame_count() != 1 || allocation.physical_start() % PAGE_BYTES != 0 {
            fail("table-claim", allocation.physical_start());
        }
        let virtual_address = hhdm_offset + allocation.physical_start();
        // SAFETY: as arena zeroing; one exclusively claimed frame.
        unsafe {
            core::ptr::write_bytes(virtual_address as *mut u8, 0, PAGE_BYTES as usize);
        }
        table_physical[slot] = allocation.physical_start();
        table_allocations[slot] = Some(allocation);
    }
    let [pdpt, pd_apic, pt_apic, pd_stack, pt_stack] = table_physical;

    serial::write_str("[RT-BASE] root=");
    serial::write_hex_u64(root);
    for (key, value) in [
        (" gate_retained=", gate_retained_addresses.len() as u64),
        (" arena_frames=", ARENA_FRAMES),
        (" table_frames=", 5),
        (" buddy_free_before=", buddy_free_before),
        (" buddy_alloc_before=", buddy_alloc_before),
        (" workers=", schedpol::WORKERS as u64),
        (" quantum=", schedpol::QUANTUM_TICKS),
        (" tick_cap=", schedpol::TICK_CAP),
        (" init_pid=", crate::runtime::INIT_PID),
        (" init_frames=", crate::runtime::INIT_FRAMES),
        (" init_tick_cap=", crate::runtime::INIT_TICK_CAP),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" apic_window=");
    serial::write_hex_u64(APIC_MMIO_WINDOW_BASE);
    serial::write_str(" stack_window=");
    serial::write_hex_u64(STACK_WINDOW_BASE);
    serial::write_str(" if=0\r\n");

    // Preflight on the production root: both windows and every
    // guard unmapped, no pre-existing APIC alias, PML4 slot 508
    // empty. Any surprise fails closed before publication.
    // SAFETY: CR3 names the GATE-01 production root; its tables
    // and every Buddy frame are HHDM-covered (candidate HHDM
    // audit); IF clear, single BSP, no concurrent mutation.
    let inspector = match unsafe { PageTableInspector::current(direct_map) } {
        Ok(inspector) => inspector,
        Err(_) => fail("publication", 0),
    };
    if read_entry(hhdm_offset, root, 508) != 0 {
        fail("publication", 508);
    }
    for address in [
        APIC_MMIO_WINDOW_BASE - PAGE_BYTES,
        APIC_MMIO_WINDOW_BASE,
        APIC_MMIO_WINDOW_BASE + PAGE_BYTES,
        STACK_WINDOW_BASE,
        STACK_WINDOW_BASE + schedpol::WORKERS as u64 * STACK_SLOT_BYTES,
    ] {
        match inspector.translate(VirtualAddress::new(address)) {
            Ok(None) => {}
            _ => fail("publication", address),
        }
    }
    let mut aliases = [PageTableLeafRecord::EMPTY; 8];
    match inspector.collect_physical_aliases(apic_physical, PAGE_BYTES, &mut aliases) {
        Ok(0) => {}
        _ => fail("apic-alias", apic_physical),
    }
    // SAFETY: CPL0 CPUID snapshot; PAT is not written in boot.
    let pat = match unsafe { PatSnapshot::capture(cpu_features) } {
        Ok(pat) => pat,
        Err(_) => fail("apic-alias", 1),
    };
    let Some(uc_index) = pat.uncacheable_index() else {
        fail("apic-alias", 2);
    };

    // Build the offline APIC subtree, then publish it with one
    // atomic PML4 CAS. Permanent: no unmap path exists here.
    write_entry(hhdm_offset, pdpt, 0, pd_apic | TABLE_ENTRY_FLAGS);
    write_entry(hhdm_offset, pd_apic, 0, pt_apic | TABLE_ENTRY_FLAGS);
    write_entry(
        hhdm_offset,
        pt_apic,
        0,
        apic_physical | TABLE_ENTRY_FLAGS | uc_index.leaf_flags_4k(),
    );
    if !publish_entry(direct_map, root, 508, pdpt | TABLE_ENTRY_FLAGS) {
        fail("publication", 1);
    }
    invlpg(APIC_MMIO_WINDOW_BASE - PAGE_BYTES);
    invlpg(APIC_MMIO_WINDOW_BASE);
    invlpg(APIC_MMIO_WINDOW_BASE + PAGE_BYTES);

    // Post-publication audit: exact leaf, guards still absent,
    // complete alias inventory is the single exact-UC alias.
    match inspector.translate(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
        Ok(Some(translation))
            if translation.physical_address().value() == apic_physical
                && translation.permissions().is_writable()
                && !translation.permissions().is_user_accessible()
                && !translation.permissions().is_executable()
                && translation.pat_index() == uc_index.value() => {}
        _ => fail("apic-alias", 3),
    }
    for guard in [
        APIC_MMIO_WINDOW_BASE - PAGE_BYTES,
        APIC_MMIO_WINDOW_BASE + PAGE_BYTES,
    ] {
        match inspector.translate(VirtualAddress::new(guard)) {
            Ok(None) => {}
            _ => fail("apic-alias", guard),
        }
    }
    let alias_count =
        match inspector.collect_physical_aliases(apic_physical, PAGE_BYTES, &mut aliases) {
            Ok(count) => count,
            Err(_) => fail("apic-alias", 4),
        };
    if alias_count != 1 {
        fail("apic-alias", alias_count as u64);
    }
    // SAFETY: complete production-root alias inventory just
    // collected for this page; PAT snapshot from the same boot.
    let alias_audit = match unsafe { pat.audit_mmio_page_aliases(apic_physical, &aliases[..1]) } {
        Ok(audit) => audit,
        Err(_) => fail("apic-alias", 5),
    };
    if alias_audit.pat_index() != uc_index {
        fail("apic-alias", 6);
    }
    if model.publish().is_err() {
        fail("state", 0);
    }

    // Calibration + baseline audit, IF=0 (WP06-10/12 rules via
    // the proven probes; LVTT stays masked throughout).
    let initial_timer = timer::OFFSETS.map(mmio_read);
    let initial_isr = isr::OFFSETS.map(mmio_read);
    let calibration = match calibration::probe(
        clock,
        |clock| clock.read_port(),
        &initial_timer,
        &initial_isr,
        mmio_read,
        |value| mmio_write(0x380, value),
    ) {
        Some(measurement) => measurement,
        None => fail("calibration", 0),
    };
    if !matches!(timer::decode(&initial_timer), timer::State::Idle(_))
        || isr::InService::decode(&initial_isr) != isr::InService::Idle
        || mmio_read(0x320) != initial_timer[0]
    {
        fail("audit", 2);
    }
    let audit_words = delivery_prep::OFFSETS.map(mmio_read);
    let audit = match delivery_prep::decode(audit_words) {
        Some(audit) => audit,
        None => fail("audit", 3),
    };
    if audit_words[1] >= 0x40 {
        fail("tpr-blocks", u64::from(audit_words[1]));
    }
    let svr_enabled = audit_words[0] & 0x100 != 0;
    if svr_enabled && audit_words[0] & 0xff != 0xff {
        fail("svr-vector", u64::from(audit_words[0]));
    }
    let (initial_count, pred_min, pred_max) =
        match calibration::plan_one_ms(calibration.lower, calibration.upper) {
            Some(plan) => plan,
            None => fail("plan", calibration.lower),
        };
    if model.calibrate().is_err() {
        fail("state", 1);
    }

    serial::write_str("[RT-APIC] window=");
    serial::write_hex_u64(APIC_MMIO_WINDOW_BASE);
    serial::write_str(" apic_phys=");
    serial::write_hex_u64(apic_physical);
    for (key, value) in [
        (" aliases=", 1u64),
        (" pat_uc_index=", u64::from(uc_index.value())),
        (" exact_uc=1 calibration_lower=", calibration.lower),
        (" calibration_upper=", calibration.upper),
        (" initial_count=", u64::from(initial_count)),
        (" pred_min_pm=", pred_min),
        (" pred_max_pm=", pred_max),
        (" svr=", u64::from(audit_words[0])),
        (" tpr=", u64::from(audit_words[1])),
        (" lvtt=", u64::from(initial_timer[0])),
        (" unmasked_lvt=", u64::from(audit.unmasked_lvt)),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" published=1 retained=1 if=0\r\n");

    // Permanent gates, installed before any unmask so a delivery
    // from the SVR-enable write already has a handler.
    if !gates::install(APIC_MMIO_WINDOW_BASE) {
        fail("gates", 0);
    }
    if !gates::arm() {
        fail("arm", 0);
    }

    // Shared arm/close state behind RefCell for the engine
    // callbacks; IF is clear whenever a callback runs.
    struct ArmState {
        model: RuntimeModel,
        failure: Option<&'static str>,
        masked_lvt: u64,
        svr_writes: u64,
        closure_latched: u64,
        init_closure_latched: u64,
        init_gate_snapshot: (u32, u32, u32, u32, u32),
        load_before: u32,
        load_after: u32,
    }
    let state = RefCell::new(ArmState {
        model,
        failure: None,
        masked_lvt: 0,
        svr_writes: 0,
        closure_latched: 0,
        init_closure_latched: 0,
        init_gate_snapshot: (0, 0, 0, 0, 0),
        load_before: 0,
        load_after: 0,
    });

    let mut publish_stacks = |stack_physical: &[u64; schedpol::WORKERS as usize]| -> bool {
        // Offline guarded-stack subtree, then one atomic PDPT CAS.
        write_entry(hhdm_offset, pd_stack, 0, pt_stack | TABLE_ENTRY_FLAGS);
        for (slot, &physical) in stack_physical.iter().enumerate() {
            for page in 0..4u64 {
                let index = slot * 5 + 1 + page as usize;
                write_entry(
                    hhdm_offset,
                    pt_stack,
                    index,
                    (physical + page * PAGE_BYTES) | TABLE_ENTRY_FLAGS,
                );
            }
        }
        if !publish_entry(direct_map, pdpt, 8, pd_stack | TABLE_ENTRY_FLAGS) {
            return false;
        }
        let window_pages = schedpol::WORKERS as u64 * 5 + 1;
        for page in 0..window_pages {
            invlpg(STACK_WINDOW_BASE + page * PAGE_BYTES);
        }
        // Audit: guard leaves absent, stack leaves exact.
        for slot in 0..schedpol::WORKERS as u64 {
            let guard = STACK_WINDOW_BASE + slot * STACK_SLOT_BYTES;
            match inspector.translate(VirtualAddress::new(guard)) {
                Ok(None) => {}
                _ => return false,
            }
            for page in [0u64, 3] {
                let va = guard + PAGE_BYTES + page * PAGE_BYTES;
                match inspector.translate(VirtualAddress::new(va)) {
                    Ok(Some(translation))
                        if translation.physical_address().value()
                            == stack_physical[slot as usize] + page * PAGE_BYTES
                            && translation.permissions().is_writable()
                            && !translation.permissions().is_user_accessible()
                            && !translation.permissions().is_executable() => {}
                    _ => return false,
                }
            }
        }
        match inspector.translate(VirtualAddress::new(
            STACK_WINDOW_BASE + schedpol::WORKERS as u64 * STACK_SLOT_BYTES,
        )) {
            Ok(None) => true,
            _ => false,
        }
    };

    let mut arm_timer = || -> bool {
        let mut state = state.borrow_mut();
        // Mask non-timer LVTs permanently (WP06-13 rule); GATE-02a
        // routes no external IRQ and restores no baseline.
        for index in 0..5 {
            let entry = audit_words[2 + index];
            if entry & MASKED == 0 {
                let offset = delivery_prep::OFFSETS[2 + index];
                mmio_write(offset, entry | MASKED);
                state.masked_lvt += 1;
                if mmio_read(offset) != entry | MASKED {
                    state.failure = Some("mask-lvt");
                    return false;
                }
            }
        }
        if !svr_enabled {
            mmio_write(0xf0, SVR_ENABLE);
            state.svr_writes += 1;
            if mmio_read(0xf0) != SVR_ENABLE {
                state.failure = Some("svr-enable");
                return false;
            }
        }
        // Stage masked periodic, load inside a PM bracket with
        // exact readback, then unmask. IF still clear in boot;
        // the first expiry can only latch IRR until the first
        // worker trampoline sti.
        mmio_write(0x320, STAGED);
        if mmio_read(0x320) != STAGED {
            state.failure = Some("stage");
            return false;
        }
        state.load_before = clock.read_port();
        mmio_write(0x380, initial_count);
        let readback = mmio_read(0x380);
        state.load_after = clock.read_port();
        if readback != initial_count {
            state.failure = Some("load");
            return false;
        }
        if state.model.gate().is_err() || state.model.arm().is_err() {
            state.failure = Some("state");
            return false;
        }
        mmio_write(0x320, UNMASKED);
        if mmio_read(0x320) != UNMASKED {
            state.failure = Some("unmask");
            return false;
        }
        serial::write_str("[RT-LIVE] lvtt=");
        serial::write_dec_u64(u64::from(UNMASKED));
        serial::write_str(" vector=64 spurious_vector=255 quantum=4 workers=4 tick_cap=512");
        serial::write_str(" masked_lvt=");
        serial::write_dec_u64(state.masked_lvt);
        serial::write_str(" svr_writes=");
        serial::write_dec_u64(state.svr_writes);
        serial::write_str(" gates_permanent=1 retained=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_LIVE\r\n");
        true
    };

    let mut close_timer = || -> bool {
        let mut state = state.borrow_mut();
        // Controlled stop: initial count 0, LVTT masked periodic,
        // IF clear. No baseline restore, no EOI, no drain. A
        // latched IRR bit from an expiry after the last exit is
        // counted (KS-01b closure rule); tick/EOI/ISR identities
        // below are the duplicate-delivery proof.
        mmio_write(0x380, 0);
        mmio_write(0x320, STAGED);
        if mmio_read(0x380) != 0 || mmio_read(0x320) != STAGED {
            state.failure = Some("stop");
            return false;
        }
        let timer_now = timer::OFFSETS.map(mmio_read);
        state.closure_latched = u64::from(timer_now[6] & 1);
        let isr_now = isr::OFFSETS.map(mmio_read);
        if isr::InService::decode(&isr_now) != isr::InService::Idle {
            state.failure = Some("isr-evidence");
            return false;
        }
        true
    };

    let snapshot = schedpol::execute_production(
        manager,
        hhdm_offset,
        arena_virtual,
        ARENA_BYTES,
        STACK_WINDOW_BASE,
        &mut publish_stacks,
        &mut arm_timer,
        &mut close_timer,
    );

    // --- Worker phase audit (GATE-02a evidence, unchanged) ---
    let (ticks, eois, spurious, isr_evidence, need_resched) = gates::snapshot();
    if !gates::close() {
        fail("state", 2);
    }
    if spurious != 0 {
        fail("spurious", u64::from(spurious));
    }
    if snapshot.abort != 0 || u64::from(ticks) >= schedpol::TICK_CAP {
        fail("tick-cap", u64::from(ticks));
    }
    if eois != ticks {
        fail("eoi", u64::from(eois));
    }
    if isr_evidence != ticks || need_resched != 0 {
        fail("isr-evidence", u64::from(isr_evidence));
    }
    if activation::interrupts_enabled() {
        fail("audit", 4);
    }
    let classified = snapshot.preemptions - snapshot.deferred_preemptions
        + snapshot.quantum_ticks
        + snapshot.solo_ticks
        + snapshot.idle_ticks;
    if classified != u64::from(ticks) || snapshot.stop_ticks != 0 || snapshot.kills != 0 {
        fail("accounting", classified);
    }
    {
        let mut state = state.borrow_mut();
        if let Some(class) = state.failure {
            fail(class, 0);
        }
        for _ in 0..classified {
            if state.model.tick(TickClass::WorkerQuantum).is_err() {
                fail("tick-cap", u64::from(ticks));
            }
        }
        if state.model.workers_done().is_err() {
            fail("state", 3);
        }
    }
    // Wake evidence replayed from the engine wake sequence.
    let mut sequence = snapshot.wake_sequence;
    let mut wake_ids = [0u64; 8];
    for index in (0..8).rev() {
        wake_ids[index] = sequence % 10;
        sequence /= 10;
    }
    if sequence != 0 || wake_ids.iter().any(|&id| id == 0 || id > 4) {
        fail("accounting", snapshot.wake_sequence);
    }
    for (index, id) in wake_ids.iter().enumerate() {
        serial::write_str("[RT-WAKE] seq=");
        serial::write_dec_u64(index as u64 + 1);
        serial::write_str(" id=");
        serial::write_dec_u64(*id);
        serial::write_str(" source=wake-sequence\r\n");
    }

    // --- Init phase (GATE-02b): claim retained init frames ---
    let mut init_physical = [0u64; 10];
    let mut init_allocations: [Option<_>; 10] = [const { None }; 10];
    for slot in 0..10 {
        let allocation = match manager.allocate(0, None) {
            Ok(Some(allocation)) => allocation,
            _ => fail("init-frame-claim", slot as u64),
        };
        if allocation.frame_count() != 1 || allocation.physical_start() % PAGE_BYTES != 0 {
            fail("init-frame-claim", allocation.physical_start());
        }
        let virtual_address = hhdm_offset + allocation.physical_start();
        // SAFETY: exclusively claimed Buddy frame under HHDM.
        unsafe {
            core::ptr::write_bytes(virtual_address as *mut u8, 0, PAGE_BYTES as usize);
        }
        init_physical[slot] = allocation.physical_start();
        init_allocations[slot] = Some(allocation);
    }

    // Swap timer gates schedpol -> userpreempt with IF clear and
    // the tick stopped/masked; then stage/load/unmask exactly as
    // the worker arm. Descriptors/syscall gate already permanent
    // (installed by execute_production_init before this callback).
    let mut arm_init = || -> bool {
        let mut state = state.borrow_mut();
        if !gates::remove() {
            state.failure = Some("init-gates");
            return false;
        }
        if !init_gates::install(APIC_MMIO_WINDOW_BASE) || !init_gates::arm() {
            state.failure = Some("init-gates");
            return false;
        }
        mmio_write(0x320, STAGED);
        if mmio_read(0x320) != STAGED {
            state.failure = Some("init-stage");
            return false;
        }
        mmio_write(0x380, initial_count);
        if mmio_read(0x380) != initial_count {
            state.failure = Some("init-load");
            return false;
        }
        if state.model.init_arm().is_err() {
            state.failure = Some("state");
            return false;
        }
        mmio_write(0x320, UNMASKED);
        if mmio_read(0x320) != UNMASKED {
            state.failure = Some("init-unmask");
            return false;
        }
        serial::write_str("[RT-INIT-LIVE] lvtt=");
        serial::write_dec_u64(u64::from(UNMASKED));
        serial::write_str(
            " vector=64 spurious_vector=255 syscall_vector=128 quantum=4 pid=1 tick_cap=1024 gates_permanent=1 retained=1\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_INIT_LIVE\r\n");
        true
    };
    let mut close_init = || -> bool {
        let mut state = state.borrow_mut();
        mmio_write(0x380, 0);
        mmio_write(0x320, STAGED);
        if mmio_read(0x380) != 0 || mmio_read(0x320) != STAGED {
            state.failure = Some("init-stop");
            return false;
        }
        let timer_now = timer::OFFSETS.map(mmio_read);
        state.init_closure_latched = u64::from(timer_now[6] & 1);
        let isr_now = isr::OFFSETS.map(mmio_read);
        if isr::InService::decode(&isr_now) != isr::InService::Idle {
            state.failure = Some("init-isr-evidence");
            return false;
        }
        state.init_gate_snapshot = init_gates::snapshot();
        if !init_gates::close() {
            state.failure = Some("init-state");
            return false;
        }
        true
    };

    let init = super::user_process::execute_production_init(
        init_physical,
        hhdm_offset,
        root,
        &mut arm_init,
        &mut close_init,
    );

    let mut state = state.borrow_mut();
    if let Some(class) = state.failure {
        fail(class, 0);
    }
    let (init_ticks, init_eois, init_spurious, init_isr, init_need_resched) =
        state.init_gate_snapshot;
    if activation::interrupts_enabled() {
        fail("audit", 6);
    }
    let init_classified =
        init.quantum_ticks + init.preempt_ticks + init.solo_ticks + init.idle_ticks;
    if init.terminal == 0 {
        // Clean terminal: full count-based identity audit.
        if init_spurious != 0
            || u64::from(init_ticks) >= crate::runtime::INIT_TICK_CAP
            || init_eois != init_ticks
            || init_isr != init_ticks
            || init_need_resched != 0
            || init_classified != u64::from(init_ticks)
            || init.kernel_ticks != 0
            || init.preempt_ticks != init.preemptions
            || init.preemptions < crate::runtime::INIT_MIN_PREEMPTIONS
        {
            fail("init-accounting", init_classified);
        }
    }
    for _ in 0..init_classified {
        if state.model.tick(TickClass::UserQuantum).is_err() {
            fail("init-tick-cap", u64::from(init_ticks));
        }
    }

    let after = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 5),
    };
    let buddy_delta = buddy_free_before - after.free_frames();
    if buddy_delta != crate::runtime::BUDDY_DELTA_FRAMES
        || after.allocated_frames() - buddy_alloc_before != buddy_delta
    {
        fail("accounting", buddy_delta);
    }

    let evidence = RuntimeEvidence {
        ticks: u64::from(ticks),
        eois: u64::from(eois),
        isr_evidence: u64::from(isr_evidence),
        spurious: u64::from(spurious),
        quantum_ticks: snapshot.quantum_ticks,
        solo_ticks: snapshot.solo_ticks,
        idle_ticks: snapshot.idle_ticks,
        preemptions: snapshot.preemptions,
        deferred_preemptions: snapshot.deferred_preemptions,
        kernel_ticks: 0,
        preempt_min: snapshot.preempt_min,
        yields: snapshot.yields,
        sleeps: snapshot.sleep_switches,
        wakes: snapshot.wake_sum,
        exits: snapshot.exits,
        buddy_delta_frames: buddy_delta,
        init_ticks: u64::from(init_ticks),
        init_eois: u64::from(init_eois),
        init_isr_evidence: u64::from(init_isr),
        init_spurious: u64::from(init_spurious),
        init_kernel_ticks: init.kernel_ticks,
        init_quantum_ticks: init.quantum_ticks,
        init_preempt_ticks: init.preempt_ticks,
        init_solo_ticks: init.solo_ticks,
        init_idle_ticks: init.idle_ticks,
        init_preemptions: init.preemptions,
        init_dispatches: init.dispatches,
        init_yields: init.yields,
        init_sleeps: init.sleeps,
        init_wakes: init.wakes,
        init_sleep_observed: init.sleep_observed,
        init_write_ok: init.write_ok,
        init_write_efault: init.write_efault,
        init_enosys: init.enosys,
        init_getpid: init.getpid_count,
        init_exit_code: init.exit_code,
        init_faults: init.faults,
    };
    if init.terminal == 0 {
        if state.model.stop().is_err() {
            fail("double-stop", 0);
        }
        if state.model.finish(evidence).is_err() {
            fail("accounting", evidence.init_ticks);
        }
    }
    // terminal=kill/fail: kernel stays alive, tick stopped,
    // everything retained; RESULT records it and the checker
    // rejects it (init must exit clean in the v0 script).

    serial::write_str("[RT-RESULT] terminal=");
    serial::write_str(match init.terminal {
        0 => "clean",
        1 => "kill",
        _ => "fail",
    });
    serial::write_str(" ticks=");
    serial::write_dec_u64(u64::from(ticks));
    for (key, value) in [
        (" eois=", u64::from(eois)),
        (" isr_evidence=", u64::from(isr_evidence)),
        (" spurious=", u64::from(spurious)),
        (" kernel_ticks=", 0),
        (" quantum_ticks=", snapshot.quantum_ticks),
        (" solo_ticks=", snapshot.solo_ticks),
        (" idle_ticks=", snapshot.idle_ticks),
        (" stop_ticks=", snapshot.stop_ticks),
        (" preemptions=", snapshot.preemptions),
        (" deferred_preemptions=", snapshot.deferred_preemptions),
        (" preempt_min=", snapshot.preempt_min),
        (" preempt_max=", snapshot.preempt_max),
        (" switches=", snapshot.switches),
        (" yields=", snapshot.yields),
        (" sleeps=", snapshot.sleep_switches),
        (" wakes=", snapshot.wake_sum),
        (" wake_sequence=", snapshot.wake_sequence),
        (" sleep_min_slack=", snapshot.sleep_min_slack),
        (" sleep_max_slack=", snapshot.sleep_max_slack),
        (" idle_entries=", snapshot.idle_entries),
        (" exits=", snapshot.exits),
        (" work_total=", snapshot.work_total),
        (" lock_acquisitions=", snapshot.lock_acquisitions),
        (" lock_releases=", snapshot.lock_releases),
        (" lock_max_depth=", snapshot.lock_max_depth),
        (" heap_allocs=", snapshot.heap_allocs),
        (" heap_frees=", snapshot.heap_frees),
        (" heap_live=", snapshot.heap_live_blocks),
        (" worker_heap_allocs=", snapshot.worker_heap_allocs),
        (" worker_heap_frees=", snapshot.worker_heap_frees),
        (" buddy_free_before=", buddy_free_before),
        (" buddy_free_after=", after.free_frames()),
        (" buddy_delta=", buddy_delta),
        (" arena_frames=", ARENA_FRAMES),
        (" stack_frames=", 16),
        (" table_frames=", 5),
        (" init_frames=", crate::runtime::INIT_FRAMES),
        (" guard_pages=", crate::runtime::GUARD_PAGES),
        (" max_watermark=", snapshot.max_watermark),
        (" min_headroom=", snapshot.min_headroom),
        (" closure_latched=", state.closure_latched),
        (" masked_lvt=", state.masked_lvt),
        (" svr_writes=", state.svr_writes),
        (" init_pid=", 1),
        (" init_exit_code=", init.exit_code),
        (" init_faults=", init.faults),
        (" init_ticks=", u64::from(init_ticks)),
        (" init_eois=", u64::from(init_eois)),
        (" init_isr_evidence=", u64::from(init_isr)),
        (" init_spurious=", u64::from(init_spurious)),
        (" init_kernel_ticks=", init.kernel_ticks),
        (" init_quantum_ticks=", init.quantum_ticks),
        (" init_preempt_ticks=", init.preempt_ticks),
        (" init_solo_ticks=", init.solo_ticks),
        (" init_idle_ticks=", init.idle_ticks),
        (" init_preemptions=", init.preemptions),
        (" init_dispatches=", init.dispatches),
        (" init_syscalls=", init.syscalls),
        (" init_yields=", init.yields),
        (" init_sleeps=", init.sleeps),
        (" init_wakes=", init.wakes),
        (" init_sleep_observed=", init.sleep_observed),
        (" init_sleep_slack_max=", init.sleep_slack_max),
        (" init_write_ok=", init.write_ok),
        (" init_write_efault=", init.write_efault),
        (" init_enosys=", init.enosys),
        (" init_getpid=", init.getpid_count),
        (" init_spin=", init.spin),
        (" init_error_mask=", init.error_mask),
        (" init_closure_latched=", state.init_closure_latched),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" init_root=");
    serial::write_hex_u64(init.root);
    serial::write_str(" retained=1 if=0\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_DONE\r\n");

    // Retained permanently: arena, table-frame and init-frame
    // tokens are forgotten, never returned to Buddy.
    core::mem::forget(arena_allocation);
    for allocation in table_allocations {
        if let Some(allocation) = allocation {
            core::mem::forget(allocation);
        }
    }
    for allocation in init_allocations {
        if let Some(allocation) = allocation {
            core::mem::forget(allocation);
        }
    }
}
