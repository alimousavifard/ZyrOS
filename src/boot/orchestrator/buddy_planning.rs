// SPDX-License-Identifier: MIT OR Apache-2.0
//! Typed PMM-derived Buddy zone summary and fixed-workspace metadata preflight.
//!
//! This phase is descriptive and read-only. It audits the active PMM inventory
//! against the portable zone planner and proves the complete metadata budget,
//! without transferring physical-memory ownership, constructing Buddy zones,
//! issuing claims, or mutating the PMM.

use crate::memory::{
    BuddyZoneClass, FrameSize, MemoryMapZonePlanner, MemoryRegionSource,
    MemoryReservationRegistry, MemoryZoneClassPolicy, MemoryZonePlanError,
    MemoryZonePlanSummary, PhysicalFrameAllocator,
};

/// Validated PMM/zone parity and complete fixed-workspace metadata requirements.
pub(super) struct BuddyPlanningEvidence {
    pub(super) summary: MemoryZonePlanSummary,
    pub(super) required_claim_words: usize,
    pub(super) metadata_bytes: usize,
}

/// Fail-closed errors from PMM-derived Buddy planning and metadata preflight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BuddyPlanningError {
    ZonePlanning(MemoryZonePlanError),
    InventoryMismatch {
        planned_frames: u64,
        pmm_frames: u64,
        zones: usize,
    },
    InvalidClaimWorkspaceRequirement,
    InvalidMetadataWorkspaceSize,
    IncompleteMetadataCoverage,
}

/// Summarize the exact active PMM map and validate all fixed metadata budgets.
///
/// The allocator and reservation registry are borrowed read-only. This function
/// does not allocate, claim frames, detach the PMM domain, or construct Buddy.
#[inline(never)]
pub(super) fn prepare<S: MemoryRegionSource>(
    allocator: &PhysicalFrameAllocator<'_, S>,
    reservations: &MemoryReservationRegistry<'_>,
    frame_size: FrameSize,
) -> Result<BuddyPlanningEvidence, BuddyPlanningError> {
    let summary = MemoryMapZonePlanner::summarize(
        allocator.memory_map(),
        Some(reservations),
        frame_size,
        18,
        MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2)),
    )
    .map_err(BuddyPlanningError::ZonePlanning)?;

    let pmm_frames = allocator.total_frames();
    if summary.zone_count() == 0
        || summary.frame_count() != pmm_frames
        || summary.frame_size_bytes() != frame_size.bytes()
    {
        return Err(BuddyPlanningError::InventoryMismatch {
            planned_frames: summary.frame_count(),
            pmm_frames,
            zones: summary.zone_count(),
        });
    }

    let required_claim_words = match summary.required_claim_words() {
        Some(words) if words > 0 => words,
        _ => return Err(BuddyPlanningError::InvalidClaimWorkspaceRequirement),
    };

    let metadata_bytes = match summary.full_capacity_metadata_bytes() {
        Some(bytes) if bytes > 0 => bytes,
        _ => return Err(BuddyPlanningError::InvalidMetadataWorkspaceSize),
    };

    if summary.required_bitmap_words() == 0
        || summary.full_capacity_free_block_slots() as u64 != summary.frame_count()
    {
        return Err(BuddyPlanningError::IncompleteMetadataCoverage);
    }

    Ok(BuddyPlanningEvidence {
        summary,
        required_claim_words,
        metadata_bytes,
    })
}
