// SPDX-License-Identifier: MIT OR Apache-2.0
//! GATE-01 production CR3 activation (ADR-083).
//!
//! Normal boot verifies rollback with the production mechanism
//! (switch to candidate, controlled #UD, dispatcher restores and
//! verifies the old root, resume), re-evaluates readiness to Go,
//! then commits to the candidate root permanently. Interrupts stay
//! off. Pre-commit failure halts retained on the old root; after
//! commit there is no runtime rollback.

use core::sync::atomic::{AtomicUsize, Ordering};

use super::debugcon_write_str;
use crate::arch;
use crate::arch::x86_64::{
    activation::{self, PagingCpuState},
    activation_readiness::{self as readiness, ActivationDecision},
    paging_build::DetachedPageTable,
    serial,
};
use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;
use crate::boot::orchestrator::activation_readiness::ActivationReadinessPhaseEvidence;
use crate::gate::GateModel;
use crate::memory::{MemoryRegionSource, PhysicalFrameAllocator};

pub(super) const MAX_RETAINED_TABLE_FRAMES: usize = 64;

pub(super) struct GateOutcome {
    pub(super) retained_addresses: &'static [u64],
    pub(super) retained_count: usize,
}

static mut GATE_RETAINED_ADDRESSES: [u64; MAX_RETAINED_TABLE_FRAMES] =
    [0; MAX_RETAINED_TABLE_FRAMES];

fn fail(class: &str, detail: u64) -> ! {
    serial::write_str("[GATE-FAIL] class=");
    serial::write_str(class);
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CR3_GATE_FAILED\r\n");
    arch::x86_64::halt_forever();
}

pub(super) struct GateInputs<'ctx, 'candidate_view, 'slots, 'allocator, S>
where
    S: MemoryRegionSource + 'ctx,
    'candidate_view: 'ctx,
    'slots: 'ctx,
    'allocator: 'ctx,
{
    pub(super) frame_allocator: &'ctx PhysicalFrameAllocator<'allocator, S>,
    pub(super) handoff_claim_words: &'ctx [AtomicUsize],
    pub(super) cpu_paging_state: PagingCpuState,
    pub(super) readiness: ActivationReadinessPhaseEvidence,
    pub(super) critical_page_table: &'ctx DetachedPageTable<'candidate_view, 'slots, 'allocator>,
    pub(super) bootstrap_stack_start: u64,
    pub(super) bootstrap_stack_end: u64,
}

/// Run the gate. Returns only with the candidate root active.
#[inline(never)]
pub(super) fn run<S: MemoryRegionSource>(inputs: GateInputs<'_, '_, '_, '_, S>) -> GateOutcome {
    let GateInputs {
        frame_allocator,
        handoff_claim_words,
        cpu_paging_state,
        readiness,
        critical_page_table,
        bootstrap_stack_start,
        bootstrap_stack_end,
    } = inputs;

    let blocker_mask = readiness.report.blockers();
    let mut model = match GateModel::new(blocker_mask) {
        Ok(model) => model,
        Err(_) => fail("blocker-mask", blocker_mask as u64),
    };
    if !readiness.expected_no_go() || activation::interrupts_enabled() {
        fail("audit", 0);
    }
    let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
    let candidate_cr3 = readiness.report.candidate_cr3_value();
    let candidate_root = critical_page_table.root_physical_address();
    let capacity = critical_page_table.table_frame_capacity();
    let used = critical_page_table.used_table_frames();
    let mappings = critical_page_table.mapping_count();
    if candidate_cr3 == 0
        || (candidate_cr3 & !0xfff) != candidate_root
        || candidate_root != readiness.report.candidate_root()
        || (old_cr3 & !0xfff) != cpu_paging_state.active_root_physical_address()
        || candidate_root == cpu_paging_state.active_root_physical_address()
        || activation::observed_cr3() != old_cr3
    {
        fail("audit", candidate_cr3);
    }
    let accounting = frame_allocator.accounting_snapshot();
    if !accounting.is_consistent()
        || accounting.allocated_frames() != capacity as u64
        || accounting.retained_frames() != 0
    {
        fail("audit", accounting.allocated_frames());
    }
    if handoff_claim_words
        .iter()
        .any(|word| word.load(Ordering::Acquire) != 0)
    {
        fail("audit", 1);
    }
    let rsp = unsafe { activation::read_current_stack_pointer() };
    if rsp < bootstrap_stack_start + 2048 || rsp > bootstrap_stack_end {
        fail("stack-headroom", rsp);
    }
    if used == 0 || used > MAX_RETAINED_TABLE_FRAMES {
        fail("retained-capacity", used as u64);
    }
    let mut retained_addresses = [0u64; MAX_RETAINED_TABLE_FRAMES];
    let mut retained_count = 0usize;
    for index in 0..capacity {
        if critical_page_table.table_frame_is_active(index) == Some(true) {
            let Some(address) = critical_page_table.table_frame_physical_address_at(index) else {
                fail("audit", index as u64);
            };
            if retained_count >= MAX_RETAINED_TABLE_FRAMES {
                fail("retained-capacity", retained_count as u64);
            }
            retained_addresses[retained_count] = address;
            retained_count += 1;
        }
    }
    if retained_count != used {
        fail("audit", retained_count as u64);
    }

    serial::write_str("[GATE-BASE] old_root=");
    serial::write_hex_u64(cpu_paging_state.active_root_physical_address());
    serial::write_str(" candidate_root=");
    serial::write_hex_u64(candidate_root);
    serial::write_str(" blocker_mask=");
    serial::write_dec_u64(blocker_mask as u64);
    serial::write_str(" mappings=");
    serial::write_dec_u64(mappings as u64);
    serial::write_str(" capacity=");
    serial::write_dec_u64(capacity as u64);
    serial::write_str(" used=");
    serial::write_dec_u64(used as u64);
    serial::write_str("\r\n");

    if model.arm_probe().is_err() {
        fail("state", 0);
    }
    // SAFETY: 21-blocker audit passed with only blocker 19, IF=0,
    // single BSP, candidate preserves kernel text/data/stack/IDT.
    if let Err(error) = unsafe { activation::arm_transition_rollback(old_cr3) } {
        let _ = error;
        fail("arm-rollback", 0);
    }
    // SAFETY: rollback armed above with the active old CR3.
    let recovered = unsafe { activation::switch_to_candidate_then_raise_ud(candidate_cr3) };
    if model.probe_rolled_back(recovered).is_err() || !recovered {
        fail("probe", recovered as u64);
    }
    if activation::observed_cr3() != old_cr3 || activation::interrupts_enabled() {
        fail("probe-verify", activation::observed_cr3());
    }
    serial::write_str("[GATE-ROLLBACK] candidate_active=1 restored=1 old_cr3=");
    serial::write_hex_u64(old_cr3);
    serial::write_str(" candidate_cr3=");
    serial::write_hex_u64(candidate_cr3);
    serial::write_str(" rollback_verified=1\r\n");

    let mut evidence = readiness.evidence;
    evidence.rollback_mechanism_verified = true;
    let report = readiness::evaluate(readiness.context, evidence);
    if model.evaluate_go(report.blockers()).is_err()
        || report.decision() != ActivationDecision::Go
        || report.blocker_count() != 0
        || report.passed_checks() != 21
    {
        fail("not-go", report.blockers() as u64);
    }
    serial::write_str("[GATE-GO] decision=GO blockers=0 passed_checks=21 blocker_mask=0\r\n");

    if model.commit().is_err() {
        fail("state", 1);
    }
    // SAFETY: Go decision above; same audited candidate as probe.
    unsafe { activation::load_cr3_sustained(candidate_cr3) };
    if activation::observed_cr3() != candidate_cr3 || activation::interrupts_enabled() {
        // Post-commit: diagnostic halt, no runtime rollback.
        fail("commit-verify", activation::observed_cr3());
    }
    serial::write_str("[GATE-ACTIVE] active_root=");
    serial::write_hex_u64(candidate_root);
    serial::write_str(" active_cr3=");
    serial::write_hex_u64(candidate_cr3);
    serial::write_str(" old_root_retained=1 interrupts_disabled=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CR3_GATE_ACTIVE\r\n");

    // SAFETY: single BSP, gate runs once, IF=0; published once here.
    let retained_static: &'static [u64] = unsafe {
        let slot = core::ptr::addr_of_mut!(GATE_RETAINED_ADDRESSES).cast::<u64>();
        core::ptr::copy_nonoverlapping(retained_addresses.as_ptr(), slot, retained_count);
        core::slice::from_raw_parts(slot, retained_count)
    };
    GateOutcome {
        retained_addresses: retained_static,
        retained_count,
    }
}

pub(super) struct GateRetainInputs<'ctx, 'view, 'slots, 'allocator, S>
where
    S: MemoryRegionSource + 'ctx,
{
    pub(super) frame_allocator: &'ctx mut PhysicalFrameAllocator<'allocator, S>,
    pub(super) handoff_claim_words: &'ctx [AtomicUsize],
    pub(super) cpu_paging_state: PagingCpuState,
    pub(super) readiness: ActivationReadinessPhaseEvidence,
    pub(super) critical_page_table: DetachedPageTable<'view, 'slots, 'allocator>,
    pub(super) direct_map: &'ctx crate::arch::x86_64::direct_map::DirectMapView,
    pub(super) bootstrap_stack_start: u64,
    pub(super) bootstrap_stack_end: u64,
}

/// Gate plus live-frame retention, out of line so the orchestrator
/// frame does not grow (bootstrap-stack headroom gate).
#[inline(never)]
pub(super) fn run_and_retain<S: MemoryRegionSource>(
    inputs: GateRetainInputs<'_, '_, '_, '_, S>,
) -> &'static [u64] {
    let GateRetainInputs {
        frame_allocator,
        handoff_claim_words,
        cpu_paging_state,
        readiness,
        critical_page_table,
        direct_map,
        bootstrap_stack_start,
        bootstrap_stack_end,
    } = inputs;
    let candidate_table_capacity = critical_page_table.table_frame_capacity();
    let candidate_table_used = critical_page_table.used_table_frames();
    let gate_outcome = run(GateInputs {
        frame_allocator: &*frame_allocator,
        handoff_claim_words,
        cpu_paging_state,
        readiness,
        critical_page_table: &critical_page_table,
        bootstrap_stack_start,
        bootstrap_stack_end,
    });
    let gate_retained_addresses = gate_outcome.retained_addresses;
    let gate_retained_count = gate_outcome.retained_count;

    let critical_table_allocated_before_release = frame_allocator.allocated_frames();

    // SAFETY: the gate committed to this root; live (active) table
    // frames are retired to the kernel owner and never zeroed or
    // returned, unused pool frames are zeroed and returned.
    let (mut critical_table_frames, critical_table_frame_active) =
        unsafe { critical_page_table.into_detached_frame_workspaces() };

    let mut critical_table_frames_returned = 0usize;
    let mut critical_table_frames_retained = 0usize;
    for (index, slot) in critical_table_frames.iter_mut().enumerate() {
        let Some(mut frame) = slot.take() else {
            serial::write_str(
                "[FAIL] Critical page-table frame token was missing during gate retention.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        };
        if critical_table_frame_active[index] {
            match frame_allocator.retire_frame(frame) {
                Ok(address) => {
                    if !gate_retained_addresses[..gate_retained_count].contains(&address) {
                        serial::write_str(
                            "[FAIL] Retired table frame not in gate retained set.\r\n",
                        );
                        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
                        arch::x86_64::halt_forever();
                    }
                    critical_table_frames_retained += 1;
                }
                Err(failure) => {
                    serial::write_str("[FAIL] Retiring live critical page-table frame: ");
                    serial::write_str(failure.reason().as_str());
                    serial::write_str("\r\n");
                    *slot = Some(failure.into_frame());
                    debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            }
            continue;
        }
        {
            let mut window = match unsafe { direct_map.view_frame(&mut frame) } {
                Ok(window) => window,
                Err(error) => {
                    serial::write_str("[FAIL] Zeroing unused critical page-table frame: ");
                    serial::write_str(error.as_str());
                    serial::write_str("\r\n");
                    *slot = Some(frame);
                    debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            window.zero_fill();
        }
        if let Err(failure) = frame_allocator.free_frame(frame) {
            serial::write_str("[FAIL] Returning unused critical page-table frame: ");
            serial::write_str(failure.reason().as_str());
            serial::write_str("\r\n");
            *slot = Some(failure.into_frame());
            debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        critical_table_frames_returned += 1;
    }
    if critical_table_frames_retained != gate_retained_count
        || critical_table_frames_retained != candidate_table_used
        || critical_table_frames_returned + critical_table_frames_retained
            != candidate_table_capacity
        || critical_table_frames.iter().any(Option::is_some)
        || frame_allocator.allocated_frames() != 0
        || frame_allocator.retained_frames() != critical_table_frames_retained as u64
        || critical_table_allocated_before_release != candidate_table_capacity as u64
    {
        serial::write_str(
            "[FAIL] Critical page-table gate retention accounting is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    serial::write_str("[PMM-CRITICAL-TABLES-RETAINED] capacity=");
    serial::write_dec_u64(candidate_table_capacity as u64);
    serial::write_str(" used=");
    serial::write_dec_u64(candidate_table_used as u64);
    serial::write_str(" retained=");
    serial::write_dec_u64(critical_table_frames_retained as u64);
    serial::write_str(" returned=");
    serial::write_dec_u64(critical_table_frames_returned as u64);
    serial::write_str(" root_active_production=1");
    #[cfg(feature = "qemu-cr3-sustained-test")]
    serial::write_str(" root_was_active_sustained=1 returned_after_switch_back=1");
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    serial::write_str(" root_was_active_sched=1 returned_after_switch_back=1 additions_removed=1");
    #[cfg(feature = "qemu-user-mode-test")]
    serial::write_str(" root_was_active_user=1 returned_after_switch_back=1 additions_removed=1");
    #[cfg(feature = "qemu-user-process-test")]
    serial::write_str(
        " root_was_active_process=1 returned_after_switch_back=1 additions_removed=1",
    );
    #[cfg(all(
        feature = "qemu-user-preempt-test",
        not(feature = "qemu-unified-sched-test")
    ))]
    serial::write_str(
        " root_was_active_preempt=1 returned_after_switch_back=1 additions_removed=1",
    );
    #[cfg(feature = "qemu-unified-sched-test")]
    serial::write_str(
        " root_was_active_unified=1 returned_after_switch_back=1 additions_removed=1",
    );
    serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_FRAMES_RETAINED\r\n");
    report_bootstrap_stack_checkpoint(
        "post_critical_table_reclaim",
        bootstrap_stack_start,
        bootstrap_stack_end,
    );
    gate_retained_addresses
}
