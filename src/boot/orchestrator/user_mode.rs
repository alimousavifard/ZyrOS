// SPDX-License-Identifier: MIT OR Apache-2.0
//! UM-01 ring-3 entry/exit proof (ADR-080).
//!
//! Isolated `user-mode` profile only. After the read-only 21-blocker
//! readiness audit (mask must be exactly the production NO-GO blocker),
//! the candidate root is extended with exactly six user leaves (blob
//! code RX, data RW/NX, 4-page stack RW/NX) plus one guard, user
//! descriptors and a DPL3 exit gate are installed, TSS rsp0 points at
//! a dedicated entry stack, and the kernel switches to the candidate
//! and enters the embedded CPL3 blob twice with IF=0 throughout:
//! phase A computes and exits cleanly via `int 0x80`; phase B reads a
//! kernel page and is killed by the authorized `#PF` (isolation
//! proof), never resumed. Teardown restores gate, descriptors, rsp0,
//! additions and frames exactly; the normal reclaim path then returns
//! the candidate frames. Production activation remains NO-GO; the
//! default boot is unchanged. This is a mechanism proof, not the
//! syscall ABI (UM-02).

#[cfg(any(
    feature = "qemu-cr3-rollback-test",
    feature = "qemu-kernel-heap-test",
    feature = "qemu-kernel-threads-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
))]
compile_error!("user-mode profile is isolated from rollback/heap/thread/sched/timer/cr3 profiles");

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::debugcon_write_str;
use crate::arch;
use crate::arch::x86_64::{
    activation::{self, PagingCpuState},
    descriptor_tables, exceptions,
    paging_build::DetachedPageTable,
    paging_inspect::PageTableInspector,
    serial,
};
use crate::boot::orchestrator::activation_readiness::ActivationReadinessPhaseEvidence;
use crate::memory::{
    MemoryRegionSource, PageMapping, PagePermissions, PageSize, PhysicalAddress, PhysicalFrame,
    PhysicalFrameAllocator, VirtualAddress,
};
use crate::usermode::{
    Expectations, FrameEvidence, UmodeModel, CODE_VA, DATA_MAGIC, DATA_VA, EXPECTED_SUM, GUARD_VA,
    STACK_BASE, STACK_BYTES, STACK_PATTERN, STACK_TOP, WINDOW_FRAMES,
};

const PAGE_BYTES: u64 = 4096;
const ENTRY_STACK_BYTES: usize = 16 * 1024;
const ENTRY_FILL: u8 = 0x5a;
const STACK_FILL: u8 = 0xa5;
const CANARY: u64 = 0x5a5a_a5a5_c3c3_3c3c;

#[repr(C, align(16))]
struct EntryStack([u8; ENTRY_STACK_BYTES]);

static mut ENTRY_STACK: EntryStack = EntryStack([0; ENTRY_STACK_BYTES]);

/// Boot-context save cell for the entry trampoline. Written by the
/// trampoline before `iretq`, consumed by the return path in the
/// authorized exit/kill handler. Single BSP, IF=0, one-shot phases.
#[no_mangle]
static mut ZYROS_UMODE_BOOT_RSP: u64 = 0;
#[no_mangle]
static mut ZYROS_UMODE_OUTCOME: u64 = 0;
#[no_mangle]
static mut ZYROS_UMODE_SAVED_SEGS: u64 = 0;
#[no_mangle]
static mut ZYROS_UMODE_SAVED_SS: u64 = 0;

struct HandlerContext {
    model: UmodeModel,
    expect: Expectations,
    entries: u64,
}

struct SyncCell(UnsafeCell<Option<HandlerContext>>);
// SAFETY: single BSP, IF=0 throughout the profile; the handler runs
// on the same CPU with interrupts clear and never re-enters.
unsafe impl Sync for SyncCell {}

static HANDLER: SyncCell = SyncCell(UnsafeCell::new(None));

fn handler() -> &'static mut HandlerContext {
    // SAFETY: see SyncCell; installed before the first entry and
    // removed after teardown, never aliased concurrently.
    unsafe {
        (*HANDLER.0.get())
            .as_mut()
            .expect("umode handler installed")
    }
}

fn fail(class: &str, detail: u64) -> ! {
    serial::write_str("[UMODE-FAIL] class=");
    serial::write_str(class);
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_USER_MODE_FAILED\r\n");
    arch::x86_64::halt_forever();
}

extern "C" {
    fn zyros_umode_blob_start();
    fn zyros_umode_blob_probe();
    fn zyros_umode_blob_exit();
    fn zyros_umode_blob_end();
    fn zyros_umode_enter(args: *const EnterArgs) -> u64;
    fn zyros_umode_return_to_boot() -> !;
}

#[repr(C)]
struct EnterArgs {
    data_va: u64,
    probe_va: u64,
    phase: u64,
    user_cs: u64,
    user_ss: u64,
    user_rsp: u64,
    user_rip: u64,
}

/// Exception-dispatcher entry for the exit gate and the probe fault.
/// On an exact authorization match this records evidence, switches
/// back to the boot context and never returns. On any mismatch it
/// returns and the dispatcher halts retained.
pub(crate) fn dispatch_user_event(frame: FrameEvidence) {
    // SAFETY: handler installed before entry; see SyncCell.
    let ctx = match unsafe { (*HANDLER.0.get()).as_mut() } {
        Some(ctx) => ctx,
        None => return,
    };
    if frame.vector == crate::usermode::EXIT_VECTOR {
        if ctx.model.authorize_exit(&frame, &ctx.expect).is_err() {
            return;
        }
        serial::write_str("[UMODE-EXIT] code=0 sum=");
        serial::write_dec_u64(frame.rdi);
        serial::write_str(" cs=");
        serial::write_hex_u64(frame.cs);
        serial::write_str(" ss=");
        serial::write_hex_u64(frame.ss);
        serial::write_str(" user_rsp=");
        serial::write_hex_u64(frame.user_rsp);
        serial::write_str(" entries=1 exits=1\r\n");
        // SAFETY: boot rsp saved by the trampoline for this phase.
        unsafe {
            ZYROS_UMODE_OUTCOME = 1;
            zyros_umode_return_to_boot();
        }
    } else if frame.vector == 14 {
        if ctx.model.authorize_kill(&frame, &ctx.expect).is_err() {
            return;
        }
        serial::write_str("[UMODE-KILL] vector=14 error=5 cr2=");
        serial::write_hex_u64(frame.cr2);
        serial::write_str(" rip=");
        serial::write_hex_u64(frame.rip);
        serial::write_str(" cs=");
        serial::write_hex_u64(frame.cs);
        serial::write_str(" entries=2 kills=1 resumed=0\r\n");
        // SAFETY: boot rsp saved by the trampoline for this phase;
        // the faulting user context is abandoned, never resumed.
        unsafe {
            ZYROS_UMODE_OUTCOME = 2;
            zyros_umode_return_to_boot();
        }
    }
}

pub(super) struct UserModeInputs<'ctx, 'active_view, 'candidate_view, 'slots, 'allocator, S>
where
    S: MemoryRegionSource + 'ctx,
    'active_view: 'ctx,
    'candidate_view: 'ctx,
    'slots: 'ctx,
    'allocator: 'ctx,
    'allocator: 'slots,
{
    pub(super) frame_allocator: &'ctx mut PhysicalFrameAllocator<'allocator, S>,
    pub(super) handoff_claim_words: &'ctx [AtomicUsize],
    pub(super) cpu_paging_state: PagingCpuState,
    pub(super) readiness: ActivationReadinessPhaseEvidence,
    pub(super) critical_page_table:
        &'ctx mut DetachedPageTable<'candidate_view, 'slots, 'allocator>,
    pub(super) page_table_inspector: &'ctx PageTableInspector<'active_view>,
    pub(super) hhdm_offset: u64,
}

fn hhdm_write_u64(hhdm_offset: u64, physical: u64, offset: u64, value: u64) {
    // SAFETY: frame is allocator-claimed and HHDM-reachable; the
    // kernel never dereferences the user window VA at CPL0.
    unsafe {
        core::ptr::write_volatile((hhdm_offset + physical + offset) as *mut u64, value);
    }
}

fn hhdm_read_u64(hhdm_offset: u64, physical: u64, offset: u64) -> u64 {
    // SAFETY: see hhdm_write_u64.
    unsafe { core::ptr::read_volatile((hhdm_offset + physical + offset) as *const u64) }
}

/// Run the ring-3 entry/exit proof. Returns only on success, with the
/// original root, descriptors, gate and accounting restored exactly.
#[inline(never)]
pub(super) fn run<S: MemoryRegionSource>(inputs: UserModeInputs<'_, '_, '_, '_, '_, S>) {
    let UserModeInputs {
        frame_allocator,
        handoff_claim_words,
        cpu_paging_state,
        readiness,
        critical_page_table,
        page_table_inspector: _,
        hhdm_offset,
    } = inputs;

    let mut model = UmodeModel::new();

    // --- Baseline audit (old root, IF=0) -------------------------------
    if activation::interrupts_enabled() {
        fail("audit", 0);
    }
    let mut blocker_mask: u32 = 0;
    for blocker in arch::x86_64::activation_readiness::ActivationBlocker::ALL {
        if readiness.report.has_blocker(blocker) {
            blocker_mask |= 1u32 << (blocker as u32);
        }
    }
    let user_leaves_before = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("audit", 1),
    };
    if model.audit(blocker_mask, user_leaves_before).is_err() || !readiness.expected_no_go() {
        fail("blocker-mask", blocker_mask as u64);
    }
    let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
    let candidate_cr3 = readiness.report.candidate_cr3_value();
    let candidate_root = critical_page_table.root_physical_address();
    let capacity = critical_page_table.table_frame_capacity() as u64;
    let used_before = critical_page_table.used_table_frames() as u64;
    let mappings_before = critical_page_table.mapping_count() as u64;
    let guards_before = critical_page_table.guard_count() as u64;
    if candidate_cr3 == 0
        || (candidate_cr3 & !0xfff) != candidate_root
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
        .any(|word| word.load(Ordering::Acquire) != 0)
    {
        fail("audit", 2);
    }
    if !descriptor_tables::active_contract_valid() || !exceptions::user_exit_gate_vacant() {
        fail("descriptor", 0);
    }
    // Window must be entirely unmapped in the candidate.
    for va in [CODE_VA, DATA_VA, STACK_BASE, STACK_TOP - PAGE_BYTES] {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(None) => {}
            _ => fail("window-mapped", va),
        }
    }
    let (smep_advertised, smap_advertised) = activation::smep_smap_advertised();

    serial::write_str("[UMODE-BASE] blocker_mask=");
    serial::write_dec_u64(blocker_mask as u64);
    serial::write_str(" blockers=21 candidate_capacity=");
    serial::write_dec_u64(capacity);
    serial::write_str(" candidate_used=");
    serial::write_dec_u64(used_before);
    serial::write_str(" mappings=");
    serial::write_dec_u64(mappings_before);
    serial::write_str(" guards=");
    serial::write_dec_u64(guards_before);
    serial::write_str(" user_leaves=0 pmm_allocated=");
    serial::write_dec_u64(pmm_baseline.allocated_frames());
    serial::write_str(" smep_advertised=");
    serial::write_dec_u64(smep_advertised as u64);
    serial::write_str(" smap_advertised=");
    serial::write_dec_u64(smap_advertised as u64);
    serial::write_str(" production_no_go=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_USER_MODE_BASE\r\n");

    // --- Claim and prepare the six window frames -----------------------
    let mut frames: [Option<PhysicalFrame<'_>>; 6] = [None, None, None, None, None, None];
    for slot in frames.iter_mut() {
        match frame_allocator.allocate_frame() {
            Ok(Some(frame)) => *slot = Some(frame),
            _ => fail("frame-claim", 0),
        }
    }
    let frame_phys = |index: usize| -> u64 {
        frames[index]
            .as_ref()
            .map(|frame| frame.start_address())
            .unwrap_or(0)
    };
    for index in 0..6 {
        let physical = frame_phys(index);
        if physical == 0 || physical % PAGE_BYTES != 0 {
            fail("frame-claim", index as u64);
        }
        // Zero via HHDM before the mapping is live.
        // SAFETY: claimed frame, HHDM-reachable, exclusively owned.
        unsafe {
            core::ptr::write_bytes((hhdm_offset + physical) as *mut u8, 0, PAGE_BYTES as usize);
        }
    }
    // Copy the blob into the code frame and byte-compare.
    let blob_start = zyros_umode_blob_start as *const () as u64;
    let blob_probe = zyros_umode_blob_probe as *const () as u64;
    let blob_exit = zyros_umode_blob_exit as *const () as u64;
    let blob_end = zyros_umode_blob_end as *const () as u64;
    if blob_end <= blob_start || blob_end - blob_start >= PAGE_BYTES {
        fail("blob", blob_end.wrapping_sub(blob_start));
    }
    let blob_len = (blob_end - blob_start) as usize;
    let code_physical = frame_phys(0);
    // SAFETY: blob is a kernel-text byte range; destination is the
    // claimed code frame via HHDM, never writable via its user VA.
    unsafe {
        core::ptr::copy_nonoverlapping(
            blob_start as *const u8,
            (hhdm_offset + code_physical) as *mut u8,
            blob_len,
        );
        for offset in 0..blob_len {
            let copied = core::ptr::read_volatile((hhdm_offset + code_physical) as *const u8);
            let _ = copied;
            let byte = *((hhdm_offset + code_physical) as *const u8).add(offset);
            if byte != *(blob_start as *const u8).add(offset) {
                fail("blob", offset as u64);
            }
        }
    }
    // `int` pushes the return RIP (the following `ud2`), so the
    // authorized frame RIP is the exit site plus the 2-byte `int`.
    let exit_rip = CODE_VA + (blob_exit - blob_start) + 2;
    let probe_rip = CODE_VA + (blob_probe - blob_start);
    // Data page: magic at 0; evidence slots zeroed above.
    let data_physical = frame_phys(1);
    hhdm_write_u64(hhdm_offset, data_physical, 0, DATA_MAGIC);
    // User stack: fill + bottom canary (KT-01 pattern).
    for page in 0..4u64 {
        let physical = frame_phys(2 + page as usize);
        // SAFETY: claimed stack frame via HHDM.
        unsafe {
            core::ptr::write_bytes(
                (hhdm_offset + physical) as *mut u8,
                STACK_FILL,
                PAGE_BYTES as usize,
            );
        }
    }
    hhdm_write_u64(hhdm_offset, frame_phys(2), 0, CANARY);

    // --- Extend the candidate -------------------------------------------
    let page_size = match PageSize::new(PAGE_BYTES) {
        Ok(size) => size,
        Err(_) => fail("extend", 0),
    };
    let code_perms = match PagePermissions::new(true, false, true) {
        Ok(perms) => perms,
        Err(_) => fail("extend", 1),
    };
    let data_perms = match PagePermissions::new(true, true, false) {
        Ok(perms) => perms,
        Err(_) => fail("extend", 2),
    };
    let window = [
        (CODE_VA, 0usize, code_perms),
        (DATA_VA, 1, data_perms),
        (STACK_BASE, 2, data_perms),
        (STACK_BASE + PAGE_BYTES, 3, data_perms),
        (STACK_BASE + 2 * PAGE_BYTES, 4, data_perms),
        (STACK_BASE + 3 * PAGE_BYTES, 5, data_perms),
    ];
    for (va, index, perms) in window {
        let mapping = match PageMapping::new(
            VirtualAddress::new(va),
            PhysicalAddress::new(frame_phys(index)),
            page_size,
            perms,
        ) {
            Ok(mapping) => mapping,
            Err(_) => fail("extend", va),
        };
        let frame = frames[index].as_ref().expect("claimed");
        if critical_page_table.map_user_4k(mapping, frame).is_err() {
            fail("extend", va);
        }
    }
    if critical_page_table
        .reserve_guard_4k(VirtualAddress::new(GUARD_VA))
        .is_err()
    {
        fail("extend", GUARD_VA);
    }
    let mappings_after = critical_page_table.mapping_count() as u64;
    let guards_after = critical_page_table.guard_count() as u64;
    let user_leaves_after = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("extend", 3),
    };
    if model
        .extend(
            mappings_after - mappings_before,
            guards_after - guards_before,
            user_leaves_after,
            WINDOW_FRAMES,
        )
        .is_err()
    {
        fail("extend", user_leaves_after);
    }
    // Per-leaf effective permissions + sampled kernel-half supervisor
    // translations (IDT/GDT/TSS/entry stack/handler) in the candidate.
    for (va, index, perms) in window {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(Some(t))
                if t.physical_address().value() == frame_phys(index)
                    && t.is_user_accessible()
                    && t.is_writable() == perms.is_writable()
                    && t.is_executable() == perms.is_executable() => {}
            _ => fail("leaf-audit", va),
        }
    }
    match critical_page_table.translate(VirtualAddress::new(GUARD_VA)) {
        Err(_) => {}
        _ => fail("leaf-audit", GUARD_VA),
    }
    let entry_stack_base = core::ptr::addr_of_mut!(ENTRY_STACK) as u64;
    let entry_stack_top = entry_stack_base + ENTRY_STACK_BYTES as u64;
    let (tss_base, _) = descriptor_tables::tss_range();
    let idtr = unsafe { activation::read_current_idtr() };
    let gdtr = unsafe { activation::read_current_gdtr() };
    for va in [
        idtr.base(),
        gdtr.base(),
        tss_base,
        entry_stack_base,
        entry_stack_top - PAGE_BYTES,
        blob_start,
    ] {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(Some(t)) if !t.is_user_accessible() => {}
            _ => fail("kernel-audit", va),
        }
    }

    // --- Install descriptors, gate, entry stack -------------------------
    // SAFETY: profile-only static, exclusively owned by this run.
    unsafe {
        core::ptr::write_bytes(entry_stack_base as *mut u8, ENTRY_FILL, ENTRY_STACK_BYTES);
        core::ptr::write_volatile(entry_stack_base as *mut u64, CANARY);
    }
    let (user_cs, user_ss) = match descriptor_tables::install_user_descriptors(entry_stack_top) {
        Some(selectors) => selectors,
        None => fail("descriptor", 1),
    };
    if !exceptions::install_user_exit_gate() {
        fail("gate", 0);
    }
    if !descriptor_tables::active_contract_valid() {
        fail("descriptor", 2);
    }

    // Kernel probe VA for phase B: kernel text base (supervisor RX).
    let probe_va = blob_start & !(PAGE_BYTES - 1);

    // Install handler context; the model moves into it and back out
    // after teardown so transitions stay exactly-once.
    // SAFETY: see SyncCell.
    unsafe {
        *HANDLER.0.get() = Some(HandlerContext {
            model,
            expect: Expectations {
                candidate_cr3,
                user_cs: user_cs as u64,
                user_ss: user_ss as u64,
                exit_rip,
                probe_rip,
                probe_va,
                entry_stack_base,
                entry_stack_top,
            },
            entries: 0,
        });
    }

    // --- Switch to candidate ---------------------------------------------
    // SAFETY: 21-blocker audit passed; candidate preserves kernel
    // text/data/stack/descriptors/IDT/HHDM/serial (sampled above);
    // IF=0; single BSP. SMEP/SMAP enabled only if advertised; the
    // kernel never dereferences the user window VA at CPL0.
    let prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
    let cr4_under = activation::current_cr4();
    if handler().model.switch_to_candidate().is_err() {
        fail("state", 0);
    }
    // SAFETY: see above; flush policy matches the readiness TLB plan.
    unsafe { activation::load_cr3_sustained(candidate_cr3) };
    if activation::observed_cr3() != candidate_cr3 || activation::interrupts_enabled() {
        fail("switch", activation::observed_cr3());
    }
    serial::write_str("[UMODE-LOAD] candidate_active=1 if=0 user_cs=");
    serial::write_hex_u64(user_cs as u64);
    serial::write_str(" user_ss=");
    serial::write_hex_u64(user_ss as u64);
    serial::write_str(" mappings=");
    serial::write_dec_u64(mappings_after);
    serial::write_str(" guards=");
    serial::write_dec_u64(guards_after);
    serial::write_str(" user_leaves=");
    serial::write_dec_u64(user_leaves_after);
    serial::write_str(" smep_enabled=");
    serial::write_dec_u64((cr4_under & (1 << 20) != 0) as u64);
    serial::write_str(" smap_enabled=");
    serial::write_dec_u64((cr4_under & (1 << 21) != 0) as u64);
    serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_USER_MODE_LOAD\r\n");

    // --- Phase A: compute + clean exit -----------------------------------
    if handler().model.arm_phase_a().is_err() {
        fail("state", 1);
    }
    handler().entries += 1;
    let args_a = EnterArgs {
        data_va: DATA_VA,
        probe_va,
        phase: 0,
        user_cs: user_cs as u64,
        user_ss: user_ss as u64,
        user_rsp: STACK_TOP,
        user_rip: CODE_VA,
    };
    // SAFETY: candidate active, descriptors/gate/rsp0 installed,
    // blob copied and audited, handler armed exactly once. Returns
    // only via the authorized exit switch-to-boot (outcome 1).
    let outcome_a = unsafe { zyros_umode_enter(&args_a) };
    if outcome_a != 1 || activation::observed_cr3() != candidate_cr3 {
        fail("phase-a", outcome_a);
    }
    // Evidence via HHDM (never the user VA at CPL0).
    let evidence_cs = hhdm_read_u64(hhdm_offset, data_physical, 8);
    let evidence_sum = hhdm_read_u64(hhdm_offset, data_physical, 16);
    let evidence_pattern = hhdm_read_u64(hhdm_offset, data_physical, 24);
    let evidence_rsp = hhdm_read_u64(hhdm_offset, data_physical, 32);
    if evidence_cs != user_cs as u64
        || evidence_sum != EXPECTED_SUM
        || evidence_pattern != STACK_PATTERN
        || evidence_rsp <= STACK_BASE
        || evidence_rsp > STACK_TOP
    {
        fail("evidence", evidence_sum);
    }

    // --- Phase B: isolation probe + classed kill --------------------------
    if handler().model.arm_phase_b().is_err() {
        fail("state", 2);
    }
    handler().entries += 1;
    let args_b = EnterArgs { phase: 1, ..args_a };
    // SAFETY: as phase A; the probe read faults on the supervisor
    // kernel page and the authorized kill switches to boot
    // (outcome 2), never resuming the user context.
    let outcome_b = unsafe { zyros_umode_enter(&args_b) };
    if outcome_b != 2 || activation::observed_cr3() != candidate_cr3 {
        fail("phase-b", outcome_b);
    }

    // --- Teardown under candidate -----------------------------------------
    // Entry-stack canary + watermark; user-stack canary intact.
    // SAFETY: entry stack exclusively owned; read-only observation.
    let entry_canary = unsafe { core::ptr::read_volatile(entry_stack_base as *const u64) };
    let mut watermark = 0u64;
    for offset in (8..ENTRY_STACK_BYTES).step_by(8) {
        // SAFETY: inside the entry stack range.
        let word =
            unsafe { core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64) };
        if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
            watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
            break;
        }
    }
    if entry_canary != CANARY || watermark == 0 || watermark >= ENTRY_STACK_BYTES as u64 {
        fail("entry-stack", watermark);
    }
    if hhdm_read_u64(hhdm_offset, frame_phys(2), 0) != CANARY {
        fail("user-stack", 0);
    }
    let _ = STACK_BYTES;

    // --- Switch back and restore -------------------------------------------
    // SAFETY: rollback root audited reachable; IF=0; exact old CR3.
    unsafe { activation::load_cr3_sustained(old_cr3) };
    // SAFETY: prior_cr4 came from enable_smep_smap_if_advertised.
    unsafe { activation::restore_cr4(prior_cr4) };
    if activation::observed_cr3() != old_cr3
        || activation::interrupts_enabled()
        || activation::current_cr4() != prior_cr4
    {
        fail("switch-back", activation::observed_cr3());
    }
    if !exceptions::remove_user_exit_gate() {
        fail("gate", 1);
    }
    if !descriptor_tables::remove_user_descriptors() {
        fail("descriptor", 3);
    }
    if descriptor_tables::rsp0() != descriptor_tables::bootstrap_rsp0()
        || !descriptor_tables::active_contract_valid()
    {
        fail("descriptor", 4);
    }
    // Remove additions; counts back to baseline exactly.
    for (va, _, _) in window {
        match critical_page_table.unmap_4k(VirtualAddress::new(va)) {
            Ok(Some(t)) if t.is_user_accessible() => {}
            _ => fail("remove", va),
        }
    }
    match critical_page_table.release_guard_4k(VirtualAddress::new(GUARD_VA)) {
        Ok(true) => {}
        _ => fail("remove", GUARD_VA),
    }
    let mappings_final = critical_page_table.mapping_count() as u64;
    let guards_final = critical_page_table.guard_count() as u64;
    let used_final = critical_page_table.used_table_frames() as u64;
    let user_leaves_final = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("remove", 0),
    };
    if mappings_final != mappings_before
        || guards_final != guards_before
        || used_final != used_before
        || user_leaves_final != 0
    {
        fail("baseline", mappings_final);
    }
    // Return the six frames with exact accounting.
    let mut frames_returned = 0u64;
    for slot in frames.iter_mut() {
        let frame = slot.take().expect("claimed frame");
        if frame_allocator.free_frame(frame).is_err() {
            fail("frame-return", frames_returned);
        }
        frames_returned += 1;
    }
    let pmm_after = frame_allocator.accounting_snapshot();
    if !pmm_after.is_consistent()
        || pmm_after.allocated_frames() != pmm_baseline.allocated_frames()
        || handoff_claim_words
            .iter()
            .any(|word| word.load(Ordering::Acquire) != 0)
    {
        fail("baseline", pmm_after.allocated_frames());
    }
    if handler()
        .model
        .switch_back(
            mappings_final - mappings_before,
            guards_final - guards_before,
            user_leaves_final,
            frames_returned,
        )
        .is_err()
    {
        fail("state", 3);
    }
    let accounting = handler().model.accounting();
    // SAFETY: handler no longer reachable (gate removed, user
    // context dead); clear the cell.
    unsafe {
        *HANDLER.0.get() = None;
    }

    serial::write_str("[UMODE-RESULT] entries=");
    serial::write_dec_u64(accounting.entries);
    serial::write_str(" exits=");
    serial::write_dec_u64(accounting.exits);
    serial::write_str(" kills=");
    serial::write_dec_u64(accounting.kills);
    serial::write_str(" faults=");
    serial::write_dec_u64(accounting.faults);
    serial::write_str(" sum=");
    serial::write_dec_u64(evidence_sum);
    serial::write_str(" mappings=");
    serial::write_dec_u64(mappings_final);
    serial::write_str(" guards=");
    serial::write_dec_u64(guards_final);
    serial::write_str(" user_leaves=0 frames_claimed=");
    serial::write_dec_u64(accounting.frames_claimed);
    serial::write_str(" frames_returned=");
    serial::write_dec_u64(accounting.frames_returned);
    serial::write_str(" pmm_allocated=");
    serial::write_dec_u64(pmm_after.allocated_frames());
    serial::write_str(" candidate_capacity=");
    serial::write_dec_u64(capacity);
    serial::write_str(" entry_watermark=");
    serial::write_dec_u64(watermark);
    serial::write_str(
        " old_root_restored=1 descriptors_removed=1 rsp0_restored=1 gate_removed=1 \
         reclaim_pending=1 production_no_go=1 retained=0\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_USER_MODE_PASSED\r\n");
}

// Blob + trampoline. The blob is copied to the code frame and only
// ever executed at CPL3 through its user VA; the kernel never
// executes it in place. Position-independent: arguments arrive in
// rdi (data VA), rsi (kernel probe VA), rdx (phase).
core::arch::global_asm!(
    r#"
    .section .text.zyros_umode_blob,"ax"
    .global zyros_umode_blob_start
    .type zyros_umode_blob_start, @function
zyros_umode_blob_start:
        cmp rdx, 1
        je zyros_umode_blob_probe
        // Phase A: CS evidence, magic check, sum 1..=1000 with a
        // call/ret subroutine (stack exercise), stack pattern.
        mov ax, cs
        movzx rax, ax
        mov qword ptr [rdi + 8], rax
        mov rax, qword ptr [rdi]
        mov rcx, 0x5a59524f55534552
        cmp rax, rcx
        jne zyros_umode_blob_bad
        xor eax, eax
        mov ecx, 1
zyros_umode_blob_sum_loop:
        call zyros_umode_blob_add
        inc rcx
        cmp rcx, 1001
        jne zyros_umode_blob_sum_loop
        mov qword ptr [rdi + 16], rax
        mov rax, 0xa5c33c5a12345678
        push rax
        pop rcx
        mov qword ptr [rdi + 24], rcx
        mov qword ptr [rdi + 32], rsp
        xor eax, eax
        mov edi, 500500
        .global zyros_umode_blob_exit
zyros_umode_blob_exit:
        int 0x80
        ud2
zyros_umode_blob_add:
        add rax, rcx
        ret
zyros_umode_blob_bad:
        ud2
        .global zyros_umode_blob_probe
zyros_umode_blob_probe:
        mov rax, qword ptr [rsi]
        ud2
    .global zyros_umode_blob_end
zyros_umode_blob_end:
    .size zyros_umode_blob_start, .-zyros_umode_blob_start
    .previous

    .section .text.zyros_umode_enter,"ax"
    .global zyros_umode_enter
    .type zyros_umode_enter, @function
zyros_umode_enter:
        push rbx
        push rbp
        push r12
        push r13
        push r14
        push r15
        lea rax, [rip + ZYROS_UMODE_BOOT_RSP]
        mov qword ptr [rax], rsp
        // Save DS/ES/FS/GS selectors for exact restore on return.
        xor eax, eax
        mov ax, ds
        mov r10, rax
        mov ax, es
        shl rax, 16
        or r10, rax
        mov ax, fs
        shl rax, 32
        or r10, rax
        mov ax, gs
        shl rax, 48
        or r10, rax
        lea rax, [rip + ZYROS_UMODE_SAVED_SEGS]
        mov qword ptr [rax], r10
        // CPL transition nulls SS; save the kernel SS for restore.
        xor eax, eax
        mov ax, ss
        lea r10, [rip + ZYROS_UMODE_SAVED_SS]
        mov qword ptr [r10], rax
        // iretq frame: SS, RSP, RFLAGS=0x2, CS, RIP.
        push qword ptr [rdi + 32]
        push qword ptr [rdi + 40]
        push 2
        push qword ptr [rdi + 24]
        push qword ptr [rdi + 48]
        // Segments: DS/ES = user data, FS/GS = null.
        mov ax, word ptr [rdi + 32]
        mov ds, ax
        mov es, ax
        xor eax, eax
        mov fs, ax
        mov gs, ax
        // User arguments; every other GPR zeroed (no leakage).
        mov rsi, qword ptr [rdi + 8]
        mov rdx, qword ptr [rdi + 16]
        mov rdi, qword ptr [rdi]
        xor eax, eax
        xor ebx, ebx
        xor ecx, ecx
        xor ebp, ebp
        xor r8d, r8d
        xor r9d, r9d
        xor r10d, r10d
        xor r11d, r11d
        xor r12d, r12d
        xor r13d, r13d
        xor r14d, r14d
        xor r15d, r15d
        iretq
    .size zyros_umode_enter, .-zyros_umode_enter

    .global zyros_umode_return_to_boot
    .type zyros_umode_return_to_boot, @function
zyros_umode_return_to_boot:
        lea rax, [rip + ZYROS_UMODE_SAVED_SEGS]
        mov r10, qword ptr [rax]
        mov rax, r10
        mov ds, ax
        shr rax, 16
        mov es, ax
        shr rax, 16
        mov fs, ax
        shr rax, 16
        mov gs, ax
        lea rax, [rip + ZYROS_UMODE_BOOT_RSP]
        mov rsp, qword ptr [rax]
        lea rax, [rip + ZYROS_UMODE_SAVED_SS]
        mov ax, word ptr [rax]
        mov ss, ax
        pop r15
        pop r14
        pop r13
        pop r12
        pop rbp
        pop rbx
        lea rax, [rip + ZYROS_UMODE_OUTCOME]
        mov rax, qword ptr [rax]
        ret
    .size zyros_umode_return_to_boot, .-zyros_umode_return_to_boot
    .previous
    "#
);
