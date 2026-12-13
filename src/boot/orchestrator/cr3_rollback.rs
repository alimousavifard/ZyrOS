// SPDX-License-Identifier: MIT OR Apache-2.0
//! Test-only CR3 transition rollback and post-resume retention audit.
//!
//! This phase is compiled only for the dedicated QEMU rollback profile. It
//! preserves the original active root, retains the detached candidate frames,
//! and verifies the resumed continuation before the terminal Stack audit.
//! It is not a production CR3 activation or reclamation authorization.

use core::sync::atomic::AtomicUsize;

use crate::arch::x86_64::{
    activation::PagingCpuState,
    kernel_image::{KernelImageLayout, KernelImageSegment},
    paging_build::DetachedPageTable,
    paging_inspect::PageTableInspector,
};
use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;
use crate::boot::orchestrator::activation_readiness::ActivationReadinessPhaseEvidence;
use crate::memory::{MemoryRegionSource, MemoryZonePlanSummary, PhysicalFrameAllocator};
use crate::{arch, memory};
use super::debugcon_write_str;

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
pub(super) fn run_test<S: MemoryRegionSource>(
    inputs: Cr3RollbackInputs<'_, '_, '_, '_, '_, S>,
) {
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
    report_bootstrap_stack_checkpoint(
        "post_allocator_pre_transition",
        bootstrap_stack.start(),
        bootstrap_stack.end(),
    );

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

        // IRETQ returned to the original Rust continuation. Re-audit the
        // detached candidate hierarchy now, rather than relying on the
        // pre-transition PMM snapshot or a hard-coded retention diagnostic.
        // Candidate frames remain intentionally retained until this test
        // profile halts; this is not a reclamation authorization.
        let post_resume_rsp = unsafe { arch::x86_64::activation::read_current_stack_pointer() };
        let post_resume_paging_state =
            unsafe { arch::x86_64::activation::PagingCpuState::capture() };
        let post_resume_pmm_accounting = frame_allocator.accounting_snapshot();
        let post_resume_claims_clear = handoff_claim_words
            .iter()
            .all(|word| word.load(core::sync::atomic::Ordering::Acquire) == 0);
        let post_resume_interrupts_disabled = !arch::x86_64::activation::interrupts_enabled();

        let post_resume_workspace_slots = critical_page_table
            .frame_workspace()
            .iter()
            .filter(|slot| slot.is_some())
            .count();
        let post_resume_active_slots = (0..candidate_table_capacity)
            .filter(|index| critical_page_table.table_frame_is_active(*index) == Some(true))
            .count();
        let mut post_resume_unique_frame_addresses = true;
        let mut post_resume_frame_issue_index = usize::MAX;
        let mut post_resume_frame_issue_kind = 0u64;
        let mut post_resume_frame_issue_address = 0u64;
        for index in 0..candidate_table_capacity {
            let Some(address) = critical_page_table.table_frame_physical_address_at(index) else {
                post_resume_unique_frame_addresses = false;
                post_resume_frame_issue_index = index;
                post_resume_frame_issue_kind = 1; // missing token/address
                break;
            };
            if address == 0 || address & 0x0fff != 0 {
                post_resume_unique_frame_addresses = false;
                post_resume_frame_issue_index = index;
                post_resume_frame_issue_kind = 2; // zero or unaligned address
                post_resume_frame_issue_address = address;
                break;
            }
            for previous in 0..index {
                if critical_page_table.table_frame_physical_address_at(previous) == Some(address) {
                    post_resume_unique_frame_addresses = false;
                    post_resume_frame_issue_index = index;
                    post_resume_frame_issue_kind = 3; // duplicate physical address
                    post_resume_frame_issue_address = address;
                    break;
                }
            }
            if !post_resume_unique_frame_addresses {
                break;
            }
        }
        let post_resume_workspace_root = critical_page_table.root_physical_address();
        let post_resume_root_slot_address = critical_page_table
            .table_frame_physical_address_at(0)
            .unwrap_or(0);
        let post_resume_root_slot_verified =
            post_resume_root_slot_address == candidate_root_physical_address;
        let post_resume_active_root_matches =
            post_resume_paging_state.active_root_physical_address() == (old_cr3 & !0x0fff);
        let post_resume_raw_cr3_matches =
            (post_resume_paging_state.raw_cr3() & !(1u64 << 63)) == old_cr3;
        let post_resume_candidate_root_distinct = candidate_root_physical_address
            != post_resume_paging_state.active_root_physical_address();
        let post_resume_root_verified = post_resume_workspace_root
            == candidate_root_physical_address
            && post_resume_candidate_root_distinct
            && post_resume_active_root_matches
            && post_resume_raw_cr3_matches;

        let post_resume_capacity_matches =
            critical_page_table.table_frame_capacity() == candidate_table_capacity;
        let post_resume_used_matches =
            critical_page_table.used_table_frames() == candidate_table_used;
        let post_resume_available_matches =
            critical_page_table.available_table_frames() == candidate_table_available;
        let post_resume_mapping_count_matches =
            critical_page_table.mapping_count() == candidate_table_mapping_count;
        let post_resume_workspace_slots_match =
            post_resume_workspace_slots == candidate_table_capacity;
        let post_resume_active_slots_match = post_resume_active_slots == candidate_table_used;
        let post_resume_workspace_arithmetic_matches = critical_page_table
            .used_table_frames()
            .checked_add(critical_page_table.available_table_frames())
            == Some(critical_page_table.table_frame_capacity());
        let post_resume_workspace_verified = post_resume_capacity_matches
            && post_resume_used_matches
            && post_resume_available_matches
            && post_resume_mapping_count_matches
            && post_resume_workspace_slots_match
            && post_resume_active_slots_match
            && post_resume_unique_frame_addresses
            && post_resume_root_slot_verified;

        let kernel_virtual_address = memory::VirtualAddress::new(kernel_entry_address);
        let candidate_kernel_translation = critical_page_table.translate(kernel_virtual_address);
        let active_kernel_translation = page_table_inspector.translate(kernel_virtual_address);
        let post_resume_kernel_candidate_present =
            matches!(&candidate_kernel_translation, Ok(Some(_)));
        let post_resume_kernel_active_present = matches!(&active_kernel_translation, Ok(Some(_)));
        let post_resume_kernel_physical_match =
            match (&candidate_kernel_translation, &active_kernel_translation) {
                (Ok(Some(candidate)), Ok(Some(active))) => {
                    candidate.physical_address() == active.physical_address()
                }
                _ => false,
            };
        let post_resume_kernel_candidate_permissions_verified = match &candidate_kernel_translation
        {
            Ok(Some(candidate)) => {
                candidate.is_executable()
                    && !candidate.is_writable()
                    && !candidate.is_user_accessible()
            }
            _ => false,
        };
        let post_resume_kernel_active_permissions_verified = match &active_kernel_translation {
            Ok(Some(active)) => {
                active.permissions().is_executable()
                    && !active.permissions().is_writable()
                    && !active.permissions().is_user_accessible()
            }
            _ => false,
        };
        let post_resume_kernel_translation_verified = post_resume_kernel_candidate_present
            && post_resume_kernel_active_present
            && post_resume_kernel_physical_match
            && post_resume_kernel_candidate_permissions_verified
            && post_resume_kernel_active_permissions_verified;

        let stack_range_after_resume = kernel_image_layout.bootstrap_stack();
        let post_resume_stack_in_range = post_resume_rsp >= stack_range_after_resume.start()
            && post_resume_rsp < stack_range_after_resume.end();
        let stack_virtual_address = memory::VirtualAddress::new(post_resume_rsp);
        let candidate_stack_translation = critical_page_table.translate(stack_virtual_address);
        let active_stack_translation = page_table_inspector.translate(stack_virtual_address);
        let post_resume_stack_candidate_present =
            matches!(&candidate_stack_translation, Ok(Some(_)));
        let post_resume_stack_active_present = matches!(&active_stack_translation, Ok(Some(_)));
        let post_resume_stack_physical_match =
            match (&candidate_stack_translation, &active_stack_translation) {
                (Ok(Some(candidate)), Ok(Some(active))) => {
                    candidate.physical_address() == active.physical_address()
                }
                _ => false,
            };
        let post_resume_stack_candidate_permissions_verified = match &candidate_stack_translation {
            Ok(Some(candidate)) => {
                candidate.is_writable()
                    && !candidate.is_executable()
                    && !candidate.is_user_accessible()
            }
            _ => false,
        };
        let post_resume_stack_active_permissions_verified = match &active_stack_translation {
            Ok(Some(active)) => {
                active.permissions().is_writable()
                    && !active.permissions().is_executable()
                    && !active.permissions().is_user_accessible()
            }
            _ => false,
        };
        let post_resume_stack_translation_verified = post_resume_stack_in_range
            && post_resume_stack_candidate_present
            && post_resume_stack_active_present
            && post_resume_stack_physical_match
            && post_resume_stack_candidate_permissions_verified
            && post_resume_stack_active_permissions_verified;

        let post_resume_pmm_consistent = post_resume_pmm_accounting.is_consistent();
        let post_resume_pmm_allocated_matches =
            post_resume_pmm_accounting.allocated_frames() == candidate_table_capacity as u64;
        let post_resume_pmm_total_matches =
            post_resume_pmm_accounting.total_frames() == handoff_summary.frame_count();
        let post_resume_pmm_verified = post_resume_pmm_consistent
            && post_resume_pmm_allocated_matches
            && post_resume_pmm_total_matches
            && post_resume_claims_clear
            && post_resume_interrupts_disabled;

        // Emit every post-IRETQ predicate before the fail-closed decision. The
        // diagnostic path is observational only: it does not weaken or skip
        // any retention, translation, ownership, or interrupt-state check.
        arch::x86_64::serial::write_str("[CR3-POST-RESUME-ROOT] candidate=");
        arch::x86_64::serial::write_hex_u64(candidate_root_physical_address);
        arch::x86_64::serial::write_str(" workspace_root=");
        arch::x86_64::serial::write_hex_u64(post_resume_workspace_root);
        arch::x86_64::serial::write_str(" root_slot=");
        arch::x86_64::serial::write_hex_u64(post_resume_root_slot_address);
        arch::x86_64::serial::write_str(" active_root=");
        arch::x86_64::serial::write_hex_u64(
            post_resume_paging_state.active_root_physical_address(),
        );
        arch::x86_64::serial::write_str(" expected_old_root=");
        arch::x86_64::serial::write_hex_u64(old_cr3 & !0x0fff);
        arch::x86_64::serial::write_str(" raw_cr3=");
        arch::x86_64::serial::write_hex_u64(post_resume_paging_state.raw_cr3());
        arch::x86_64::serial::write_str(" candidate_distinct=");
        arch::x86_64::serial::write_dec_u64(post_resume_candidate_root_distinct as u64);
        arch::x86_64::serial::write_str(" active_root_matches=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_root_matches as u64);
        arch::x86_64::serial::write_str(" raw_cr3_matches=");
        arch::x86_64::serial::write_dec_u64(post_resume_raw_cr3_matches as u64);
        arch::x86_64::serial::write_str(" root_slot_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_root_slot_verified as u64);
        arch::x86_64::serial::write_str(" root_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_root_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-WORKSPACE] capacity=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.table_frame_capacity() as u64);
        arch::x86_64::serial::write_str(" expected_capacity=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" used=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.used_table_frames() as u64);
        arch::x86_64::serial::write_str(" expected_used=");
        arch::x86_64::serial::write_dec_u64(candidate_table_used as u64);
        arch::x86_64::serial::write_str(" available=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.available_table_frames() as u64);
        arch::x86_64::serial::write_str(" expected_available=");
        arch::x86_64::serial::write_dec_u64(candidate_table_available as u64);
        arch::x86_64::serial::write_str(" used_plus_available_valid=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_arithmetic_matches as u64);
        arch::x86_64::serial::write_str(" mappings=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.mapping_count() as u64);
        arch::x86_64::serial::write_str(" expected_mappings=");
        arch::x86_64::serial::write_dec_u64(candidate_table_mapping_count as u64);
        arch::x86_64::serial::write_str(" slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_slots as u64);
        arch::x86_64::serial::write_str(" active_slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_slots as u64);
        arch::x86_64::serial::write_str(" unique_aligned_frames=");
        arch::x86_64::serial::write_dec_u64(post_resume_unique_frame_addresses as u64);
        arch::x86_64::serial::write_str(" frame_issue_index=");
        arch::x86_64::serial::write_dec_u64(post_resume_frame_issue_index as u64);
        arch::x86_64::serial::write_str(" frame_issue_kind=");
        arch::x86_64::serial::write_dec_u64(post_resume_frame_issue_kind);
        arch::x86_64::serial::write_str(" frame_issue_address=");
        arch::x86_64::serial::write_hex_u64(post_resume_frame_issue_address);
        arch::x86_64::serial::write_str(" capacity_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_capacity_matches as u64);
        arch::x86_64::serial::write_str(" used_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_used_matches as u64);
        arch::x86_64::serial::write_str(" available_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_available_matches as u64);
        arch::x86_64::serial::write_str(" mapping_count_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_mapping_count_matches as u64);
        arch::x86_64::serial::write_str(" slots_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_slots_match as u64);
        arch::x86_64::serial::write_str(" active_slots_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_slots_match as u64);
        arch::x86_64::serial::write_str(" workspace_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let candidate_kernel_physical_address = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let active_kernel_physical_address = match &active_kernel_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let candidate_kernel_page_size = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let active_kernel_page_size = match &active_kernel_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let candidate_kernel_writable = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.is_writable(),
            _ => false,
        };
        let candidate_kernel_executable = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.is_executable(),
            _ => false,
        };
        let candidate_kernel_user = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.is_user_accessible(),
            _ => false,
        };
        let active_kernel_writable = match &active_kernel_translation {
            Ok(Some(translation)) => translation.permissions().is_writable(),
            _ => false,
        };
        let active_kernel_executable = match &active_kernel_translation {
            Ok(Some(translation)) => translation.permissions().is_executable(),
            _ => false,
        };
        let active_kernel_user = match &active_kernel_translation {
            Ok(Some(translation)) => translation.permissions().is_user_accessible(),
            _ => false,
        };

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-KERNEL] va=");
        arch::x86_64::serial::write_hex_u64(kernel_entry_address);
        arch::x86_64::serial::write_str(" candidate_status=");
        match &candidate_kernel_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" active_status=");
        match &active_kernel_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" candidate_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_candidate_present as u64);
        arch::x86_64::serial::write_str(" active_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_active_present as u64);
        arch::x86_64::serial::write_str(" candidate_pa=");
        arch::x86_64::serial::write_hex_u64(candidate_kernel_physical_address);
        arch::x86_64::serial::write_str(" active_pa=");
        arch::x86_64::serial::write_hex_u64(active_kernel_physical_address);
        arch::x86_64::serial::write_str(" physical_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_physical_match as u64);
        arch::x86_64::serial::write_str(" candidate_page_bytes=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_page_size);
        arch::x86_64::serial::write_str(" active_page_bytes=");
        arch::x86_64::serial::write_dec_u64(active_kernel_page_size);
        arch::x86_64::serial::write_str(" candidate_writable=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_writable as u64);
        arch::x86_64::serial::write_str(" candidate_executable=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_executable as u64);
        arch::x86_64::serial::write_str(" candidate_user=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_user as u64);
        arch::x86_64::serial::write_str(" active_writable=");
        arch::x86_64::serial::write_dec_u64(active_kernel_writable as u64);
        arch::x86_64::serial::write_str(" active_executable=");
        arch::x86_64::serial::write_dec_u64(active_kernel_executable as u64);
        arch::x86_64::serial::write_str(" active_user=");
        arch::x86_64::serial::write_dec_u64(active_kernel_user as u64);
        arch::x86_64::serial::write_str(" candidate_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(
            post_resume_kernel_candidate_permissions_verified as u64,
        );
        arch::x86_64::serial::write_str(" active_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_active_permissions_verified as u64);
        arch::x86_64::serial::write_str(" verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_translation_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let candidate_stack_physical_address = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let active_stack_physical_address = match &active_stack_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let candidate_stack_page_size = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let active_stack_page_size = match &active_stack_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let candidate_stack_writable = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.is_writable(),
            _ => false,
        };
        let candidate_stack_executable = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.is_executable(),
            _ => false,
        };
        let candidate_stack_user = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.is_user_accessible(),
            _ => false,
        };
        let active_stack_writable = match &active_stack_translation {
            Ok(Some(translation)) => translation.permissions().is_writable(),
            _ => false,
        };
        let active_stack_executable = match &active_stack_translation {
            Ok(Some(translation)) => translation.permissions().is_executable(),
            _ => false,
        };
        let active_stack_user = match &active_stack_translation {
            Ok(Some(translation)) => translation.permissions().is_user_accessible(),
            _ => false,
        };

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-STACK] rsp=");
        arch::x86_64::serial::write_hex_u64(post_resume_rsp);
        arch::x86_64::serial::write_str(" candidate_status=");
        match &candidate_stack_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" active_status=");
        match &active_stack_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" stack_start=");
        arch::x86_64::serial::write_hex_u64(stack_range_after_resume.start());
        arch::x86_64::serial::write_str(" stack_end=");
        arch::x86_64::serial::write_hex_u64(stack_range_after_resume.end());
        arch::x86_64::serial::write_str(" in_range=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_in_range as u64);
        arch::x86_64::serial::write_str(" candidate_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_candidate_present as u64);
        arch::x86_64::serial::write_str(" active_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_active_present as u64);
        arch::x86_64::serial::write_str(" candidate_pa=");
        arch::x86_64::serial::write_hex_u64(candidate_stack_physical_address);
        arch::x86_64::serial::write_str(" active_pa=");
        arch::x86_64::serial::write_hex_u64(active_stack_physical_address);
        arch::x86_64::serial::write_str(" physical_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_physical_match as u64);
        arch::x86_64::serial::write_str(" candidate_page_bytes=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_page_size);
        arch::x86_64::serial::write_str(" active_page_bytes=");
        arch::x86_64::serial::write_dec_u64(active_stack_page_size);
        arch::x86_64::serial::write_str(" candidate_writable=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_writable as u64);
        arch::x86_64::serial::write_str(" candidate_executable=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_executable as u64);
        arch::x86_64::serial::write_str(" candidate_user=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_user as u64);
        arch::x86_64::serial::write_str(" active_writable=");
        arch::x86_64::serial::write_dec_u64(active_stack_writable as u64);
        arch::x86_64::serial::write_str(" active_executable=");
        arch::x86_64::serial::write_dec_u64(active_stack_executable as u64);
        arch::x86_64::serial::write_str(" active_user=");
        arch::x86_64::serial::write_dec_u64(active_stack_user as u64);
        arch::x86_64::serial::write_str(" candidate_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(
            post_resume_stack_candidate_permissions_verified as u64,
        );
        arch::x86_64::serial::write_str(" active_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_active_permissions_verified as u64);
        arch::x86_64::serial::write_str(" verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_translation_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let post_resume_pmm_never_issued = post_resume_pmm_accounting.never_issued_frames();
        arch::x86_64::serial::write_str("[CR3-POST-RESUME-PMM] consistent=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_consistent as u64);
        arch::x86_64::serial::write_str(" allocated=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.allocated_frames());
        arch::x86_64::serial::write_str(" expected_allocated=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" total=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.total_frames());
        arch::x86_64::serial::write_str(" expected_total=");
        arch::x86_64::serial::write_dec_u64(handoff_summary.frame_count());
        arch::x86_64::serial::write_str(" issued=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.issued_frames());
        arch::x86_64::serial::write_str(" reusable=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.reusable_frames() as u64);
        arch::x86_64::serial::write_str(" never_issued_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_never_issued.is_some() as u64);
        arch::x86_64::serial::write_str(" never_issued=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_never_issued.unwrap_or(0));
        arch::x86_64::serial::write_str(" allocated_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_allocated_matches as u64);
        arch::x86_64::serial::write_str(" total_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_total_matches as u64);
        arch::x86_64::serial::write_str(" claims_clear=");
        arch::x86_64::serial::write_dec_u64(post_resume_claims_clear as u64);
        arch::x86_64::serial::write_str(" interrupts_disabled=");
        arch::x86_64::serial::write_dec_u64(post_resume_interrupts_disabled as u64);
        arch::x86_64::serial::write_str(" verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let mut post_resume_failure_mask = 0u64;
        if !post_resume_root_verified {
            post_resume_failure_mask |= 1 << 0;
        }
        if !post_resume_workspace_verified {
            post_resume_failure_mask |= 1 << 1;
        }
        if !post_resume_kernel_translation_verified {
            post_resume_failure_mask |= 1 << 2;
        }
        if !post_resume_stack_in_range {
            post_resume_failure_mask |= 1 << 3;
        }
        if !post_resume_stack_translation_verified {
            post_resume_failure_mask |= 1 << 4;
        }
        if !post_resume_pmm_consistent {
            post_resume_failure_mask |= 1 << 5;
        }
        if !post_resume_pmm_allocated_matches {
            post_resume_failure_mask |= 1 << 6;
        }
        if !post_resume_pmm_total_matches {
            post_resume_failure_mask |= 1 << 7;
        }
        if !post_resume_claims_clear {
            post_resume_failure_mask |= 1 << 8;
        }
        if !post_resume_interrupts_disabled {
            post_resume_failure_mask |= 1 << 9;
        }

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-CHECKS] root=");
        arch::x86_64::serial::write_dec_u64(post_resume_root_verified as u64);
        arch::x86_64::serial::write_str(" workspace=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_verified as u64);
        arch::x86_64::serial::write_str(" kernel_translation=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_translation_verified as u64);
        arch::x86_64::serial::write_str(" stack_in_range=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_in_range as u64);
        arch::x86_64::serial::write_str(" stack_translation=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_translation_verified as u64);
        arch::x86_64::serial::write_str(" pmm=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_verified as u64);
        arch::x86_64::serial::write_str(" failure_mask=");
        arch::x86_64::serial::write_hex_u64(post_resume_failure_mask);
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_DIAGNOSTICS_EMITTED\r\n");

        if !post_resume_root_verified
            || !post_resume_workspace_verified
            || !post_resume_kernel_translation_verified
            || !post_resume_stack_translation_verified
            || !post_resume_pmm_verified
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Post-IRETQ candidate page-table retention audit failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str("[PMM-CR3-POST-RESUME] consistent=1 allocated=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.allocated_frames());
        arch::x86_64::serial::write_str(" candidate_frames=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" candidate_used=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.used_table_frames() as u64);
        arch::x86_64::serial::write_str(" candidate_available=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.available_table_frames() as u64);
        arch::x86_64::serial::write_str(" workspace_slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_slots as u64);
        arch::x86_64::serial::write_str(" active_slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_slots as u64);
        arch::x86_64::serial::write_str(" unique_frames=1 root_slot_verified=1 mappings=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.mapping_count() as u64);
        arch::x86_64::serial::write_str(" candidate_root=");
        arch::x86_64::serial::write_hex_u64(candidate_root_physical_address);
        arch::x86_64::serial::write_str(" active_root=");
        arch::x86_64::serial::write_hex_u64(
            post_resume_paging_state.active_root_physical_address(),
        );
        arch::x86_64::serial::write_str(
            " root_verified=1 kernel_translation_verified=1 stack_translation_verified=1 claims_clear=1 interrupts_disabled=1 quiescence=deferred status=verified\r\n",
        );
        arch::x86_64::serial::write_str(
            "[TRANSITION-ROLLBACK-RESUME] exception_returned=1 old_root_active=1 ",
        );
        arch::x86_64::serial::write_str(
            "interrupts_disabled=1 candidate_frames_retained=1 status=verified\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED\r\n");
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        crate::boot::diagnostics::report_pmm_runtime_telemetry(
            &super::ZYROS_PHYSICAL_MEMORY_DOMAIN_OWNER,
            "boot_domain",
        );
        report_bootstrap_stack_checkpoint(
            "post_cr3_rollback",
            bootstrap_stack.start(),
            bootstrap_stack.end(),
        );
    }
}
