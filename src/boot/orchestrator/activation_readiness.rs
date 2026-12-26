// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only activation-readiness evaluation for the detached candidate root.
//!
//! This phase gathers fresh CPU, Stack, descriptor, exception/IST, HHDM,
//! candidate-table and allocator-dependency evidence, then evaluates the
//! existing NO-GO policy. It never writes CR3, invalidates TLBs, or activates
//! the candidate root.

use crate::arch::x86_64::{
    activation::{
        self, CriticalMapping, CriticalMappingRole, DescriptorTableRegister, PagingCpuState,
    },
    activation_readiness::{
        self as readiness, ActivationReadinessContext, ActivationReadinessEvidence,
        ActivationReadinessReport,
    },
    exceptions,
    kernel_address_space::{CandidateTableAuditReport, KernelAddressSpaceAuditReport},
    paging_build::DetachedPageTable,
    paging_inspect::{PageTableFrameRecord, PageTableInspector},
    serial,
};
use crate::boot::activation::{candidate_hhdm_frame_is_safe, candidate_range_matches_active};

/// All previously validated inputs required for the read-only readiness audit.
pub(super) struct ActivationReadinessInputs<'a, 'active_view, 'candidate_view, 'slots, 'allocator> {
    pub(super) cpu_paging_state: PagingCpuState,
    pub(super) active_page_table: &'a PageTableInspector<'active_view>,
    pub(super) candidate_page_table: &'a mut DetachedPageTable<'candidate_view, 'slots, 'allocator>,
    pub(super) preflight_verified_mappings: usize,
    pub(super) critical_mappings: &'a [CriticalMapping],
    pub(super) current_rsp_before_reclaim: u64,
    pub(super) bootstrap_stack_start: u64,
    pub(super) bootstrap_stack_end: u64,
    pub(super) idtr: DescriptorTableRegister,
    pub(super) gdtr: DescriptorTableRegister,
    pub(super) cs_selector: u16,
    pub(super) ss_selector: u16,
    pub(super) tr_selector: u16,
    pub(super) ldtr_selector: u16,
    pub(super) task_state_segment_range: Option<(u64, u64)>,
    pub(super) limine_base_revision: u64,
    pub(super) direct_map_audit_report: KernelAddressSpaceAuditReport,
    pub(super) candidate_table_audit: CandidateTableAuditReport,
    pub(super) active_page_table_records: &'a [PageTableFrameRecord],
    pub(super) hhdm_offset: u64,
    pub(super) kernel_code_start: u64,
    pub(super) kernel_code_end: u64,
}

/// Evidence and measurements retained by the orchestrator for diagnostics.
#[derive(Clone, Copy)]
pub(crate) struct ActivationReadinessPhaseEvidence {
    pub(super) evidence: ActivationReadinessEvidence,
    pub(super) context: ActivationReadinessContext,
    pub(super) report: ActivationReadinessReport,
    pub(super) exception_gate_count: u64,
    pub(super) exception_handler_pages: u64,
    pub(super) ist_gate_count: u64,
    pub(super) rehearsal_rsp_after: u64,
    pub(super) stack_headroom_bytes: u64,
}

impl ActivationReadinessPhaseEvidence {
    pub(crate) fn probe_report(self) -> ActivationReadinessReport {
        self.report
    }
    pub(crate) fn is_expected_probe(self) -> bool {
        self.expected_no_go()
    }
    /// The current normal boot is expected to have exactly one blocker:
    /// the test-only rollback mechanism is not a production proof.
    pub(super) fn expected_no_go(self) -> bool {
        self.report.decision() == readiness::ActivationDecision::NoGo
            && self.report.blocker_count() == 1
            && self
                .report
                .has_blocker(readiness::ActivationBlocker::RollbackMechanismNotVerified)
    }
}

/// Evaluate the candidate address space without changing active CPU state.
///
/// The sequence intentionally preserves the former orchestrator order:
/// fresh CPU/descriptor capture, Stack and descriptor audits, exception/IST
/// audit, HHDM/candidate-frame reachability, dependency checks and pure
/// readiness evaluation.
#[inline(never)]
pub(super) fn prepare(
    inputs: ActivationReadinessInputs<'_, '_, '_, '_, '_>,
) -> ActivationReadinessPhaseEvidence {
    let ActivationReadinessInputs {
        cpu_paging_state,
        active_page_table,
        candidate_page_table,
        preflight_verified_mappings,
        critical_mappings,
        current_rsp_before_reclaim,
        bootstrap_stack_start,
        bootstrap_stack_end,
        idtr,
        gdtr,
        cs_selector,
        ss_selector,
        tr_selector,
        ldtr_selector,
        task_state_segment_range,
        limine_base_revision,
        direct_map_audit_report,
        candidate_table_audit,
        active_page_table_records,
        hhdm_offset,
        kernel_code_start,
        kernel_code_end,
    } = inputs;

    // Rehearse the proposed transition without executing MOV CR3. Capture all
    // architectural state again after the audits and prove that the rehearsal
    // itself left the current CPU and descriptor state unchanged.
    let rehearsal_cpu_after = unsafe { PagingCpuState::capture() };
    let rehearsal_rsp_after = unsafe { activation::read_current_stack_pointer() };
    let idtr_after = unsafe { activation::read_current_idtr() };
    let gdtr_after = unsafe { activation::read_current_gdtr() };
    let cs_after = unsafe { activation::read_current_cs_selector() };
    let ss_after = unsafe { activation::read_current_ss_selector() };
    let tr_after = unsafe { activation::read_current_tr_selector() };
    let ldtr_after = unsafe { activation::read_current_ldtr_selector() };

    let stack_in_range = current_rsp_before_reclaim >= bootstrap_stack_start
        && current_rsp_before_reclaim < bootstrap_stack_end
        && rehearsal_rsp_after >= bootstrap_stack_start
        && rehearsal_rsp_after < bootstrap_stack_end;
    const TRANSITION_STACK_HEADROOM: u64 = 2048;
    let stack_headroom = current_rsp_before_reclaim
        .checked_sub(bootstrap_stack_start)
        .map(|value| value >= TRANSITION_STACK_HEADROOM)
        .unwrap_or(false)
        && rehearsal_rsp_after
            .checked_sub(bootstrap_stack_start)
            .map(|value| value >= TRANSITION_STACK_HEADROOM)
            .unwrap_or(false);

    let transition_stack_mapped = candidate_range_matches_active(
        active_page_table,
        candidate_page_table,
        bootstrap_stack_start,
        bootstrap_stack_end - bootstrap_stack_start,
    ) && candidate_range_matches_active(
        active_page_table,
        candidate_page_table,
        rehearsal_rsp_after.saturating_sub(TRANSITION_STACK_HEADROOM),
        TRANSITION_STACK_HEADROOM,
    );

    let idt_range_preserved = candidate_range_matches_active(
        active_page_table,
        candidate_page_table,
        idtr.base(),
        idtr.limit() as u64 + 1,
    );
    let gdt_range_preserved = candidate_range_matches_active(
        active_page_table,
        candidate_page_table,
        gdtr.base(),
        gdtr.limit() as u64 + 1,
    );
    let descriptor_tables_preserved = idtr_after == idtr
        && gdtr_after == gdtr
        && cs_after == cs_selector
        && ss_after == ss_selector
        && tr_after == tr_selector
        && idt_range_preserved
        && gdt_range_preserved;

    let code_segment_audit = unsafe {
        activation::audit_kernel_code_segment_descriptor(active_page_table, gdtr, cs_selector)
    };
    let kernel_code_descriptor_valid = code_segment_audit.is_ok();
    if let Err(error) = code_segment_audit {
        serial::write_str("[READINESS] GDT code descriptor audit: ");
        serial::write_str(error.as_str());
        serial::write_str("\r\n");
    }

    let exception_path_report = match exceptions::audit_candidate_exception_path(
        candidate_page_table,
        idtr.base(),
        idtr.limit(),
        cs_selector,
        kernel_code_start,
        kernel_code_end,
    ) {
        Ok(report) => Some(report),
        Err(error) => {
            serial::write_str("[READINESS] exception path audit: ");
            serial::write_str(error.as_str());
            serial::write_str("\r\n");
            None
        }
    };
    let exception_path_complete = exception_path_report.is_some();
    let exception_gate_count = exception_path_report
        .map(|report| report.gate_count())
        .unwrap_or(0);
    let exception_handler_pages = exception_path_report
        .map(|report| report.distinct_handler_pages())
        .unwrap_or(0);
    let ist_gate_count = exception_path_report
        .map(|report| report.ist_gate_count())
        .unwrap_or(u64::MAX);

    let expected_ist_gate_count = if cfg!(feature = "qemu-ist-test") {
        2
    } else {
        1
    };
    let tss_ist_policy_supported = limine_base_revision
        >= crate::boot::MINIMUM_LIMINE_BASE_REVISION
        && task_state_segment_range.is_some()
        && ist_gate_count == expected_ist_gate_count
        && crate::arch::x86_64::descriptor_tables::active_contract_valid();
    let ldt_inactive = ldtr_selector == 0 && ldtr_after == 0;

    let hhdm_complete = direct_map_audit_report.pages_checked() > 0
        && direct_map_audit_report
            .pages_checked()
            .checked_mul(crate::arch::x86_64::BASE_PAGE_SIZE)
            == Some(direct_map_audit_report.bytes_checked());
    let candidate_table_frames_reachable = candidate_table_audit.workspace_frames()
        == candidate_page_table.table_frame_capacity() as u64
        && candidate_table_audit.active_frames() == candidate_page_table.used_table_frames() as u64;

    let candidate_root_physical = candidate_page_table.root_physical_address();
    let active_root_physical = cpu_paging_state.active_root_physical_address();
    let candidate_root_reachable =
        candidate_hhdm_frame_is_safe(candidate_page_table, hhdm_offset, candidate_root_physical);
    let mut active_page_table_hhdm_reachable = true;
    for record in active_page_table_records {
        if !candidate_hhdm_frame_is_safe(
            candidate_page_table,
            hhdm_offset,
            record.physical_address(),
        ) {
            active_page_table_hhdm_reachable = false;
            break;
        }
    }
    let rollback_root_reachable = active_page_table_hhdm_reachable
        && candidate_hhdm_frame_is_safe(candidate_page_table, hhdm_offset, active_root_physical);

    let has_role = |role: CriticalMappingRole| {
        critical_mappings
            .iter()
            .any(|mapping| mapping.role() == role)
    };
    let allocator_dependencies_preserved = has_role(CriticalMappingRole::KernelWritableData)
        && has_role(CriticalMappingRole::KernelStack)
        && preflight_verified_mappings == critical_mappings.len();

    // No AP startup, scheduler, or cross-CPU TLB protocol exists in this
    // milestone. The current QEMU boot is therefore a single-BSP environment.
    let evidence = ActivationReadinessEvidence {
        cpu_state_unchanged: rehearsal_cpu_after == cpu_paging_state,
        interrupts_disabled: !activation::interrupts_enabled(),
        stack_in_bootstrap_range: stack_in_range,
        stack_headroom_sufficient: stack_headroom,
        transition_stack_mapped,
        descriptor_tables_preserved,
        kernel_code_descriptor_valid,
        exception_path_complete,
        tss_ist_policy_supported,
        ldt_inactive,
        allocatable_hhdm_complete: hhdm_complete,
        candidate_table_frames_reachable,
        candidate_root_reachable,
        rollback_root_reachable,
        allocator_dependencies_preserved,
        single_processor: true,
        // Deliberately false in the read-only boot path. The dedicated QEMU
        // transition test exercises the rollback path after this report.
        rollback_mechanism_verified: false,
    };
    let readiness_context = ActivationReadinessContext {
        active_root: active_root_physical,
        candidate_root: candidate_root_physical,
        raw_cr3: cpu_paging_state.raw_cr3(),
        physical_address_bits: cpu_paging_state.physical_address_bits(),
        active_paging_levels: cpu_paging_state.paging_levels(),
        candidate_paging_levels: candidate_page_table.levels(),
        pcid_enabled: cpu_paging_state.pcid_enabled(),
        pcid_supported: activation::pcid_supported(),
        invpcid_supported: activation::invpcid_supported(),
        global_pages_enabled: cpu_paging_state.global_pages_enabled(),
    };
    let report = readiness::evaluate(readiness_context, evidence);

    ActivationReadinessPhaseEvidence {
        evidence,
        context: readiness_context,
        report,
        exception_gate_count,
        exception_handler_pages,
        ist_gate_count,
        rehearsal_rsp_after,
        stack_headroom_bytes: rehearsal_rsp_after.saturating_sub(bootstrap_stack_start),
    }
}
