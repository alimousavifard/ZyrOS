// SPDX-License-Identifier: MIT OR Apache-2.0
//! Live normal-boot runtime (ADR-086, AD-05/06 ADR-098).
//!
//! Normal boot only (cfg-gated by the orchestrator; every
//! isolated QEMU test feature implies one of the excluded
//! features). Runs after the final Buddy commit on the
//! GATE-01 production root: claim and retain the KH-01 heap
//! arena, publish the APIC MMIO window permanently into the
//! active root (atomic PTE CAS, exact-UC PAT alias audit, no
//! unmap, no baseline restore), calibrate and audit the
//! LAPIC with IF clear, then run the unified dispatcher in
//! one FIFO queue (Q=4), one permanent gate set, one arming,
//! boot as `sti; hlt` idle. Scenario classes (ADR-098):
//! validation (`demo`) runs the four schedpol kernel test
//! workers plus embedded init (entity 5) under the bounded
//! 1024-tick watchdog with exact counters; operational
//! (`serial` production, `shutdown`/`reboot` diagnostic)
//! runs no test workers (init is entity 1, no worker stacks
//! claimed, retained stack window carries only its guard),
//! no tick/dispatch cap, indefinite idle for a late operator
//! command, and a progress-based watchdog. Controlled stop:
//! initial count 0, LVTT masked, IF clear, final audit, and
//! return to `terminal_checks::finalize_bootstrap` (one
//! terminal path). Window, gates, arena and table frames
//! stay retained (`retained=1`); only the tick stops. Every
//! failure is classed `[RT-FAIL]`, retained, and halts in
//! place: post-commit there is no rollback. Init fault
//! records `terminal=kill` (no restart), non-zero exit
//! `terminal=fail`, watchdog expiry `terminal=watchdog`; the
//! checker rejects all three. The recorded power request is
//! handed to `terminal_checks` for the finalize mechanism.
//!
//! Timing evidence is count-based only: tick/EOI/ISR
//! identities, classification sum, preemption floors and
//! sleep lower bounds. No elapsed-time bound is asserted.

mod firmware_timer;

use core::cell::RefCell;
use core::sync::atomic::{AtomicU64, Ordering};

use super::apic_resources::CandidateResources;
use crate::arch;
use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::arch::x86_64::direct_map::DirectMapView;
use crate::arch::x86_64::exceptions::userpreempt as gates;
use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
use crate::arch::x86_64::interrupts::active_apic_transaction::{
    calibration, delivery_prep, isr, timer,
};
use crate::arch::x86_64::paging_inspect::{PageTableInspector, PageTableLeafRecord};
use crate::arch::x86_64::pat::PatSnapshot;
use crate::arch::x86_64::{activation, serial};
use crate::memory::{self, VirtualAddress};
use crate::runtime::{RuntimeEvidence, RuntimeModel, TickClass};

const PAGE_BYTES: u64 = 4096;
const ARENA_ORDER: u8 = 6;
const ARENA_FRAMES: u64 = 1 << ARENA_ORDER;
const ARENA_BYTES: usize = (ARENA_FRAMES * PAGE_BYTES) as usize;
/// Guarded worker-stack window (CR3-02 window, now permanent in
/// the production root): guard page below each 16 KiB stack plus
/// one trailing guard, all non-present.
const STACK_WINDOW_BASE: u64 = 0xffff_fe02_0000_0000;
const STACK_SLOT_BYTES: u64 = 20 * 1024;
/// Scenario class resolved once in build.rs (ADR-098).
const VALIDATION: bool = cfg!(zyros_validation);
const WORKERS: u64 = crate::runtime::workers_for(VALIDATION);
/// Record mode name: production / diagnostic / validation.
const MODE: &str = if VALIDATION {
    "validation"
} else if cfg!(any(zyros_shutdown, zyros_reboot)) {
    "diagnostic"
} else {
    "production"
};
const WATCHDOG: &str = if VALIDATION { "bounded" } else { "progress" };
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
    // STB-02 (ADR-109): domain= names the owning error
    // domain (prefix classification, default
    // kernel-invariant); the halt itself is unchanged.
    serial::write_str(" domain=");
    serial::write_str(crate::unified::classify_fail_class(class).as_str());
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    // Keep the failure class visible without a working COM1. The caller
    // supplies a kernel label, never a guest buffer or a physical address.
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_FAILURE_CLASS ");
    debugcon_write_str(class);
    debugcon_write_str("\r\n");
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
    if !(slot as usize).is_multiple_of(core::mem::align_of::<AtomicU64>()) {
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

/// Run the NV-01b unified runtime. Returns only on the clean terminal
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
    let mut model = RuntimeModel::for_scenario(VALIDATION);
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
        (" workers=", WORKERS),
        (" users=", crate::runtime::USERS),
        (" entities=", WORKERS + crate::runtime::USERS),
        (" quantum=", crate::runtime::QUANTUM_TICKS),
        (" tick_cap=", crate::runtime::tick_cap_for(VALIDATION)),
        (" init_pid=", crate::runtime::INIT_PID),
        (" init_frames=", crate::runtime::INIT_FRAMES),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" apic_window=");
    serial::write_hex_u64(APIC_MMIO_WINDOW_BASE);
    serial::write_str(" stack_window=");
    serial::write_hex_u64(STACK_WINDOW_BASE);
    serial::write_str(" mode=");
    serial::write_str(MODE);
    serial::write_str(" watchdog=");
    serial::write_str(WATCHDOG);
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
        STACK_WINDOW_BASE + WORKERS * STACK_SLOT_BYTES,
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
    let mut initial_timer = timer::OFFSETS.map(mmio_read);
    let mut initial_isr = isr::OFFSETS.map(mmio_read);
    if !matches!(timer::decode(&initial_timer), timer::State::Idle(_)) {
        let delivery = delivery_prep::OFFSETS.map(mmio_read);
        if activation::interrupts_enabled()
            || !firmware_timer::stop_masked_periodic(
                &initial_timer,
                &initial_isr,
                &delivery,
                mmio_read,
                mmio_write,
            )
        {
            fail("apic-firmware-timer", u64::from(initial_timer[0]));
        }
        initial_timer = timer::OFFSETS.map(mmio_read);
        initial_isr = isr::OFFSETS.map(mmio_read);
        if delivery_prep::OFFSETS.map(mmio_read) != delivery {
            fail("apic-firmware-timer", 1);
        }
        serial::write_str("[RT-FIRMWARE-TIMER] masked=1 stopped=1\r\n");
    }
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

    // Shared arm/close state behind RefCell for the engine
    // callbacks; IF is clear whenever a callback runs. One
    // arming, one gate set, one controlled stop (NV-01b: no
    // phase swap).
    struct ArmState {
        model: RuntimeModel,
        failure: Option<&'static str>,
        masked_lvt: u64,
        svr_writes: u64,
        closure_latched: u64,
        gate_snapshot: (u64, u64, u64, u64, u32),
        load_before: u32,
        load_after: u32,
    }
    let state = RefCell::new(ArmState {
        model,
        failure: None,
        masked_lvt: 0,
        svr_writes: 0,
        closure_latched: 0,
        gate_snapshot: (0, 0, 0, 0, 0),
        load_before: 0,
        load_after: 0,
    });

    let mut publish_stacks = |stack_physical: &[u64; 4]| -> bool {
        // Offline guarded-stack subtree, then one atomic PDPT
        // CAS. Operationally WORKERS is 0: the subtree is
        // published with no stack leaves, guard only.
        write_entry(hhdm_offset, pd_stack, 0, pt_stack | TABLE_ENTRY_FLAGS);
        for (slot, &physical) in stack_physical.iter().enumerate().take(WORKERS as usize) {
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
        let window_pages = WORKERS * 5 + 1;
        for page in 0..window_pages {
            invlpg(STACK_WINDOW_BASE + page * PAGE_BYTES);
        }
        // Audit: guard leaves absent, stack leaves exact.
        // WORKERS is 0 operationally; iterate the bounded
        // stack table so the audit range is never a
        // compile-time empty range (QUAL-01).
        for (slot, _) in stack_physical.iter().enumerate().take(WORKERS as usize) {
            let slot = slot as u64;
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
        matches!(
            inspector.translate(VirtualAddress::new(
                STACK_WINDOW_BASE + WORKERS * STACK_SLOT_BYTES,
            )),
            Ok(None)
        )
    };

    // Claim retained init frames before construction (the
    // engine builds the cloned root from them; USR-01:
    // 27 frames for the Rust init ELF, INIT_FRAMES).
    let mut init_physical = [0u64; crate::runtime::INIT_FRAMES as usize];
    let mut init_allocations: [Option<_>; crate::runtime::INIT_FRAMES as usize] =
        [const { None }; crate::runtime::INIT_FRAMES as usize];
    for slot in 0..crate::runtime::INIT_FRAMES as usize {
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

    // The single arming: permanent userpreempt gates (the
    // unified tick handler classifies worker/user/idle ticks;
    // descriptors/syscall gate were installed by the engine
    // before this callback), mask non-timer LVTs, SVR enable,
    // stage masked periodic, load inside a PM bracket with
    // exact readback, then unmask. IF still clear in boot; the
    // first expiry can only latch IRR until the first worker
    // trampoline or init entry sti.
    let mut arm_timer = || -> bool {
        let mut state = state.borrow_mut();
        if !gates::install(APIC_MMIO_WINDOW_BASE) || !gates::arm() {
            state.failure = Some("gates");
            return false;
        }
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
        serial::write_str(" vector=64 spurious_vector=255 syscall_vector=128 quantum=4 workers=");
        serial::write_dec_u64(WORKERS);
        serial::write_str(" users=1 entities=");
        serial::write_dec_u64(WORKERS + 1);
        serial::write_str(" tick_cap=");
        serial::write_dec_u64(crate::runtime::tick_cap_for(VALIDATION));
        serial::write_str(" mode=");
        serial::write_str(MODE);
        serial::write_str(" watchdog=");
        serial::write_str(WATCHDOG);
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
        // counted; tick/EOI/ISR identities below are the
        // duplicate-delivery proof.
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
        state.gate_snapshot = gates::snapshot();
        if !gates::close() {
            state.failure = Some("state");
            return false;
        }
        true
    };

    let snapshot = super::user_process::execute_production_unified(
        manager,
        hhdm_offset,
        arena_virtual,
        ARENA_BYTES,
        STACK_WINDOW_BASE,
        &mut publish_stacks,
        init_physical,
        root,
        &mut arm_timer,
        &mut close_timer,
    );

    // --- Unified outcome audit -----------------------------------
    let mut state = state.borrow_mut();
    if let Some(class) = state.failure {
        fail(class, 0);
    }
    let (ticks, eois, spurious, isr_evidence, need_resched) = state.gate_snapshot;
    if activation::interrupts_enabled() {
        fail("audit", 4);
    }
    let classified = snapshot.kernel_worker_ticks
        + snapshot.user_quantum_ticks
        + snapshot.user_preempt_ticks
        + snapshot.idle_ticks;
    if snapshot.workers != WORKERS || snapshot.validation != VALIDATION {
        fail("accounting", snapshot.workers);
    }
    if snapshot.terminal == 0
        && (spurious != 0
            || (VALIDATION && ticks >= crate::runtime::TICK_CAP)
            || eois != ticks
            || isr_evidence != ticks
            || need_resched != 0
            || classified != ticks
            || snapshot.dispatcher_ticks != 0
            || snapshot.irq_ticks != 0)
    {
        // Classed detail: classified ticks plus
        // 10000 per failed sub-identity bit.
        let mut mask = 0u64;
        if spurious != 0 {
            mask |= 1;
        }
        if VALIDATION && ticks >= crate::runtime::TICK_CAP {
            mask |= 2;
        }
        if eois != ticks {
            mask |= 4;
        }
        if isr_evidence != ticks {
            mask |= 8;
        }
        if need_resched != 0 {
            mask |= 16;
        }
        if classified != ticks {
            mask |= 32;
        }
        if snapshot.dispatcher_ticks != 0 {
            mask |= 64;
        }
        if snapshot.irq_ticks != 0 {
            mask |= 128;
        }
        fail("accounting", classified + 10000 * mask);
    }
    for (class, count) in [
        (TickClass::KernelWorker, snapshot.kernel_worker_ticks),
        (TickClass::UserQuantum, snapshot.user_quantum_ticks),
        (TickClass::UserPreempt, snapshot.user_preempt_ticks),
        (TickClass::Idle, snapshot.idle_ticks),
    ] {
        if state.model.tick_batch(class, count).is_err() {
            fail("tick-cap", ticks);
        }
    }
    // Worker wake evidence replayed from the engine wake
    // sequence (tick handler never logs). Validation only:
    // operationally there are no workers and the sequence
    // must be exactly zero, with no [RT-WAKE] records.
    let wake_count = (WORKERS * 2) as usize;
    let mut sequence = snapshot.wake_sequence;
    let mut wake_ids = [0u64; 8];
    for index in (0..wake_count).rev() {
        wake_ids[index] = sequence % 10;
        sequence /= 10;
    }
    if sequence != 0
        || wake_ids[..wake_count]
            .iter()
            .any(|&id| id == 0 || id > WORKERS)
    {
        fail("accounting", snapshot.wake_sequence);
    }
    for (index, id) in wake_ids[..wake_count].iter().enumerate() {
        serial::write_str("[RT-WAKE] seq=");
        serial::write_dec_u64(index as u64 + 1);
        serial::write_str(" id=");
        serial::write_dec_u64(*id);
        serial::write_str(" source=wake-sequence\r\n");
    }

    let after = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 5),
    };
    let buddy_delta = buddy_free_before - after.free_frames();
    let expected_delta = crate::runtime::expected_buddy_delta(
        WORKERS,
        snapshot.store_dma_frames,
        snapshot.net_present,
        snapshot.net_dma_frames,
    );
    if expected_delta != Some(buddy_delta)
        || after.allocated_frames() - buddy_alloc_before != buddy_delta
    {
        fail("accounting", buddy_delta);
    }

    let evidence = RuntimeEvidence {
        workers: WORKERS,
        validation: VALIDATION,
        ticks,
        eois,
        isr_evidence,
        spurious,
        kernel_worker_ticks: snapshot.kernel_worker_ticks,
        user_quantum_ticks: snapshot.user_quantum_ticks,
        user_preempt_ticks: snapshot.user_preempt_ticks,
        idle_ticks: snapshot.idle_ticks,
        dispatcher_ticks: snapshot.dispatcher_ticks,
        irq_ticks: snapshot.irq_ticks,
        preemptions: snapshot.preemptions,
        deferred_preemptions: snapshot.deferred_preemptions,
        preempt_min: snapshot.preempt_min,
        dispatches: snapshot.dispatches,
        yields: snapshot.yields,
        sleeps: snapshot.sleeps,
        wakes: snapshot.wakes,
        sleep_switches: snapshot.sleep_switches,
        sleep_requested: snapshot.sleep_requested,
        sleep_observed: snapshot.sleep_observed,
        exits: snapshot.exits,
        resumes: snapshot.resumes,
        wait_blocks: snapshot.wait_blocks,
        spawn_ok: snapshot.spawn_ok,
        spawn_enoent: snapshot.spawn_enoent,
        spawn_eagain: snapshot.spawn_eagain,
        wait_ok: snapshot.wait_ok,
        wait_echild: snapshot.wait_echild,
        reaps: snapshot.reaps,
        child_exits: snapshot.child_exits,
        child_kills: snapshot.child_kills,
        child_preemptions: snapshot.child_preemptions,
        ipc_blocks: snapshot.ipc_blocks,
        net_blocks: snapshot.net_blocks,
        ipc_send_ok: snapshot.ipc_send_ok,
        ipc_recv_ok: snapshot.ipc_recv_ok,
        ipc_kernel_sends: snapshot.ipc_kernel_sends,
        ipc_send_eagain: snapshot.ipc_send_eagain,
        ipc_send_epipe: snapshot.ipc_send_epipe,
        console_out_msgs: snapshot.console_out_msgs,
        console_out_bytes: snapshot.console_out_bytes,
        console_line_len: snapshot.console_line_len,
        console_lines: snapshot.console_lines,
        console_injected_bytes: snapshot.console_injected_bytes,
        console_serial_bytes: snapshot.console_serial_bytes,
        op_cmds: snapshot.op_cmds,
        op_unknown: snapshot.op_unknown,
        op_kills: snapshot.op_kills,
        kill_esrch: snapshot.kill_esrch,
        kill_eperm: snapshot.kill_eperm,
        power_shutdown: snapshot.power_shutdown,
        power_reboot: snapshot.power_reboot,
        init_write_epipe: snapshot.init_write_epipe,
        elf_loads: snapshot.elf_loads,
        elf_rejects: snapshot.elf_rejects,
        svc_starts: snapshot.svc_starts,
        svc_restarts: snapshot.svc_restarts,
        svc_failed: snapshot.svc_failed,
        svc_stopped: snapshot.svc_stopped,
        svc_heartbeats: snapshot.svc_heartbeats,
        svc_rejects: snapshot.svc_rejects,
        svc_status_queries: snapshot.svc_status_queries,
        store_boot_count: snapshot.store_boot_count,
        store_seq: snapshot.store_seq,
        store_note_len: snapshot.store_note_len,
        store_note_at_boot: snapshot.store_note_at_boot,
        store_reads: snapshot.store_reads,
        store_writes: snapshot.store_writes,
        store_flushes: snapshot.store_flushes,
        store_corrupt_slots: snapshot.store_corrupt_slots,
        store_dma_frames: snapshot.store_dma_frames,
        store_requests: snapshot.store_requests,
        store_io_failures: snapshot.store_io_failures,
        store_formats: snapshot.store_formats,
        node_id_present: u64::from(snapshot.node_id != 0),
        node_health_queries: snapshot.node_health_queries,
        net_present: snapshot.net_present,
        net_tx_frames: snapshot.net_tx_frames,
        net_rx_frames: snapshot.net_rx_frames,
        net_drops: snapshot.net_drops,
        net_eperm: snapshot.net_eperm,
        net_status_queries: snapshot.net_status_queries,
        net_mac_queries: snapshot.net_mac_queries,
        net_dma_frames: snapshot.net_dma_frames,
        buddy_delta_frames: buddy_delta,
        init_preemptions: snapshot.preempts[WORKERS as usize],
        init_dispatches: snapshot.init_dispatches,
        init_syscalls: snapshot.init_syscalls,
        init_yields: snapshot.init_yields,
        init_sleeps: snapshot.init_sleeps,
        init_wakes: snapshot.init_wakes,
        init_sleep_observed: snapshot.init_sleep_observed,
        init_write_ok: snapshot.init_write_ok,
        init_write_efault: snapshot.init_write_efault,
        init_enosys: snapshot.init_enosys,
        init_getpid: snapshot.init_getpid,
        init_exit_code: snapshot.init_exit_code,
        init_faults: snapshot.init_faults,
    };
    if state.model.stop().is_err() {
        fail("double-stop", 0);
    }
    if snapshot.terminal == 0 {
        if state.model.finish(evidence).is_err() {
            fail("accounting", evidence.consistent_fail_mask());
        }
    } else if state.model.finish_terminal(snapshot.terminal == 1).is_err() {
        fail("state", snapshot.terminal);
    }
    // terminal=kill/fail: kernel stays alive, tick stopped,
    // everything retained; RESULT records it and the checker
    // rejects it (init must exit clean in the v0 script).

    // PERF-05 phase record (ADR-102), every production
    // scenario, before [RT-PERF]/[RT-RESULT]: milestone
    // ticks (0 = never reached: no NIC / no note),
    // segment durations and over-budget flags (recorded,
    // never a failure), exact net-wait ticks and kernel
    // ticks separated from network wait.
    serial::write_str("[RT-PHASE] mode=");
    serial::write_str(MODE);
    for (key, value) in [
        (" console_tick=", snapshot.phase_tick[0]),
        (" net_first_rx_tick=", snapshot.phase_tick[1]),
        (" store_write_tick=", snapshot.phase_tick[2]),
        (" shutdown_tick=", snapshot.phase_tick[3]),
        (" console_ticks=", snapshot.phase_duration[0]),
        (" net_ticks=", snapshot.phase_duration[1]),
        (" store_ticks=", snapshot.phase_duration[2]),
        (" shutdown_ticks=", snapshot.phase_duration[3]),
        (" console_over_budget=", snapshot.phase_over_budget[0]),
        (" net_over_budget=", snapshot.phase_over_budget[1]),
        (" store_over_budget=", snapshot.phase_over_budget[2]),
        (" shutdown_over_budget=", snapshot.phase_over_budget[3]),
        (" net_present=", snapshot.net_present),
        (" net_wait_ticks=", snapshot.net_wait_ticks),
        (" ticks=", ticks),
        (
            " kernel_ticks=",
            ticks.saturating_sub(snapshot.net_wait_ticks),
        ),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str("\r\n");

    // PERF-01 baseline record (ADR-100): count-based
    // time-to-console (first operator prompt) and serial
    // trace volume. trace_bytes counts every COM1 byte
    // before this record; no wall-clock claim.
    serial::write_str("[RT-PERF] mode=");
    serial::write_str(MODE);
    for (key, value) in [
        (" console_tick=", snapshot.perf_console_tick),
        (" console_dispatches=", snapshot.perf_console_dispatches),
        (" console_trace_bytes=", snapshot.perf_console_trace_bytes),
        (" trace_bytes=", serial::bytes_written()),
        (" dispatches=", snapshot.dispatches),
        (" ticks=", ticks),
        // PERF-03 (ADR-101): suppressed Debug/Trace
        // accounting; zero in validation, positive
        // operationally. Counters stay in Production.
        (" log_suppressed_records=", serial::suppressed_records()),
        (" log_suppressed_bytes=", serial::suppressed_bytes()),
        (" log_ring_drains=", serial::ring_drains()),
        // PERF-04 (ADR-102): storage I/O deadline
        // accounting; timeouts must be zero in a clean
        // boot (a timeout fails classed before here).
        (" io_timeouts=", snapshot.io_timeouts),
        (" io_last_success_tick=", snapshot.io_last_success_tick),
        // PERF-06/07 (ADR-103): echo batches/bytes,
        // coalesced IPC wakes, skipped sleeper scans.
        (" console_echo_batches=", snapshot.perf_echo_batches),
        (" console_echo_bytes=", snapshot.perf_echo_bytes),
        (" ipc_wake_coalesced=", snapshot.perf_ipc_coalesced),
        (" sched_wake_scan_skips=", snapshot.perf_wake_scan_skips),
        // PERF-08/09 (ADR-104): frame reuse, spawn
        // zeroing written vs skipped, batch RX harvest.
        (" spawn_frames=", snapshot.perf_spawn_frames),
        (" spawn_zero_bytes=", snapshot.perf_spawn_zero_bytes),
        (
            " spawn_zero_skipped_bytes=",
            snapshot.perf_spawn_zero_skipped_bytes,
        ),
        (" frames_freed=", snapshot.perf_frames_freed),
        (" child_frames_max=", snapshot.perf_child_frames_max),
        (" net_rx_polls=", snapshot.perf_net_rx_polls),
        (" net_rx_harvested=", snapshot.perf_net_rx_harvested),
        (" net_rx_batches=", snapshot.perf_net_rx_batches),
        (" net_rx_held_max=", snapshot.perf_net_rx_held_max),
        (" net_rx_isr_reads=", snapshot.perf_net_rx_isr_reads),
        (" net_rx_notifies=", snapshot.perf_net_rx_notifies),
        (" tx_reap_skips=", snapshot.perf_tx_reap_skips),
        // RES-01 (ADR-110): resource-quota accounting,
        // append-only. Reject/drop counters are zero in
        // a clean boot; enforcement is proven by host
        // tests at the bound.
        (" quota_cpu_ticks=", snapshot.quota_cpu_ticks),
        (
            " quota_cpu_throttled_skips=",
            snapshot.quota_cpu_throttled_skips,
        ),
        (
            " quota_cpu_throttle_idles=",
            snapshot.quota_cpu_throttle_idles,
        ),
        (" quota_ipc_rejects=", snapshot.quota_ipc_rejects),
        (" quota_storage_rejects=", snapshot.quota_storage_rejects),
        (" quota_net_tx_rejects=", snapshot.quota_net_tx_rejects),
        (" quota_net_rx_drops=", snapshot.quota_net_rx_drops),
        (" quota_child_rejects=", snapshot.quota_child_rejects),
        (" quota_log_drops=", snapshot.quota_log_drops),
        // NET-01 (ADR-112): independent-RX ring and
        // link/backpressure accounting, append-only.
        (" net_rx_ring_drops=", snapshot.net_rx_ring_drops),
        (" net_rx_queued=", snapshot.net_rx_queued),
        (" net_tx_full_drops=", snapshot.net_tx_full_drops),
        (" net_tx_link_drops=", snapshot.net_tx_link_drops),
        (" net_link_up=", snapshot.net_link_up),
        (" net_link_transitions=", snapshot.net_link_transitions),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str("\r\n");

    serial::write_str("[RT-RESULT] terminal=");
    serial::write_str(match snapshot.terminal {
        0 => "clean",
        1 => "kill",
        _ => "fail",
    });
    serial::write_str(" ticks=");
    serial::write_dec_u64(ticks);
    for (key, value) in [
        (" eois=", eois),
        (" isr_evidence=", isr_evidence),
        (" spurious=", spurious),
        (" kernel_worker_ticks=", snapshot.kernel_worker_ticks),
        (" user_quantum_ticks=", snapshot.user_quantum_ticks),
        (" user_preempt_ticks=", snapshot.user_preempt_ticks),
        (" idle_ticks=", snapshot.idle_ticks),
        (" dispatcher_ticks=", snapshot.dispatcher_ticks),
        (" irq_ticks=", snapshot.irq_ticks),
        (" preemptions=", snapshot.preemptions),
        (" deferred_preemptions=", snapshot.deferred_preemptions),
        (" preempt_min=", snapshot.preempt_min),
        (" preempt_max=", snapshot.preempt_max),
        (" worker_preempt_min=", snapshot.worker_preempt_min),
        (" dispatches=", snapshot.dispatches),
        (" switches=", snapshot.switches),
        (" yields=", snapshot.yields),
        (" sleeps=", snapshot.sleeps),
        (" wakes=", snapshot.wakes),
        (" wake_sequence=", snapshot.wake_sequence),
        (" sleep_requested=", snapshot.sleep_requested),
        (" sleep_observed=", snapshot.sleep_observed),
        (" sleep_min_slack=", snapshot.sleep_min_slack),
        (" sleep_max_slack=", snapshot.sleep_max_slack),
        (" idle_entries=", snapshot.idle_entries),
        (" idle_dispatches=", snapshot.idle_dispatches),
        (" exits=", snapshot.exits),
        (" resumes=", snapshot.resumes),
        (" first_runs=", snapshot.first_runs),
        (" queue_max_len=", snapshot.queue_max_len),
        (" trans_kk=", snapshot.transitions[0][0]),
        (" trans_ki=", snapshot.transitions[0][1]),
        (" trans_kc=", snapshot.transitions[0][2]),
        (" trans_ik=", snapshot.transitions[1][0]),
        (" trans_ii=", snapshot.transitions[1][1]),
        (" trans_ic=", snapshot.transitions[1][2]),
        (" trans_ck=", snapshot.transitions[2][0]),
        (" trans_ci=", snapshot.transitions[2][1]),
        (" trans_cc=", snapshot.transitions[2][2]),
        (" cr3_user_user_loads=", snapshot.cr3_user_user_loads),
        (" cr3_loads=", snapshot.cr3_loads),
        (" idle_cr3_loads=", snapshot.idle_cr3_loads),
        (" cr3_setup_loads=", snapshot.cr3_setup_loads),
        (" cr3_total_loads=", snapshot.cr3_total_loads),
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
        (" stack_frames=", WORKERS * 4),
        (" table_frames=", 5),
        (" init_frames=", crate::runtime::INIT_FRAMES),
        (" guard_pages=", crate::runtime::guard_pages_for(VALIDATION)),
        (" max_watermark=", snapshot.max_watermark),
        (" min_headroom=", snapshot.min_headroom),
        (" closure_latched=", state.closure_latched),
        (" masked_lvt=", state.masked_lvt),
        (" svr_writes=", state.svr_writes),
        (" init_pid=", 1),
        (" init_exit_code=", snapshot.init_exit_code),
        (" init_faults=", snapshot.init_faults),
        (" init_preemptions=", snapshot.preempts[WORKERS as usize]),
        (" init_dispatches=", snapshot.init_dispatches),
        (" init_syscalls=", snapshot.init_syscalls),
        (" init_yields=", snapshot.init_yields),
        (" init_sleeps=", snapshot.init_sleeps),
        (" init_wakes=", snapshot.init_wakes),
        (" init_sleep_observed=", snapshot.init_sleep_observed),
        (" init_sleep_slack_max=", snapshot.init_sleep_slack_max),
        (" init_write_ok=", snapshot.init_write_ok),
        (" init_write_efault=", snapshot.init_write_efault),
        (" init_write_einval=", snapshot.init_write_einval),
        (" init_enosys=", snapshot.init_enosys),
        (" init_getpid=", snapshot.init_getpid),
        (" init_spin=", snapshot.init_spin),
        (" init_error_mask=", snapshot.init_error_mask),
        (" spawn_ok=", snapshot.spawn_ok),
        (" spawn_enoent=", snapshot.spawn_enoent),
        (" spawn_eagain=", snapshot.spawn_eagain),
        (" wait_ok=", snapshot.wait_ok),
        (" wait_echild=", snapshot.wait_echild),
        (" wait_blocks=", snapshot.wait_blocks),
        (" reaps=", snapshot.reaps),
        (" child_exits=", snapshot.child_exits),
        (" child_kills=", snapshot.child_kills),
        (" child_preemptions=", snapshot.child_preemptions),
        (" buddy_child_frames=", snapshot.buddy_child_frames),
        (" ipc_blocks=", snapshot.ipc_blocks),
        (" net_blocks=", snapshot.net_blocks),
        (" ipc_send_ok=", snapshot.ipc_send_ok),
        (" ipc_recv_ok=", snapshot.ipc_recv_ok),
        (" ipc_kernel_sends=", snapshot.ipc_kernel_sends),
        (" ipc_send_eagain=", snapshot.ipc_send_eagain),
        (" ipc_send_epipe=", snapshot.ipc_send_epipe),
        (" ipc_send_eperm=", snapshot.ipc_send_eperm),
        (" ipc_send_efault=", snapshot.ipc_send_efault),
        (" ipc_send_einval=", snapshot.ipc_send_einval),
        (" ipc_recv_efault=", snapshot.ipc_recv_efault),
        (" ipc_recv_einval=", snapshot.ipc_recv_einval),
        (" init_write_epipe=", snapshot.init_write_epipe),
        (" console_out_msgs=", snapshot.console_out_msgs),
        (" console_out_bytes=", snapshot.console_out_bytes),
        (" console_line_len=", snapshot.console_line_len),
        (" console_lines=", snapshot.console_lines),
        (" console_injected_bytes=", snapshot.console_injected_bytes),
        (" console_serial_bytes=", snapshot.console_serial_bytes),
        (" console_polls=", snapshot.console_polls),
        (" op_cmds=", snapshot.op_cmds),
        (" op_unknown=", snapshot.op_unknown),
        (" op_kills=", snapshot.op_kills),
        (" kill_esrch=", snapshot.kill_esrch),
        (" kill_eperm=", snapshot.kill_eperm),
        (" power_shutdown=", snapshot.power_shutdown),
        (" power_reboot=", snapshot.power_reboot),
        (" elf_loads=", snapshot.elf_loads),
        (" elf_rejects=", snapshot.elf_rejects),
        (" svc_starts=", snapshot.svc_starts),
        (" svc_restarts=", snapshot.svc_restarts),
        (" svc_failed=", snapshot.svc_failed),
        (" svc_stopped=", snapshot.svc_stopped),
        (" svc_heartbeats=", snapshot.svc_heartbeats),
        (" svc_rejects=", snapshot.svc_rejects),
        (" svc_status_queries=", snapshot.svc_status_queries),
        (" store_boot_count=", snapshot.store_boot_count),
        (" store_seq=", snapshot.store_seq),
        (" store_note_len=", snapshot.store_note_len),
        (" store_note_at_boot=", snapshot.store_note_at_boot),
        (" store_reads=", snapshot.store_reads),
        (" store_writes=", snapshot.store_writes),
        (" store_flushes=", snapshot.store_flushes),
        (" store_corrupt_slots=", snapshot.store_corrupt_slots),
        (" store_dma_frames=", snapshot.store_dma_frames),
        (" store_requests=", snapshot.store_requests),
        (" store_io_failures=", snapshot.store_io_failures),
        (" node_health=", snapshot.node_health_queries),
        (" net_present=", snapshot.net_present),
        (" net_tx=", snapshot.net_tx_frames),
        (" net_rx=", snapshot.net_rx_frames),
        (" net_drops=", snapshot.net_drops),
        (" net_eperm=", snapshot.net_eperm),
        (" net_status=", snapshot.net_status_queries),
        (" net_mac=", snapshot.net_mac_queries),
        (" net_dma_frames=", snapshot.net_dma_frames),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" mode=");
    serial::write_str(MODE);
    serial::write_str(" watchdog=");
    serial::write_str(WATCHDOG);
    serial::write_str(" node_id=");
    serial::write_hex_u64(snapshot.node_id);
    serial::write_str(" init_root=");
    serial::write_hex_u64(snapshot.init_root);
    serial::write_str(" retained=1 if=0\r\n");
    // PERF-03: terminal records must reach COM1 before
    // any power mechanism runs.
    serial::drain();
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_DONE\r\n");
    // NV-06: only a clean terminal executes the recorded
    // power mechanism, in finalize after the final marker.
    if snapshot.terminal == 0 {
        use crate::runtime::PowerAction;
        let action = match evidence.power_action() {
            Some(PowerAction::Shutdown) => 1,
            Some(PowerAction::Reboot) => 2,
            None => fail("invalid-power", 0),
        };
        super::terminal_checks::request_power_exit(action);
    }

    // Retained permanently: arena, table-frame and init-frame
    // tokens are forgotten, never returned to Buddy. Worker
    // stack tokens were forgotten inside the engine.
    // Intentional permanent retention of a
    // non-Drop ownership token (QUAL-01).
    #[allow(clippy::forget_non_drop)]
    core::mem::forget(arena_allocation);
    for allocation in table_allocations.into_iter().flatten() {
        // Intentional permanent retention of a
        // non-Drop ownership token (QUAL-01).
        #[allow(clippy::forget_non_drop)]
        core::mem::forget(allocation);
    }
    for allocation in init_allocations.into_iter().flatten() {
        // Intentional permanent retention of a
        // non-Drop ownership token (QUAL-01).
        #[allow(clippy::forget_non_drop)]
        core::mem::forget(allocation);
    }
}
