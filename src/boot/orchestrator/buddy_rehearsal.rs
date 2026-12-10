// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reversible PMM-to-Buddy ownership rehearsal.
//!
//! This phase temporarily detaches the quiescent PMM domain, regenerates and
//! validates the source-derived zone inventory, exercises exclusive claims and
//! the complete prepared-batch path, then reconstructs and audits the original
//! PMM before returning control to the orchestrator. It never commits Buddy
//! ownership.

use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::arch;
use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::boot::buddy_handoff::{
    prepare_buddy_batch_preflight, BuddyBatchPreflightError, BuddyBatchPreflightReport,
};
use crate::memory::{
    BuddyFreeBlockSlot, BuddyZoneClass, BuddyZoneClaimError, FrameAllocatorError, FrameSize,
    MemoryRegionSource, MemoryZoneClassPolicy, MemoryZonePlan, MemoryZonePlanError,
    MemoryZonePlanSummary, PhysicalFrameAllocator, PhysicalFrameHandoffError,
};

/// Result of the reversible all-zone preparation attempt.
pub(super) enum BuddyBatchOutcome {
    Prepared(BuddyBatchPreflightReport),
    WorkspaceCapacity,
}

/// Restored PMM and the source-derived inventory retained for later boot phases.
pub(super) struct BuddyRehearsalEvidence<'allocator, S: MemoryRegionSource> {
    pub(super) allocator: PhysicalFrameAllocator<'allocator, S>,
    pub(super) summary: MemoryZonePlanSummary,
    pub(super) plan_count: usize,
    pub(super) reservation_count: usize,
    pub(super) batch_outcome: BuddyBatchOutcome,
}

/// Fail-closed errors from the reversible PMM-to-Buddy rehearsal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BuddyRehearsalError {
    PmmNotQuiescent,
    DomainHandoff(PhysicalFrameHandoffError),
    DomainAccountingMismatch,
    PlanSetInvalid,
    PlanPlanning(MemoryZonePlanError),
    PlanValidation(MemoryZonePlanError),
    PlanSummaryMismatch,
    RuntimeStressUnavailable,
    ClaimSet(BuddyZoneClaimError),
    ClaimSetMismatch,
    FirstClaim(BuddyZoneClaimError),
    DuplicateClaimNotRejected,
    ClaimNotReleased,
    PreparedBatchClaimLeak,
    ClaimWorkspaceNotCleared,
    DomainRestorationRejected,
    ReservationSourceLost,
    PmmRestoration(FrameAllocatorError),
    AccountingMismatch,
    BatchPreflight(BuddyBatchPreflightError),
}

impl BuddyRehearsalError {
    pub(super) const fn context(self) -> &'static str {
        match self {
            Self::PmmNotQuiescent => {
                "PMM-to-Buddy handoff rehearsal requires disabled interrupts and a quiescent, parity-checked PMM."
            }
            Self::DomainHandoff(_) => "PMM-to-Buddy domain handoff rehearsal: ",
            Self::DomainAccountingMismatch => {
                "Handoff domain accounting or reservation identity is inconsistent."
            }
            Self::PlanSetInvalid => {
                "Handoff domain produced an empty or oversized Buddy plan set."
            }
            Self::PlanPlanning(_) => "Handoff domain Buddy planning: ",
            Self::PlanValidation(_) => "Handoff domain source-derived plan validation: ",
            Self::PlanSummaryMismatch => {
                "Replayed handoff plan differs from the PMM-derived Buddy preflight."
            }
            Self::RuntimeStressUnavailable => {
                "Buddy inventory cannot satisfy the required order-3 runtime hardening test."
            }
            Self::ClaimSet(_) => "Exclusive Buddy zone-plan claim set: ",
            Self::ClaimSetMismatch => {
                "Exclusive Buddy claim set does not match the validated plan inventory."
            }
            Self::FirstClaim(_) => "First exclusive Buddy zone claim: ",
            Self::DuplicateClaimNotRejected => "Duplicate Buddy zone claim was not rejected.",
            Self::ClaimNotReleased => {
                "Buddy zone claim did not release its uncommitted claim bit."
            }
            Self::PreparedBatchClaimLeak => {
                "Buddy claim rehearsal left outstanding plan claims."
            }
            Self::ClaimWorkspaceNotCleared => {
                "Buddy claim workspace was not cleared after the reversible rehearsal."
            }
            Self::DomainRestorationRejected => {
                "Reversible Buddy rehearsal committed or retained a domain claim unexpectedly."
            }
            Self::ReservationSourceLost => {
                "Reversible Buddy rehearsal lost the PMM reservation source."
            }
            Self::PmmRestoration(_) => "PMM restoration after Buddy handoff rehearsal: ",
            Self::AccountingMismatch => {
                "Restored PMM inventory differs from the pre-handoff accounting."
            }
            Self::BatchPreflight(_) => "Buddy batch preflight: ",
        }
    }

    pub(super) const fn detail(self) -> Option<&'static str> {
        match self {
            Self::DomainHandoff(error) => Some(error.as_str()),
            Self::PlanPlanning(error) | Self::PlanValidation(error) => Some(error.as_str()),
            Self::ClaimSet(error) | Self::FirstClaim(error) => Some(error.as_str()),
            Self::PmmRestoration(error) => Some(error.as_str()),
            Self::BatchPreflight(error) => Some(error.as_str()),
            _ => None,
        }
    }

    pub(super) const fn debug_marker(self) -> &'static str {
        match self {
            Self::RuntimeStressUnavailable => {
                "[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_UNAVAILABLE\r\n"
            }
            Self::BatchPreflight(_) => "[DEBUG] ZYROS_BUDDY_BATCH_PREFLIGHT_FAILED\r\n",
            _ => "[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n",
        }
    }
}

/// Rehearse a complete reversible PMM-to-Buddy handoff and reconstruct PMM.
///
/// All workspace slices are existing one-shot BSS storage. The original PMM is
/// consumed into the exclusive handoff domain; the returned allocator is built
/// over the distinct restored-PMM workspace. The function is non-inlined so
/// the temporary domain, claim set and prepared-batch locals have a bounded,
/// separately auditable stack frame.
#[inline(never)]
pub(super) fn rehearse<'allocator, 'workspace, S: MemoryRegionSource>(
    frame_allocator: PhysicalFrameAllocator<'allocator, S>,
    expected_summary: MemoryZonePlanSummary,
    expected_claim_words: usize,
    frame_size: FrameSize,
    handoff_classes: MemoryZoneClassPolicy,
    handoff_plans_storage: &'workspace mut [MemoryZonePlan],
    handoff_claim_words: &'workspace mut [AtomicUsize],
    free_blocks_storage: &'workspace mut [BuddyFreeBlockSlot],
    bitmap_storage: &'workspace mut [u64],
    prepared_descriptor_storage: &'workspace mut [MaybeUninit<u64>],
    committed_descriptor_storage: &'workspace mut [MaybeUninit<u64>],
    restored_free_storage: &'allocator mut [u64],
) -> Result<BuddyRehearsalEvidence<'allocator, S>, BuddyRehearsalError> {
    // Rehearsal is allowed only in the original early single-BSP state. No PMM
    // frame token may remain issued or held by a caller.
    let pmm_handoff_before = frame_allocator.accounting_snapshot();
    if arch::x86_64::activation::interrupts_enabled()
        || !pmm_handoff_before.is_quiescent()
        || pmm_handoff_before.issued_frames() != 0
        || pmm_handoff_before.reusable_frames() != 0
        || pmm_handoff_before.total_frames() != expected_summary.frame_count()
    {
        return Err(BuddyRehearsalError::PmmNotQuiescent);
    }

    // SAFETY: this is early single-BSP boot with maskable interrupts disabled;
    // no device/DMA clients or competing allocators have been started, and the
    // PMM has issued no frame tokens. The active HHDM remains the serialized
    // access path, but this rehearsal only reads the copied map/reservation
    // metadata while the PMM domain is detached and never dereferences a
    // transferred allocatable frame. The domain is restored before allocation.
    let handoff_domain = match unsafe { frame_allocator.into_handoff_domain() } {
        Ok(domain) => domain,
        Err(failure) => {
            return Err(BuddyRehearsalError::DomainHandoff(failure.reason()));
        }
    };
    let handoff_accounting = handoff_domain.accounting();
    let handoff_reservation_count = handoff_domain.reservation_count();
    if handoff_accounting != pmm_handoff_before
        || !handoff_accounting.is_quiescent()
        || handoff_accounting.issued_frames() != 0
        || handoff_accounting.reusable_frames() != 0
        || handoff_domain.frame_size().bytes() != frame_size.bytes()
        || handoff_domain.total_frames() != expected_summary.frame_count()
        || handoff_reservation_count == 0
    {
        return Err(BuddyRehearsalError::DomainAccountingMismatch);
    }

    let handoff_plan_count =
        match handoff_domain.plan_zones(18, handoff_classes, handoff_plans_storage) {
            Ok(count) if count > 0 && count <= handoff_plans_storage.len() => count,
            Ok(_) => return Err(BuddyRehearsalError::PlanSetInvalid),
            Err(error) => return Err(BuddyRehearsalError::PlanPlanning(error)),
        };
    let handoff_plans = &handoff_plans_storage[..handoff_plan_count];
    let handoff_summary =
        match handoff_domain.validate_zone_plans(18, handoff_classes, handoff_plans) {
            Ok(summary) => summary,
            Err(error) => return Err(BuddyRehearsalError::PlanValidation(error)),
        };
    if handoff_summary != expected_summary
        || handoff_summary.zone_count() != handoff_plan_count
        || handoff_summary.required_claim_words() != Some(expected_claim_words)
    {
        return Err(BuddyRehearsalError::PlanSummaryMismatch);
    }
    if handoff_summary.max_order().map_or(true, |order| order < 3) {
        return Err(BuddyRehearsalError::RuntimeStressUnavailable);
    }

    // Preserve the exact per-zone inventory used by every boot profile. This
    // keeps profile-to-profile differences auditable beyond aggregate counts.
    arch::x86_64::serial::write_str("[BUDDY-ZONE-INVENTORY] zones=");
    arch::x86_64::serial::write_dec_u64(handoff_plan_count as u64);
    arch::x86_64::serial::write_str(" frames=");
    arch::x86_64::serial::write_dec_u64(handoff_summary.frame_count());
    arch::x86_64::serial::write_str(" largest_zone_frames=");
    arch::x86_64::serial::write_dec_u64(handoff_summary.largest_zone_frames());
    arch::x86_64::serial::write_str(" max_order=");
    arch::x86_64::serial::write_dec_u64(handoff_summary.max_order().unwrap_or(0) as u64);
    arch::x86_64::serial::write_str("\r\n");
    for (index, plan) in handoff_plans.iter().copied().enumerate() {
        arch::x86_64::serial::write_str("[BUDDY-ZONE-PLAN] index=");
        arch::x86_64::serial::write_dec_u64(index as u64);
        arch::x86_64::serial::write_str(" base=");
        arch::x86_64::serial::write_hex_u64(plan.base_address());
        arch::x86_64::serial::write_str(" frames=");
        arch::x86_64::serial::write_dec_u64(plan.frame_count());
        arch::x86_64::serial::write_str(" order=");
        arch::x86_64::serial::write_dec_u64(plan.order() as u64);
        arch::x86_64::serial::write_str(" class=");
        arch::x86_64::serial::write_dec_u64(plan.class().value() as u64);
        arch::x86_64::serial::write_str("\r\n");
    }
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_ZONE_INVENTORY_REPORTED\r\n");

    let claim_set = match handoff_domain.claim_zone_plans(
        18,
        handoff_classes,
        handoff_plans,
        handoff_claim_words,
    ) {
        Ok(claim_set) => claim_set,
        Err(error) => return Err(BuddyRehearsalError::ClaimSet(error)),
    };
    if claim_set.summary() != handoff_summary || claim_set.plan_count() != handoff_plan_count {
        return Err(BuddyRehearsalError::ClaimSetMismatch);
    }

    let first_handoff_claim = match claim_set.claim(0) {
        Ok(claim) => claim,
        Err(error) => return Err(BuddyRehearsalError::FirstClaim(error)),
    };
    if claim_set.claimed_count() != 1 || claim_set.claim(0).is_ok() {
        return Err(BuddyRehearsalError::DuplicateClaimNotRejected);
    }
    drop(first_handoff_claim);
    if claim_set.claimed_count() != 0 {
        return Err(BuddyRehearsalError::ClaimNotReleased);
    }

    // Prepare every zone concurrently in disjoint metadata slices, then run
    // complete-set manager validation. The helper drops the prepared manager
    // before returning when retain_prepared_batch is false.
    let batch_preflight_result = match prepare_buddy_batch_preflight(
        &claim_set,
        free_blocks_storage,
        bitmap_storage,
        prepared_descriptor_storage,
        committed_descriptor_storage,
        false,
    ) {
        Ok((None, report)) => Ok(report),
        Ok((Some(prepared_manager), _)) => {
            drop(prepared_manager);
            Err(BuddyBatchPreflightError::ClaimLeak)
        }
        Err(error) => Err(error),
    };
    if claim_set.claimed_count() != 0 {
        return Err(BuddyRehearsalError::PreparedBatchClaimLeak);
    }
    drop(claim_set);
    if handoff_claim_words
        .iter()
        .any(|word| word.load(Ordering::Acquire) != 0)
    {
        return Err(BuddyRehearsalError::ClaimWorkspaceNotCleared);
    }

    let (restored_domain, restored_reservations, restored_frame_size, restored_accounting) =
        match handoff_domain.into_domain_parts() {
            Ok(parts) => parts,
            Err(_) => return Err(BuddyRehearsalError::DomainRestorationRejected),
        };
    let restored_reservations = match restored_reservations {
        Some(reservations) => reservations,
        None => return Err(BuddyRehearsalError::ReservationSourceLost),
    };
    let frame_allocator = match PhysicalFrameAllocator::new_with_reservations(
        restored_domain,
        restored_frame_size,
        restored_free_storage,
        restored_reservations,
    ) {
        Ok(allocator) => allocator,
        Err(error) => return Err(BuddyRehearsalError::PmmRestoration(error)),
    };
    let restored_pmm_accounting = frame_allocator.accounting_snapshot();
    if restored_accounting != pmm_handoff_before
        || restored_pmm_accounting != pmm_handoff_before
        || !restored_accounting.is_quiescent()
        || restored_accounting.issued_frames() != 0
        || restored_accounting.reusable_frames() != 0
        || !restored_pmm_accounting.is_quiescent()
        || restored_pmm_accounting.issued_frames() != 0
        || restored_pmm_accounting.reusable_frames() != 0
        || restored_accounting.total_frames() != frame_allocator.total_frames()
        || frame_allocator.total_frames() != expected_summary.frame_count()
        || frame_allocator.frame_size().bytes() != frame_size.bytes()
        || frame_allocator.reservation_count() != handoff_reservation_count
    {
        return Err(BuddyRehearsalError::AccountingMismatch);
    }

    let batch_outcome = match batch_preflight_result {
        Ok(report) => BuddyBatchOutcome::Prepared(report),
        Err(BuddyBatchPreflightError::WorkspaceCapacity) => BuddyBatchOutcome::WorkspaceCapacity,
        Err(error) => return Err(BuddyRehearsalError::BatchPreflight(error)),
    };

    Ok(BuddyRehearsalEvidence {
        allocator: frame_allocator,
        summary: handoff_summary,
        plan_count: handoff_plan_count,
        reservation_count: handoff_reservation_count,
        batch_outcome,
    })
}
