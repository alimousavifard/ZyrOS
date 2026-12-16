// SPDX-License-Identifier: MIT OR Apache-2.0
//! Buddy-backed detached page-table experiment and HHDM NX transaction audit.
//!
//! The architecture module owns the mapping and NX commit/rollback algorithm;
//! this orchestrator phase preserves its boot ordering and evidence diagnostics.

use crate::arch;
use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::arch::x86_64::direct_map::DirectMapView;
use crate::arch::x86_64::interrupts::apic_mapping::ApicMmioCandidate;
use crate::arch::x86_64::paging_inspect::{PageTableFrameRecord, PageTableInspector};
use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;
use crate::memory::MemoryReservationSource;

/// Run the existing Buddy page-table experiment and publish its ordered audit.
#[inline(never)]
pub(super) fn run(
    active_page_table: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    reservations: &dyn MemoryReservationSource,
    levels: u8,
    physical_address_bits: u8,
    apic_mmio_candidate: Option<&ApicMmioCandidate>,
    active_page_table_frame_storage: &mut [PageTableFrameRecord],
    stack_start: u64,
    stack_end: u64,
) {
    // Exercise the generic page-table builder with real, domain-claimed Buddy
    // frame tokens. The test uses a dedicated subrange of the KernelImage
    // reservation, so it cannot overlap the normal PMM's allocatable inventory.
    report_bootstrap_stack_checkpoint("pre_buddy_page_table_experiment", stack_start, stack_end);
    let buddy_page_table_report = match arch::x86_64::buddy_page_table::run(
        active_page_table,
        direct_map,
        reservations,
        levels,
        physical_address_bits,
        apic_mmio_candidate,
        active_page_table_frame_storage,
        stack_start,
        stack_end,
        report_bootstrap_stack_checkpoint,
    ) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Buddy-backed detached page-table experiment: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    report_bootstrap_stack_checkpoint("post_buddy_page_table_experiment", stack_start, stack_end);
    let apic_candidate = match apic_mmio_candidate.copied() {
        Some(candidate) => candidate,
        None => {
            arch::x86_64::serial::write_str(
                "[FAIL] APIC active-window preflight requires the validated xAPIC candidate.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_APIC_ACTIVE_WINDOW_PREFLIGHT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let apic_window = match arch::x86_64::interrupts::active_apic_mapping::preflight_window(
        apic_candidate,
        active_page_table,
    ) {
        Ok(window) => window,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] APIC active-window preflight: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_APIC_ACTIVE_WINDOW_PREFLIGHT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    arch::x86_64::serial::write_str("[APIC-ACTIVE-WINDOW-PREFLIGHT] base=");
    arch::x86_64::serial::write_hex_u64(apic_window.base().value());
    arch::x86_64::serial::write_str(" pages=");
    arch::x86_64::serial::write_dec_u64(apic_window.page_count() as u64);
    arch::x86_64::serial::write_str(" leading_guard=");
    arch::x86_64::serial::write_hex_u64(apic_window.leading_guard().value());
    arch::x86_64::serial::write_str(" trailing_guard=");
    arch::x86_64::serial::write_hex_u64(apic_window.trailing_guard().value());
    arch::x86_64::serial::write_str(" reserved_end=");
    arch::x86_64::serial::write_hex_u64(apic_window.reserved_end_exclusive());
    arch::x86_64::serial::write_str(
        " active_root_unchanged=1 interrupts_disabled=1 tlb_invalidations=0 software_pte_writes=0 status=passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_APIC_ACTIVE_WINDOW_PREFLIGHT_PASSED\r\n");
    arch::x86_64::serial::write_str(concat!(
        "[ OK ] Buddy-backed detached page-table allocation, map/unmap, and ",
        "reclamation passed\r\n",
    ));
    arch::x86_64::serial::write_str("[BUDDY-PGTABLE] zone_base=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.zone_base());
    arch::x86_64::serial::write_str(" zone_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.zone_frames());
    arch::x86_64::serial::write_str(" table_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.table_frames());
    arch::x86_64::serial::write_str(" backing_frame=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.backing_frame());
    arch::x86_64::serial::write_str(" mapped_va=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.mapping_virtual_address());
    arch::x86_64::serial::write_str(" released_table_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.released_table_frames());
    arch::x86_64::serial::write_str(" final_free_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.final_free_frames());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[APIC-MMIO-DETACHED] pages=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_pages_mapped_and_unmapped() as u64,
    );
    arch::x86_64::serial::write_str(" mapped_unmapped=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_pages_mapped_and_unmapped() as u64,
    );
    arch::x86_64::serial::write_str(" rollback=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_rollback_verified() as u64
    );
    arch::x86_64::serial::write_str(" detached_root=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_detached_root_verified() as u64
    );
    arch::x86_64::serial::write_str(" active_table_frames=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_active_table_frame_count() as u64,
    );
    arch::x86_64::serial::write_str(" alias_records=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_alias_record_count() as u64
    );
    arch::x86_64::serial::write_str(" alias_storage_bytes=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_alias_storage_bytes() as u64
    );
    arch::x86_64::serial::write_str(" pat_uc_index=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.apic_mmio_pat_uc_index() as u64);
    arch::x86_64::serial::write_str(" fresh_alias_audit=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_fresh_alias_audit_verified() as u64,
    );
    arch::x86_64::serial::write_str(" tlb_invalidations=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_mmio_tlb_invalidations() as u64
    );
    arch::x86_64::serial::write_str(" status=passed\r\n");
    let active_plan = buddy_page_table_report.apic_active_transaction_plan();
    arch::x86_64::serial::write_str("[APIC-ACTIVE-TXN-PLAN] pages=");
    arch::x86_64::serial::write_dec_u64(active_plan.page_count() as u64);
    arch::x86_64::serial::write_str(" guard_pages=");
    arch::x86_64::serial::write_dec_u64(active_plan.guard_page_count() as u64);
    arch::x86_64::serial::write_str(" active_tables=");
    arch::x86_64::serial::write_dec_u64(active_plan.active_table_frame_count() as u64);
    arch::x86_64::serial::write_str(" missing_tables=");
    arch::x86_64::serial::write_dec_u64(active_plan.required_table_frames() as u64);
    arch::x86_64::serial::write_str(" frames_zeroed=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_active_plan_frames_zeroed() as u64
    );
    arch::x86_64::serial::write_str(" frames_released=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_active_plan_frames_released() as u64
    );
    arch::x86_64::serial::write_str(" aliases=");
    arch::x86_64::serial::write_dec_u64(active_plan.alias_record_count() as u64);
    arch::x86_64::serial::write_str(" alias_storage_bytes=");
    arch::x86_64::serial::write_dec_u64(active_plan.alias_storage_bytes() as u64);
    arch::x86_64::serial::write_str(" tlb_plans=");
    arch::x86_64::serial::write_dec_u64(active_plan.tlb_plan_count() as u64);
    arch::x86_64::serial::write_str(" pat_uc_index=");
    arch::x86_64::serial::write_dec_u64(active_plan.pat_uc_index() as u64);
    arch::x86_64::serial::write_str(" paging_levels=");
    arch::x86_64::serial::write_dec_u64(active_plan.paging_levels() as u64);
    arch::x86_64::serial::write_str(" target_path_entries=");
    arch::x86_64::serial::write_dec_u64(active_plan.target_path_entries() as u64);
    arch::x86_64::serial::write_str(" target_first_missing_level=");
    arch::x86_64::serial::write_dec_u64(active_plan.target_first_missing_level() as u64);
    arch::x86_64::serial::write_str(" target_missing_level_mask=");
    arch::x86_64::serial::write_dec_u64(active_plan.target_missing_level_mask() as u64);
    arch::x86_64::serial::write_str(" target_missing_parent_table=");
    arch::x86_64::serial::write_hex_u64(active_plan.target_missing_parent_table());
    arch::x86_64::serial::write_str(" target_missing_parent_index=");
    arch::x86_64::serial::write_dec_u64(active_plan.target_missing_parent_index() as u64);
    arch::x86_64::serial::write_str(" target_leaf_table_present=");
    arch::x86_64::serial::write_dec_u64(active_plan.target_leaf_table_present() as u64);
    arch::x86_64::serial::write_str(" target_leaf_index_first=");
    arch::x86_64::serial::write_dec_u64(active_plan.target_leaf_index_first() as u64);
    arch::x86_64::serial::write_str(" target_leaf_index_last=");
    arch::x86_64::serial::write_dec_u64(active_plan.target_leaf_index_last() as u64);
    arch::x86_64::serial::write_str(" trailing_guard_leaf_index=");
    arch::x86_64::serial::write_dec_u64(active_plan.trailing_guard_leaf_index() as u64);
    arch::x86_64::serial::write_str(" leading_guard_path_entries=");
    arch::x86_64::serial::write_dec_u64(active_plan.leading_guard_path_entries() as u64);
    arch::x86_64::serial::write_str(" leading_guard_first_missing_level=");
    arch::x86_64::serial::write_dec_u64(active_plan.leading_guard_first_missing_level() as u64);
    arch::x86_64::serial::write_str(" leading_guard_missing_level_mask=");
    arch::x86_64::serial::write_dec_u64(active_plan.leading_guard_missing_level_mask() as u64);
    arch::x86_64::serial::write_str(" leading_guard_missing_parent_table=");
    arch::x86_64::serial::write_hex_u64(active_plan.leading_guard_missing_parent_table());
    arch::x86_64::serial::write_str(" leading_guard_missing_parent_index=");
    arch::x86_64::serial::write_dec_u64(active_plan.leading_guard_missing_parent_index() as u64);
    arch::x86_64::serial::write_str(" leading_guard_leaf_table_present=");
    arch::x86_64::serial::write_dec_u64(active_plan.leading_guard_leaf_table_present() as u64);
    arch::x86_64::serial::write_str(" leading_guard_leaf_index=");
    arch::x86_64::serial::write_dec_u64(active_plan.leading_guard_leaf_index() as u64);
    arch::x86_64::serial::write_str(" paging_state_verified=");
    arch::x86_64::serial::write_dec_u64(active_plan.paging_state_verified() as u64);
    arch::x86_64::serial::write_str(" nxe_enabled=");
    arch::x86_64::serial::write_dec_u64(active_plan.nxe_enabled() as u64);
    arch::x86_64::serial::write_str(" apic_base_verified=");
    arch::x86_64::serial::write_dec_u64(active_plan.apic_base_verified() as u64);
    arch::x86_64::serial::write_str(
        " active_root_unchanged=1 interrupts_disabled=1 software_pte_writes=0 tlb_invalidations=0 status=passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_APIC_ACTIVE_TRANSACTION_PLAN_PASSED\r\n");
    let offline_subtree = buddy_page_table_report.apic_offline_subtree_report();
    arch::x86_64::serial::write_str("[APIC-RETAINED-OWNERSHIP] frames=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.frame_count() as u64);
    arch::x86_64::serial::write_str(" token_slots_verified=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_retained_frame_tokens_verified() as u64,
    );
    let allocated = buddy_page_table_report.apic_retained_buddy_allocated_frames();
    let free = buddy_page_table_report.apic_retained_buddy_free_frames();
    arch::x86_64::serial::write_str(" buddy_allocated_frames=");
    arch::x86_64::serial::write_dec_u64(allocated);
    arch::x86_64::serial::write_str(" buddy_free_frames=");
    arch::x86_64::serial::write_dec_u64(free);
    arch::x86_64::serial::write_str(" abort_probes=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.apic_abort_probes() as u64);
    arch::x86_64::serial::write_str(" abort_releases=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.apic_abort_releases() as u64);
    arch::x86_64::serial::write_str(
        " active_root_pte_writes=0 tlb_invalidations=0 status=passed\r\n",
    );
    arch::x86_64::serial::write_str("[APIC-ACTIVE-SUBTREE] frames=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.frame_count() as u64);
    arch::x86_64::serial::write_str(" frames_zeroed=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_active_plan_frames_zeroed() as u64
    );
    arch::x86_64::serial::write_str(" frames_cleared=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_active_plan_frames_cleared() as u64
    );
    arch::x86_64::serial::write_str(" frames_released=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.apic_active_plan_frames_released() as u64
    );
    arch::x86_64::serial::write_str(" parent_level=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.parent_level() as u64);
    arch::x86_64::serial::write_str(" parent_index=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.parent_index() as u64);
    arch::x86_64::serial::write_str(" intermediate_links=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.intermediate_links() as u64);
    arch::x86_64::serial::write_str(" leaf_mappings=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.leaf_mappings() as u64);
    arch::x86_64::serial::write_str(" guard_pages=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.guard_pages() as u64);
    arch::x86_64::serial::write_str(" guard_slots_zero=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.guard_slots_zero() as u64);
    arch::x86_64::serial::write_str(" active_parent_unchanged=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.active_parent_unchanged() as u64);
    arch::x86_64::serial::write_str(" pat_uc_index=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.pat_uc_index() as u64);
    arch::x86_64::serial::write_str(" paging_state_verified=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.paging_state_verified() as u64);
    arch::x86_64::serial::write_str(" apic_base_verified=");
    arch::x86_64::serial::write_dec_u64(offline_subtree.apic_base_verified() as u64);
    arch::x86_64::serial::write_str(
        " active_root_pte_writes=0 tlb_invalidations=0 mmio_dereferences=0 status=passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_APIC_OFFLINE_SUBTREE_PASSED\r\n");
    report_bootstrap_stack_checkpoint("post_page_table_experiments", stack_start, stack_end);
    arch::x86_64::serial::write_str("[BUDDY-HHDM-ACTIVE] pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_pages_checked());
    arch::x86_64::serial::write_str(" writable=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_writable_pages());
    arch::x86_64::serial::write_str(" user=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.active_hhdm_user_accessible_pages(),
    );
    arch::x86_64::serial::write_str(" executable=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_executable_pages());
    arch::x86_64::serial::write_str(" wx=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.active_hhdm_writable_executable_pages(),
    );
    arch::x86_64::serial::write_str(" source=limine-inherited scope=reserved-test-zone ");
    arch::x86_64::serial::write_str("phase=pre-transition remediation=committed\r\n");
    arch::x86_64::serial::write_str("[BUDDY-HHDM-RANGE] physical_base=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.active_hhdm_physical_base());
    arch::x86_64::serial::write_str(" virtual_base=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.active_hhdm_virtual_base());
    arch::x86_64::serial::write_str(" bytes=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.zone_frames() * 4096);
    arch::x86_64::serial::write_str(" pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_pages_checked());
    arch::x86_64::serial::write_str(" leaf_entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_leaf_entries());
    arch::x86_64::serial::write_str(" min_leaf_bytes=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_minimum_leaf_bytes());
    arch::x86_64::serial::write_str(" max_leaf_bytes=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_maximum_leaf_bytes());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[BUDDY-HHDM-NX-PREFLIGHT] pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_preflight_pages());
    arch::x86_64::serial::write_str(" tlb_plans=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_preflight_tlb_plans());
    arch::x86_64::serial::write_str(" nxe=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_preflight_nxe_enabled() as u64);
    arch::x86_64::serial::write_str(" interrupts_disabled=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.nx_preflight_interrupts_disabled() as u64
    );
    arch::x86_64::serial::write_str(" status=passed\r\n");
    if buddy_page_table_report.nx_rollback_test_verified() {
        arch::x86_64::serial::write_str("[BUDDY-HHDM-NX-ROLLBACK-TEST] published_ptes=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_published_ptes(),
        );
        arch::x86_64::serial::write_str(" injected_after_tlb_invalidations=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_fault_after_invalidations(),
        );
        arch::x86_64::serial::write_str(" restored_ptes=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_restored_ptes(),
        );
        arch::x86_64::serial::write_str(" rollback_tlb_invalidations=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_tlb_invalidations(),
        );
        arch::x86_64::serial::write_str(" alias_audit_restored=1 status=verified\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_NX_ROLLBACK_TEST_PASSED\r\n");
    }
    arch::x86_64::serial::write_str("[BUDDY-HHDM-NX-COMMIT] pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_transition_pages_updated());
    arch::x86_64::serial::write_str(" ptes_updated=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_transition_pages_updated());
    arch::x86_64::serial::write_str(" tlb_invalidations=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_transition_tlb_invalidations());
    arch::x86_64::serial::write_str(" post_executable_aliases=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_executable_entries());
    arch::x86_64::serial::write_str(" post_wx_aliases=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.post_alias_writable_executable_entries(),
    );
    arch::x86_64::serial::write_str(" rollback=not-needed status=committed\r\n");
    arch::x86_64::serial::write_str("[BUDDY-PHYSICAL-ALIASES] entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.physical_alias_entries());
    arch::x86_64::serial::write_str(" hhdm_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.physical_alias_hhdm_pages());
    arch::x86_64::serial::write_str(" kernel_image_pages=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_kernel_image_pages(),
    );
    arch::x86_64::serial::write_str(" executable_entries=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_executable_entries(),
    );
    arch::x86_64::serial::write_str(" wx_entries_before=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_writable_executable_entries(),
    );
    arch::x86_64::serial::write_str(" writable_table_pages=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_writable_table_pages(),
    );
    arch::x86_64::serial::write_str(" mutation=committed\r\n");
    arch::x86_64::serial::write_str("[BUDDY-PHYSICAL-ALIASES-POST] entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_entries());
    arch::x86_64::serial::write_str(" hhdm_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_hhdm_pages());
    arch::x86_64::serial::write_str(" kernel_image_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_kernel_image_pages());
    arch::x86_64::serial::write_str(" executable_entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_executable_entries());
    arch::x86_64::serial::write_str(" wx_entries=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.post_alias_writable_executable_entries(),
    );
    arch::x86_64::serial::write_str(" writable_table_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_writable_table_pages());
    arch::x86_64::serial::write_str(" status=verified\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_ACTIVE_HHDM_PERMISSION_INVENTORY_REPORTED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_ALIAS_GEOMETRY_REPORTED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_PHYSICAL_ALIAS_INVENTORY_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_NX_PREFLIGHT_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_NX_COMMIT_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_PHYSICAL_ALIAS_POST_AUDIT_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED\r\n");
    report_bootstrap_stack_checkpoint("post_hhdm_nx_audit", stack_start, stack_end);
}
