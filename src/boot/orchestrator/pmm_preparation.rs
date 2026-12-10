// SPDX-License-Identifier: MIT OR Apache-2.0
//! Typed bootloader-reclaim map and initial PMM preparation.
//!
//! This phase consumes the one-shot boot snapshot and verified reclaim token,
//! then constructs the initial PMM over the exclusively claimed physical
//! memory domain. Buddy planning and all later ownership transitions remain in
//! the orchestrator until their own extraction steps.

use crate::boot::BootInfoSnapshot;
use crate::memory::reclaim::{BootloaderReclaimError, BootloaderReclaimReport};
use crate::memory::{
    BootloaderReclaimEvidence, BootloaderReclaimMap, FrameAllocatorError, FrameSize,
    MemoryReservationRegistry, PhysicalFrameAllocator, PhysicalMemoryDomain,
    PhysicalMemoryDomainOwner,
};

/// The validated reclaim map and its immutable report, before PMM ownership.
pub(super) struct ReclaimMapEvidence {
    memory_map: BootloaderReclaimMap<BootInfoSnapshot>,
    report: BootloaderReclaimReport,
}

impl ReclaimMapEvidence {
    pub(super) const fn report(&self) -> BootloaderReclaimReport {
        self.report
    }
}

/// Prepare the reclaim view after the architecture-specific readiness audit.
///
/// The snapshot is consumed exactly once. The reservation registry is only
/// borrowed, and the report is retained so the orchestrator can preserve the
/// original diagnostic ordering before the physical domain is claimed.
#[inline(never)]
pub(super) fn prepare_reclaim_map(
    boot_info: BootInfoSnapshot,
    reservations: &MemoryReservationRegistry<'_>,
    evidence: BootloaderReclaimEvidence,
) -> Result<ReclaimMapEvidence, BootloaderReclaimError> {
    let memory_map = BootloaderReclaimMap::prepare(boot_info, reservations, evidence)?;
    let report = memory_map.report();

    Ok(ReclaimMapEvidence { memory_map, report })
}

/// Immutable PMM counters captured at successful construction.
pub(super) struct PmmPreparationReport {
    pub(super) frame_size_bytes: u64,
    pub(super) total_frames: u64,
    pub(super) usable_frames: u64,
    pub(super) reclaimed_bootloader_frames: u64,
    pub(super) bootloader_reserved_frames: u64,
    pub(super) free_storage_capacity: u64,
    pub(super) reserved_frames: u64,
    pub(super) reservation_records: u64,
}

/// The live PMM and its stable, typed initialization report.
pub(super) struct PmmPreparationEvidence<'allocator> {
    pub(super) allocator:
        PhysicalFrameAllocator<'allocator, BootloaderReclaimMap<BootInfoSnapshot>>,
    pub(super) report: PmmPreparationReport,
}

/// Fail-closed errors from exclusive-domain claim and initial PMM construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PmmPreparationError {
    DomainClaim(FrameAllocatorError),
    AllocatorInitialization(FrameAllocatorError),
    ReclaimInvariant,
}

impl PmmPreparationError {
    pub(super) const fn context(self) -> &'static str {
        match self {
            Self::DomainClaim(_) => "Physical-memory domain claim",
            Self::AllocatorInitialization(_) => "Physical frame allocator",
            Self::ReclaimInvariant => {
                "Bootloader reclaim did not preserve dependencies and admit free frames."
            }
        }
    }

    pub(super) const fn detail(self) -> Option<&'static str> {
        match self {
            Self::DomainClaim(error) | Self::AllocatorInitialization(error) => {
                Some(error.as_str())
            }
            Self::ReclaimInvariant => None,
        }
    }

    pub(super) const fn debug_marker(self) -> &'static str {
        match self {
            Self::DomainClaim(_) => "[DEBUG] ZYROS_PHYSICAL_MEMORY_DOMAIN_CLAIM_FAILED\r\n",
            Self::AllocatorInitialization(_) => "[DEBUG] ZYROS_FRAME_ALLOCATOR_INIT_FAILED\r\n",
            Self::ReclaimInvariant => "[DEBUG] ZYROS_BOOTLOADER_RECLAIM_PMM_FAILED\r\n",
        }
    }
}

/// Claim the audited physical domain and construct its initial reservation-aware PMM.
///
/// The owner, registry and fixed metadata slice all remain borrowed for the
/// allocator lifetime. No heap allocation, frame issuance, Buddy construction
/// or ownership commit occurs in this phase.
#[inline(never)]
pub(super) fn initialize_allocator<'allocator, 'slots>(
    reclaim_map: ReclaimMapEvidence,
    owner: &'allocator PhysicalMemoryDomainOwner,
    frame_size: FrameSize,
    free_storage: &'allocator mut [u64],
    reservations: &'allocator MemoryReservationRegistry<'slots>,
) -> Result<PmmPreparationEvidence<'allocator>, PmmPreparationError> {
    let ReclaimMapEvidence {
        memory_map,
        report: _,
    } = reclaim_map;
    let free_storage_capacity = free_storage.len() as u64;

    // SAFETY: the verified Limine snapshot and reclaim audit establish the one
    // physical-memory domain owned by this boot-time PMM. No other live PMM is
    // created for these allocatable ranges. The domain token is consumed below.
    let physical_memory_domain =
        unsafe { PhysicalMemoryDomain::claim_exclusive(owner, memory_map) }
            .map_err(PmmPreparationError::DomainClaim)?;

    let allocator = PhysicalFrameAllocator::new_with_reservations(
        physical_memory_domain,
        frame_size,
        free_storage,
        reservations,
    )
    .map_err(PmmPreparationError::AllocatorInitialization)?;

    if allocator.reclaimed_bootloader_frames() == 0
        || allocator.bootloader_reserved_frames() == 0
    {
        return Err(PmmPreparationError::ReclaimInvariant);
    }

    let report = PmmPreparationReport {
        frame_size_bytes: allocator.frame_size().bytes(),
        total_frames: allocator.total_frames(),
        usable_frames: allocator.usable_frames(),
        reclaimed_bootloader_frames: allocator.reclaimed_bootloader_frames(),
        bootloader_reserved_frames: allocator.bootloader_reserved_frames(),
        free_storage_capacity,
        reserved_frames: allocator.reserved_frames(),
        reservation_records: allocator.reservation_count() as u64,
    };

    Ok(PmmPreparationEvidence { allocator, report })
}
