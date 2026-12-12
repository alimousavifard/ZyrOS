// SPDX-License-Identifier: MIT OR Apache-2.0
//! Typed evidence and validation for the final PMM-to-Buddy ownership boundary.
//!
//! This phase only audits existing allocator state and validates the exact
//! source-derived Buddy inventory. It does not transfer ownership, construct
//! allocators, mutate mappings, enable interrupts, or activate a page table.

use core::sync::atomic::{AtomicUsize, Ordering};

use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::{arch, memory};

/// Read-only evidence captured immediately before the final PMM handoff.
///
/// PMM-token quiescence is intentionally narrower than platform-wide memory
/// quiescence: it does not prove that mappings, aliases, DMA/device users, or
/// other CPU clients have stopped accessing the physical ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LatePmmQuiescenceAudit {
    pub(crate) accounting: memory::PhysicalFrameAccounting,
    pub(crate) expected_frames: u64,
    pub(crate) consistent: bool,
    pub(crate) quiescent: bool,
    pub(crate) allocated_frames: u64,
    pub(crate) total_frames: u64,
    pub(crate) issued_frames: u64,
    pub(crate) reusable_frames: usize,
    pub(crate) buddy_claims_clear: bool,
    pub(crate) interrupts_disabled: bool,
}

impl LatePmmQuiescenceAudit {
    /// Return the stable diagnostic bitset used by the existing boot report.
    ///
    /// Bit assignments are part of the CI diagnostic contract:
    /// 0=accounting, 1=quiescence, 2=outstanding tokens, 3=frame parity,
    /// 4=Buddy claims, 5=interrupt state.
    pub(crate) const fn failed_mask(self) -> u32 {
        ((!self.consistent) as u32) << 0
            | ((!self.quiescent) as u32) << 1
            | ((self.allocated_frames != 0) as u32) << 2
            | ((self.total_frames != self.expected_frames) as u32) << 3
            | ((!self.buddy_claims_clear) as u32) << 4
            | ((!self.interrupts_disabled) as u32) << 5
    }

    pub(crate) const fn is_valid(self) -> bool {
        self.failed_mask() == 0
    }
}

/// Capture the final PMM-token, claim-workspace and interrupt-state evidence.
///
/// This function is read-only. The caller remains responsible for the
/// independent platform-wide exclusion preconditions required by the later
/// unsafe PMM-to-domain transfer.
#[inline(never)]
pub(crate) fn audit_late_pmm_quiescence<S: memory::MemoryRegionSource>(
    allocator: &memory::PhysicalFrameAllocator<'_, S>,
    expected_frames: u64,
    claim_words: &[AtomicUsize],
) -> LatePmmQuiescenceAudit {
    let accounting = allocator.accounting_snapshot();
    let consistent = accounting.is_consistent();
    let quiescent = accounting.is_quiescent();
    let allocated_frames = accounting.allocated_frames();
    let total_frames = accounting.total_frames();
    let issued_frames = accounting.issued_frames();
    let reusable_frames = accounting.reusable_frames();
    let buddy_claims_clear = claim_words
        .iter()
        .all(|word| word.load(Ordering::Acquire) == 0);
    let interrupts_disabled = !crate::arch::x86_64::activation::interrupts_enabled();

    LatePmmQuiescenceAudit {
        accounting,
        expected_frames,
        consistent,
        quiescent,
        allocated_frames,
        total_frames,
        issued_frames,
        reusable_frames,
        buddy_claims_clear,
        interrupts_disabled,
    }
}

/// Emit the stable final PMM-quiescence diagnostics and fail closed on any
/// failed condition. The diagnostic order and marker strings are CI contracts.
#[inline(never)]
pub(crate) fn report_late_pmm_quiescence(
    audit: LatePmmQuiescenceAudit,
    candidate_table_capacity: usize,
    candidate_table_used: usize,
    candidate_table_available: usize,
) {
    let failed_mask = audit.failed_mask();

    arch::x86_64::serial::write_str("[PMM-LATE-CHECK] consistent=");
    arch::x86_64::serial::write_dec_u64(audit.consistent as u64);
    arch::x86_64::serial::write_str(" quiescent=");
    arch::x86_64::serial::write_dec_u64(audit.quiescent as u64);
    arch::x86_64::serial::write_str(" allocated=");
    arch::x86_64::serial::write_dec_u64(audit.allocated_frames);
    arch::x86_64::serial::write_str(" total=");
    arch::x86_64::serial::write_dec_u64(audit.total_frames);
    arch::x86_64::serial::write_str(" expected=");
    arch::x86_64::serial::write_dec_u64(audit.expected_frames);
    arch::x86_64::serial::write_str(" issued=");
    arch::x86_64::serial::write_dec_u64(audit.issued_frames);
    arch::x86_64::serial::write_str(" reusable=");
    arch::x86_64::serial::write_dec_u64(audit.reusable_frames as u64);
    arch::x86_64::serial::write_str(" claims_clear=");
    arch::x86_64::serial::write_dec_u64(audit.buddy_claims_clear as u64);
    arch::x86_64::serial::write_str(" interrupts_disabled=");
    arch::x86_64::serial::write_dec_u64(audit.interrupts_disabled as u64);
    arch::x86_64::serial::write_str(" candidate_table_capacity=");
    arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
    arch::x86_64::serial::write_str(" candidate_table_used=");
    arch::x86_64::serial::write_dec_u64(candidate_table_used as u64);
    arch::x86_64::serial::write_str(" candidate_table_available=");
    arch::x86_64::serial::write_dec_u64(candidate_table_available as u64);
    arch::x86_64::serial::write_str(" failed_mask=");
    arch::x86_64::serial::write_dec_u64(failed_mask as u64);
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_LATE_BOOT_PMM_QUIESCENCE_DIAGNOSTIC\r\n");

    if !audit.is_valid() {
        arch::x86_64::serial::write_str(
            "[FAIL] Late-boot PMM quiescence checkpoint failed; ownership handoff remains disabled.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_LATE_BOOT_PMM_QUIESCENCE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str(
        "[PMM-LATE-QUIESCENCE] consistent=1 quiescent=1 allocated=0 frames=",
    );
    arch::x86_64::serial::write_dec_u64(audit.total_frames);
    arch::x86_64::serial::write_str(" issued=");
    arch::x86_64::serial::write_dec_u64(audit.issued_frames);
    arch::x86_64::serial::write_str(" reusable=");
    arch::x86_64::serial::write_dec_u64(audit.reusable_frames as u64);
    arch::x86_64::serial::write_str(" claims_clear=1 interrupts_disabled=1\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] Final PMM token quiescence and Buddy claim cleanup verified after all PMM consumers\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_LATE_BOOT_PMM_QUIESCENCE_PASSED\r\n");
}

/// Check that the consumed PMM domain exactly matches the prior quiescence
/// evidence and the expected frame/reservation geometry.
#[inline(never)]
fn handoff_domain_matches<S: memory::MemoryRegionSource>(
    domain: &memory::PhysicalMemoryHandoffDomain<'_, S>,
    audit: LatePmmQuiescenceAudit,
    expected_frame_size: memory::FrameSize,
    expected_reservation_count: usize,
) -> bool {
    let accounting = domain.accounting();
    audit.is_valid()
        && accounting == audit.accounting
        && accounting.is_consistent()
        && accounting.is_quiescent()
        && domain.total_frames() == audit.expected_frames
        && domain.frame_size().bytes() == expected_frame_size.bytes()
        && domain.reservation_count() == expected_reservation_count
}

/// Enforce the final domain comparison while preserving the original failure
/// marker and fail-closed behavior.
#[inline(never)]
pub(crate) fn require_handoff_domain_matches<S: memory::MemoryRegionSource>(
    domain: &memory::PhysicalMemoryHandoffDomain<'_, S>,
    audit: LatePmmQuiescenceAudit,
    expected_frame_size: memory::FrameSize,
    expected_reservation_count: usize,
) {
    if !handoff_domain_matches(
        domain,
        audit,
        expected_frame_size,
        expected_reservation_count,
    ) {
        arch::x86_64::serial::write_str(
            "[FAIL] Final handoff domain differs from the audited quiescent PMM inventory.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
}

/// Validate the final Buddy plans against the exact transferred PMM source.
///
/// The separate claim operation remains at the caller boundary so the
/// orchestrator retains explicit control over the single-use claim-set
/// lifetime and the subsequent one-way ownership commit.
#[inline(never)]
pub(crate) fn validate_final_buddy_inventory_or_halt<S: memory::MemoryRegionSource>(
    domain: &memory::PhysicalMemoryHandoffDomain<'_, S>,
    max_order: u8,
    classes: memory::MemoryZoneClassPolicy,
    plans: &[memory::MemoryZonePlan],
    expected_summary: memory::MemoryZonePlanSummary,
    expected_plan_count: usize,
    expected_frames: u64,
    claim_words: &[AtomicUsize],
) -> memory::MemoryZonePlanSummary {
    let summary = match domain.validate_zone_plans(max_order, classes, plans) {
        Ok(summary) => summary,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Final Buddy source-plan validation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if summary != expected_summary
        || summary.zone_count() != expected_plan_count
        || summary.frame_count() != expected_frames
        || claim_words
            .iter()
            .any(|word| word.load(Ordering::Acquire) != 0)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Final Buddy plan, inventory, or claim workspace differs from preflight.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    summary
}

