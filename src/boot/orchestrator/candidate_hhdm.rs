// SPDX-License-Identifier: MIT OR Apache-2.0
//! Populate and admit the detached candidate HHDM.
//!
//! This phase builds the allocatable HHDM in the detached root, exercises the
//! 2 MiB leaf lifecycle, proves Buddy-plan coverage against the active and
//! candidate HHDM, and verifies every candidate page-table workspace frame.
//! It does not activate the candidate root, commit Buddy ownership, or touch
//! CR3/TLB state.

use crate::arch::x86_64::{
    debugcon::write_str as debugcon_write_str,
    kernel_address_space::{self, CandidateTableAuditReport, KernelAddressSpaceAuditReport},
    paging_build::DetachedPageTable,
    paging_inspect::PageTableInspector,
    serial,
};
use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;
use crate::memory::{
    self, FrameSize, MemoryRegion, MemoryRegionSource, MemoryReservationSource,
    MemoryZonePlanSummary,
};

/// Validated inputs for detached HHDM construction and admission.
pub(super) struct CandidateHhdmInputs<'a, 'active_view, 'candidate_view, 'slots, 'allocator> {
    pub(super) active_page_table: &'a PageTableInspector<'active_view>,
    pub(super) candidate_page_table: &'a mut DetachedPageTable<'candidate_view, 'slots, 'allocator>,
    pub(super) allocatable_regions: &'a [MemoryRegion],
    pub(super) buddy_memory_regions: &'a dyn MemoryRegionSource,
    pub(super) reservations: Option<&'a dyn MemoryReservationSource>,
    pub(super) frame_size: FrameSize,
    pub(super) expected_buddy_summary: MemoryZonePlanSummary,
    pub(super) hhdm_offset: u64,
    pub(super) bootstrap_stack_start: u64,
    pub(super) bootstrap_stack_end: u64,
}

/// Reports retained by later read-only activation-readiness checks.
pub(super) struct CandidateHhdmEvidence {
    pub(super) direct_map_audit_report: KernelAddressSpaceAuditReport,
    pub(super) candidate_table_audit: CandidateTableAuditReport,
}

/// Populate and audit the candidate HHDM without activating its root.
///
/// The sequence and diagnostics intentionally match the former orchestrator
/// block: HHDM population, 2 MiB lifecycle, Buddy admission, then candidate
/// table-frame reachability. Stack checkpoints remain at the original
/// post-population and post-admission boundaries.
#[inline(never)]
pub(super) fn prepare(inputs: CandidateHhdmInputs<'_, '_, '_, '_, '_>) -> CandidateHhdmEvidence {
    let CandidateHhdmInputs {
        active_page_table,
        candidate_page_table,
        allocatable_regions,
        buddy_memory_regions,
        reservations,
        frame_size,
        expected_buddy_summary,
        hhdm_offset,
        bootstrap_stack_start,
        bootstrap_stack_end,
    } = inputs;

    // SAFETY: the active root and source memory map remain stable throughout
    // this phase. The preceding machine-inventory and HHDM alias audits
    // established that the included allocatable ranges are ordinary RAM and
    // are mapped supervisor-only and writable by the active root. The
    // candidate owns a distinct, detached root; the callee rechecks root
    // identity, paging geometry and HHDM alignment before publishing entries.
    let direct_map_build_report = match unsafe {
        kernel_address_space::populate_allocatable_hhdm(
            active_page_table,
            candidate_page_table,
            allocatable_regions,
            hhdm_offset,
        )
    } {
        Ok(report) => report,
        Err(error) => {
            serial::write_str(
                "[FAIL] Complete allocatable HHDM construction: ",
            );
            serial::write_str(error.as_str());
            serial::write_str("\r\n");
            debugcon_write_str(
                "[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n",
            );
            crate::arch::x86_64::halt_forever();
        }
    };
    serial::write_str(
        "[ OK ] Complete allocatable HHDM ranges mapped into detached root\r\n",
    );
    serial::write_str("[HHDM-CANDIDATE] regions=");
    serial::write_dec_u64(direct_map_build_report.allocatable_regions());
    serial::write_str(" bytes=");
    serial::write_dec_u64(direct_map_build_report.bytes_mapped());
    serial::write_str(" 2m_mappings=");
    serial::write_dec_u64(direct_map_build_report.two_mib_mappings());
    serial::write_str(" 4k_mappings=");
    serial::write_dec_u64(direct_map_build_report.four_kib_mappings());
    serial::write_str(" reused_pages=");
    serial::write_dec_u64(direct_map_build_report.reused_pages());
    serial::write_str("\r\n");
    debugcon_write_str(
        "[DEBUG] ZYROS_COMPLETE_HHDM_POPULATION_PASSED\r\n",
    );
    report_bootstrap_stack_checkpoint(
        "post_candidate_mapping_build",
        bootstrap_stack_start,
        bootstrap_stack_end,
    );

    if let Err(error) = kernel_address_space::verify_2m_mapping_lifecycle(
        active_page_table,
        candidate_page_table,
        direct_map_build_report,
    ) {
        serial::write_str(
            "[FAIL] Detached 2 MiB page mapping lifecycle: ",
        );
        serial::write_str(error.as_str());
        serial::write_str("\r\n");
        debugcon_write_str(
            "[DEBUG] ZYROS_2M_PAGE_LIFECYCLE_FAILED\r\n",
        );
        crate::arch::x86_64::halt_forever();
    }
    serial::write_str(
        "[ OK ] Detached 2 MiB page mapping unmap/remap lifecycle passed\r\n",
    );
    debugcon_write_str(
        "[DEBUG] ZYROS_2M_PAGE_LIFECYCLE_PASSED\r\n",
    );

    let buddy_hhdm_admission = match kernel_address_space::audit_buddy_hhdm_admission(
        active_page_table,
        candidate_page_table,
        buddy_memory_regions,
        reservations,
        frame_size,
        18,
        memory::MemoryZoneClassPolicy::new(
            memory::BuddyZoneClass::new(1),
            memory::BuddyZoneClass::new(2),
        ),
        expected_buddy_summary,
        hhdm_offset,
    ) {
        Ok(report) => report,
        Err(error) => {
            serial::write_str(
                "[FAIL] Buddy HHDM admission audit: ",
            );
            serial::write_str(error.as_str());
            serial::write_str("\r\n");
            debugcon_write_str(
                "[DEBUG] ZYROS_BUDDY_HHDM_ADMISSION_FAILED\r\n",
            );
            crate::arch::x86_64::halt_forever();
        }
    };
    let direct_map_audit_report = buddy_hhdm_admission.hhdm_audit();
    serial::write_str(
        "[ OK ] Complete allocatable HHDM coverage and RW/NX/supervisor permissions audited\r\n",
    );
    serial::write_str("[HHDM-AUDIT] regions=");
    serial::write_dec_u64(direct_map_audit_report.allocatable_regions());
    serial::write_str(" pages=");
    serial::write_dec_u64(direct_map_audit_report.pages_checked());
    serial::write_str(" bytes=");
    serial::write_dec_u64(direct_map_audit_report.bytes_checked());
    serial::write_str("\r\n");
    debugcon_write_str(
        "[DEBUG] ZYROS_COMPLETE_HHDM_AUDIT_PASSED\r\n",
    );
    serial::write_str(
        "[ OK ] Buddy zone inventory admitted by complete active/candidate HHDM audit\r\n",
    );
    serial::write_str("[BUDDY-HHDM] zones=");
    serial::write_dec_u64(buddy_hhdm_admission.zone_count() as u64);
    serial::write_str(" planned_frames=");
    serial::write_dec_u64(buddy_hhdm_admission.planned_frames());
    serial::write_str(" frame_size=");
    serial::write_dec_u64(buddy_hhdm_admission.frame_size_bytes());
    serial::write_str(" mapped_pages=");
    serial::write_dec_u64(direct_map_audit_report.pages_checked());
    serial::write_str("\r\n");
    debugcon_write_str(
        "[DEBUG] ZYROS_BUDDY_HHDM_ADMISSION_PASSED\r\n",
    );
    report_bootstrap_stack_checkpoint(
        "post_hhdm_admission",
        bootstrap_stack_start,
        bootstrap_stack_end,
    );

    let candidate_table_audit = match kernel_address_space::audit_candidate_table_frames(
        candidate_page_table,
        hhdm_offset,
    ) {
        Ok(report) => report,
        Err(error) => {
            serial::write_str(
                "[FAIL] Candidate page-table HHDM reachability: ",
            );
            serial::write_str(error.as_str());
            serial::write_str("\r\n");
            debugcon_write_str(
                "[DEBUG] ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_FAILED\r\n",
            );
            crate::arch::x86_64::halt_forever();
        }
    };
    serial::write_str(
        "[ OK ] Candidate page-table workspace is reachable through candidate HHDM\r\n",
    );
    serial::write_str("[TABLE-HHDM] workspace_frames=");
    serial::write_dec_u64(candidate_table_audit.workspace_frames());
    serial::write_str(" active_frames=");
    serial::write_dec_u64(candidate_table_audit.active_frames());
    serial::write_str("\r\n");
    debugcon_write_str(
        "[DEBUG] ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_PASSED\r\n",
    );

    CandidateHhdmEvidence {
        direct_map_audit_report,
        candidate_table_audit,
    }
}
