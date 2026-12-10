// SPDX-License-Identifier: MIT OR Apache-2.0
//! Typed reservation-coverage and bootloader-reclaim readiness evidence.
//!
//! This phase only audits existing boot state. Reservation construction,
//! memory-map ownership, page-table mutation and allocator transitions remain
//! owned by their existing phases.

use crate::arch::x86_64::{
    kernel_image::KernelImageSegment,
    memory_inventory::{
        self, DirectMapAuditReport, MemoryInventoryError, PageTableOwnershipReport,
        ReservationAuditReport,
    },
    paging_inspect::{PageTableFrameRecord, PageTableInspector},
};
use crate::boot::BootInfoSnapshot;
use crate::memory::{BootloaderReclaimEvidence, MemoryReservationRegistry};

/// Validated summary of the already-constructed physical reservation ledger.
pub(super) struct ReservationCoverageEvidence {
    report: ReservationAuditReport,
}

impl ReservationCoverageEvidence {
    pub(super) const fn report(&self) -> ReservationAuditReport {
        self.report
    }
}

/// Audit reservation coverage without changing the caller-owned ledger.
#[inline(never)]
pub(super) fn audit_coverage(
    boot_info: &BootInfoSnapshot,
    reservations: &MemoryReservationRegistry<'_>,
) -> Result<ReservationCoverageEvidence, MemoryInventoryError> {
    let report = memory_inventory::audit_reservation_coverage(boot_info, reservations)?;
    Ok(ReservationCoverageEvidence { report })
}

/// Complete, explicit inputs for the one-shot bootloader-reclaim readiness audit.
pub(super) struct ReclaimReadinessInputs<'a, 'inspector, 'registry> {
    pub(super) inspector: &'a PageTableInspector<'inspector>,
    pub(super) page_table_frames: &'a [PageTableFrameRecord],
    pub(super) page_table_report: PageTableOwnershipReport,
    pub(super) direct_map_report: DirectMapAuditReport,
    pub(super) reservations: &'a MemoryReservationRegistry<'registry>,
    pub(super) hhdm_offset: u64,
    pub(super) idtr_base: u64,
    pub(super) idtr_limit: u16,
    pub(super) gdtr_base: u64,
    pub(super) gdtr_limit: u16,
    pub(super) task_state_segment: Option<(u64, u64)>,
    pub(super) ldtr_selector: u16,
    pub(super) interrupts_enabled: bool,
    pub(super) bootstrap_stack: KernelImageSegment,
    pub(super) current_rsp: u64,
}

/// The consumed snapshot and evidence returned by the successful readiness audit.
pub(super) struct ReclaimReadinessEvidence {
    pub(super) boot_info: BootInfoSnapshot,
    pub(super) reclaim: BootloaderReclaimEvidence,
}

/// Consume and return the unique boot snapshot around the fail-closed readiness audit.
///
/// The helper is intentionally non-inlined so the orchestrator does not absorb
/// the audit's local frame. It does not reclaim memory or mutate reservations.
#[inline(never)]
pub(super) fn audit_reclaim_readiness(
    boot_info: BootInfoSnapshot,
    inputs: ReclaimReadinessInputs<'_, '_, '_>,
) -> Result<ReclaimReadinessEvidence, MemoryInventoryError> {
    let (boot_info, reclaim) = memory_inventory::audit_bootloader_reclaim_readiness(
        inputs.inspector,
        boot_info,
        inputs.page_table_frames,
        inputs.page_table_report,
        inputs.direct_map_report,
        inputs.reservations,
        inputs.hhdm_offset,
        inputs.idtr_base,
        inputs.idtr_limit,
        inputs.gdtr_base,
        inputs.gdtr_limit,
        inputs.task_state_segment,
        inputs.ldtr_selector,
        inputs.interrupts_enabled,
        inputs.bootstrap_stack,
        inputs.current_rsp,
    )?;

    Ok(ReclaimReadinessEvidence { boot_info, reclaim })
}
