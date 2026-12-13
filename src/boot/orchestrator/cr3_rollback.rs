// SPDX-License-Identifier: MIT OR Apache-2.0
//! Test-only CR3 transition rollback and post-resume retention audit.
//!
//! This phase is compiled only for the dedicated QEMU rollback profile. It
//! preserves the original active root, retains the detached candidate frames,
//! and verifies the resumed continuation before the terminal Stack audit.
//! It is not a production CR3 activation or reclamation authorization.

use core::sync::atomic::AtomicUsize;

use super::debugcon_write_str;
use crate::arch;
use crate::arch::x86_64::{
    activation::PagingCpuState,
    kernel_image::{KernelImageLayout, KernelImageSegment},
    paging_build::DetachedPageTable,
    paging_inspect::PageTableInspector,
};
use crate::boot::orchestrator::activation_readiness::ActivationReadinessPhaseEvidence;
use crate::memory::{MemoryRegionSource, MemoryZonePlanSummary, PhysicalFrameAllocator};

/// All validated state required by the test-only CR3 rollback continuation.
///
/// The context borrows the original PMM, the retained detached page-table
/// hierarchy, and the active-root inspector. It does not transfer allocator
/// ownership or authorize reclaiming candidate frames.
pub(super) struct Cr3RollbackInputs<'ctx, 'active_view, 'candidate_view, 'slots, 'allocator, S>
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
    pub(super) candidate_table_capacity: usize,
    pub(super) candidate_table_used: usize,
    pub(super) candidate_table_available: usize,
    pub(super) candidate_table_mapping_count: usize,
    pub(super) candidate_root_physical_address: u64,
    pub(super) cpu_paging_state: PagingCpuState,
    pub(super) readiness: ActivationReadinessPhaseEvidence,
    pub(super) critical_page_table:
        &'ctx mut DetachedPageTable<'candidate_view, 'slots, 'allocator>,
    pub(super) page_table_inspector: &'ctx PageTableInspector<'active_view>,
    pub(super) kernel_entry_address: u64,
    pub(super) kernel_image_layout: KernelImageLayout,
    pub(super) handoff_summary: MemoryZonePlanSummary,
    pub(super) bootstrap_stack: KernelImageSegment,
}

/// Execute the controlled test-only CR3 transition, resume on the original
/// root, and audit retained candidate mappings and allocator tokens.
///
/// # Safety boundary
/// The caller must provide the exact single-BSP boot state already validated
/// by activation readiness. Interrupts must remain disabled; the candidate
/// hierarchy and its 512 allocator tokens must remain exclusively owned and
/// retained until this function completes. The routine deliberately does not
/// reclaim candidate frames or enable production address-space activation.
#[inline(never)]
pub(super) fn run_test<S: MemoryRegionSource>(inputs: Cr3RollbackInputs<'_, '_, '_, '_, '_, S>) {
    let Cr3RollbackInputs {
        frame_allocator,
        handoff_claim_words,
        candidate_table_capacity,
        candidate_table_used,
        candidate_table_available,
        candidate_table_mapping_count,
        candidate_root_physical_address,
        cpu_paging_state,
        readiness,
        critical_page_table,
        page_table_inspector,
        kernel_entry_address,
        kernel_image_layout,
        handoff_summary,
        bootstrap_stack,
    } = inputs;

    // This test intentionally keeps the complete candidate root alive and
    // loads it into CR3 before provoking #UD. It is not a production PMM
    // handoff profile, so the zero-token quiescence gate is explicitly
    // deferred while all non-candidate fixtures must already be returned.
    let rollback_pmm_accounting = frame_allocator.accounting_snapshot();
    let rollback_claims_clear = handoff_claim_words
        .iter()
        .all(|word| word.load(core::sync::atomic::Ordering::Acquire) == 0);
    let rollback_interrupts_disabled = !arch::x86_64::activation::interrupts_enabled();
    if !rollback_pmm_accounting.is_consistent()
        || rollback_pmm_accounting.allocated_frames() != candidate_table_capacity as u64
        || rollback_pmm_accounting.total_frames() != handoff_summary.frame_count()
        || !rollback_claims_clear
        || !rollback_interrupts_disabled
    {
        arch::x86_64::serial::write_str(
            "[FAIL] CR3 rollback profile has unexpected PMM tokens or invalid claims.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_CR3_PROFILE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[PMM-LATE-CHECK] mode=cr3-rollback-test consistent=1 allocated=",
    );
    arch::x86_64::serial::write_dec_u64(rollback_pmm_accounting.allocated_frames());
    arch::x86_64::serial::write_str(" candidate_frames=");
    arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
    arch::x86_64::serial::write_str(" candidate_used=");
    arch::x86_64::serial::write_dec_u64(candidate_table_used as u64);
    arch::x86_64::serial::write_str(" candidate_available=");
    arch::x86_64::serial::write_dec_u64(candidate_table_available as u64);
    arch::x86_64::serial::write_str(
        " claims_clear=1 interrupts_disabled=1 quiescence=deferred\r\n",
    );
    arch::x86_64::serial::write_str("[PMM-CR3-ROLLBACK-RETENTION] candidate_frames=");
    arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
    arch::x86_64::serial::write_str(" retained=1 quiescence=deferred\r\n");
    debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_SKIPPED_CR3_TEST\r\n");
    #[cfg(feature = "qemu-cr3-rollback-test")]
    {
        if arch::x86_64::activation::interrupts_enabled() {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback test requires maskable interrupts to remain disabled.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Bit 63 is the write-only CR3 no-flush control when PCID is enabled;
        // keep the saved/logged value in the exact form used by rollback.
        let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
        let candidate_cr3 = readiness.report.candidate_cr3_value();
        if (old_cr3 & !0xfff) != cpu_paging_state.active_root_physical_address()
            || (candidate_cr3 & !0xfff) != candidate_root_physical_address
        {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback test root values do not match the audited roots.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        if candidate_cr3 == 0 {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback test has no valid candidate root.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if let Err(error) = unsafe { arch::x86_64::activation::arm_transition_rollback(old_cr3) } {
            arch::x86_64::serial::write_str("[FAIL] Could not arm CR3 rollback: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str(
            "[TEST] Loading detached candidate CR3; controlled #UD must roll back to the old root.\r\n",
        );
        arch::x86_64::serial::write_str("[TRANSITION] old_cr3=");
        arch::x86_64::serial::write_hex_u64(old_cr3);
        arch::x86_64::serial::write_str(" candidate_cr3=");
        arch::x86_64::serial::write_hex_u64(candidate_cr3);
        arch::x86_64::serial::write_str("\r\n");

        let rollback_resumed =
            unsafe { arch::x86_64::activation::switch_to_candidate_then_raise_ud(candidate_cr3) };
        let post_rollback_paging_state =
            unsafe { arch::x86_64::activation::PagingCpuState::capture() };
        let old_root_restored = post_rollback_paging_state.active_root_physical_address()
            == (old_cr3 & !0x0fff)
            && (post_rollback_paging_state.raw_cr3() & !(1u64 << 63)) == old_cr3;
        if !rollback_resumed
            || !arch::x86_64::activation::cr3_rollback_probe_recovered()
            || !old_root_restored
            || arch::x86_64::activation::interrupts_enabled()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback probe did not resume safely on the original root.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_RESUME_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        super::cr3_retention_audit::audit_after_resume(
            super::cr3_retention_audit::Cr3PostResumeRetentionInputs {
                frame_allocator,
                handoff_claim_words,
                candidate_table_capacity,
                candidate_table_used,
                candidate_table_available,
                candidate_table_mapping_count,
                candidate_root_physical_address,
                old_cr3,
                critical_page_table: &*critical_page_table,
                page_table_inspector,
                kernel_entry_address,
                kernel_image_layout,
                handoff_summary,
                bootstrap_stack,
            },
        );
    }
}
