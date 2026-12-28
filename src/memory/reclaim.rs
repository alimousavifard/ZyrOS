// SPDX-License-Identifier: MIT OR Apache-2.0
//! Explicit, fail-closed admission of Limine bootloader-reclaimable RAM.
//!
//! This adapter does not edit the boot memory map or touch physical memory. It
//! creates a ZyrOS-owned view in which only `BootloaderReclaimable` regions are
//! reclassified as reclaimable RAM. The physical frame allocator must still
//! exclude every live reservation before issuing a frame.

use super::map::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};
use super::reservation::{MemoryReservationKind, MemoryReservationOwner, MemoryReservationSource};

const BASE_PAGE_BYTES: u64 = 4096;
const BASE_PAGE_MASK: u64 = BASE_PAGE_BYTES - 1;

/// Evidence produced by the architecture-specific handoff audit.
///
/// The fields are private so callers cannot manufacture readiness by setting
/// arbitrary booleans. The x86-64 inventory module creates this token only
/// after validating the active page tables, descriptor tables, direct map, and
/// reservation ledger. Fingerprints bind the token to the exact memory-map and
/// reservation snapshots that were audited.
#[derive(Debug, PartialEq, Eq)]
pub struct BootloaderReclaimEvidence {
    active_page_table_frames: u64,
    bootloader_page_table_frames: u64,
    descriptor_table_pages: u64,
    task_state_segment_pages: u64,
    direct_map_regions: u64,
    reservation_records: u64,
    memory_map_fingerprint: u64,
    reservation_fingerprint: u64,
}

impl BootloaderReclaimEvidence {
    pub(crate) fn from_verified_audits<
        S: MemoryRegionSource + ?Sized,
        R: MemoryReservationSource + ?Sized,
    >(
        active_page_table_frames: u64,
        bootloader_page_table_frames: u64,
        descriptor_table_pages: u64,
        task_state_segment_pages: u64,
        direct_map_regions: u64,
        reservation_records: u64,
        source: &S,
        reservations: &R,
    ) -> Option<Self> {
        if active_page_table_frames == 0
            || bootloader_page_table_frames == 0
            || bootloader_page_table_frames > active_page_table_frames
            || descriptor_table_pages == 0
            || direct_map_regions == 0
            || reservation_records == 0
            || reservation_records as usize != reservations.reservation_count()
        {
            return None;
        }
        let memory_map_fingerprint = memory_map_fingerprint(source)?;
        let reservation_fingerprint = reservation_fingerprint(reservations)?;

        Some(Self {
            active_page_table_frames,
            bootloader_page_table_frames,
            descriptor_table_pages,
            task_state_segment_pages,
            direct_map_regions,
            reservation_records,
            memory_map_fingerprint,
            reservation_fingerprint,
        })
    }

    pub const fn active_page_table_frames(self) -> u64 {
        self.active_page_table_frames
    }

    pub const fn bootloader_page_table_frames(self) -> u64 {
        self.bootloader_page_table_frames
    }

    pub const fn descriptor_table_pages(self) -> u64 {
        self.descriptor_table_pages
    }

    pub const fn task_state_segment_pages(self) -> u64 {
        self.task_state_segment_pages
    }

    pub const fn direct_map_regions(self) -> u64 {
        self.direct_map_regions
    }

    pub const fn reservation_records(self) -> u64 {
        self.reservation_records
    }
}

/// Summary of the bootloader-reclaimable ranges admitted to the PMM view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootloaderReclaimReport {
    region_count: u64,
    bytes: u64,
    active_page_table_frames: u64,
    bootloader_page_table_frames: u64,
    descriptor_table_pages: u64,
    task_state_segment_pages: u64,
    direct_map_regions: u64,
    reservation_records: u64,
}

impl BootloaderReclaimReport {
    pub const fn region_count(self) -> u64 {
        self.region_count
    }

    /// Total bytes described by BootloaderReclaimable map entries.
    /// This includes pages that remain excluded by active reservations.
    pub const fn bytes(self) -> u64 {
        self.bytes
    }

    pub const fn active_page_table_frames(self) -> u64 {
        self.active_page_table_frames
    }

    pub const fn bootloader_page_table_frames(self) -> u64 {
        self.bootloader_page_table_frames
    }

    pub const fn descriptor_table_pages(self) -> u64 {
        self.descriptor_table_pages
    }

    pub const fn task_state_segment_pages(self) -> u64 {
        self.task_state_segment_pages
    }

    pub const fn direct_map_regions(self) -> u64 {
        self.direct_map_regions
    }

    pub const fn reservation_records(self) -> u64 {
        self.reservation_records
    }
}

/// Errors while preparing the bootloader-reclaimable memory view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootloaderReclaimError {
    EvidenceIncomplete,
    EmptyMemoryMap,
    InvalidMemoryRegion,
    AddressOverflow,
    UnalignedBootloaderRegion,
    NoBootloaderReclaimableRegions,
    InvalidReservationSource,
    ReservationOutsideMemoryMap,
    UnknownOwnerInReclaimableMemory,
    ConflictingReservationOwners,
    CrossOwnerFrameConflict,
    MissingRequiredReservation,
}

impl BootloaderReclaimError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EvidenceIncomplete => "bootloader reclaim readiness evidence is incomplete",
            Self::EmptyMemoryMap => "boot memory map is empty",
            Self::InvalidMemoryRegion => {
                "boot memory map contains an invalid or overlapping region"
            }
            Self::AddressOverflow => "bootloader reclaim range arithmetic overflows",
            Self::UnalignedBootloaderRegion => "bootloader-reclaimable region is not 4 KiB aligned",
            Self::NoBootloaderReclaimableRegions => {
                "boot memory map has no bootloader-reclaimable region"
            }
            Self::InvalidReservationSource => "memory reservation source is invalid or unordered",
            Self::ReservationOutsideMemoryMap => {
                "a reservation is not contained in one boot memory-map region"
            }
            Self::UnknownOwnerInReclaimableMemory => {
                "a live reservation in bootloader-reclaimable memory has unknown ownership"
            }
            Self::ConflictingReservationOwners => {
                "overlapping reservation ranges have different owners"
            }
            Self::CrossOwnerFrameConflict => {
                "different owners claim the same 4 KiB allocation frame"
            }
            Self::MissingRequiredReservation => {
                "required live-kernel reservation category is missing"
            }
        }
    }
}

/// A validated view that admits unreserved BootloaderReclaimable pages to PMM.
///
/// The original source is owned by this wrapper and is then moved into the
/// physical frame allocator. Only the map classification changes; reservation
/// records remain authoritative and continue to exclude live dependencies.
pub struct BootloaderReclaimMap<S> {
    source: S,
    report: BootloaderReclaimReport,
}

impl<S: MemoryRegionSource> BootloaderReclaimMap<S> {
    /// Prepare the reclaim view after architecture-specific audits have
    /// produced an unforgeable evidence token.
    pub(crate) fn prepare(
        source: S,
        reservations: &dyn MemoryReservationSource,
        evidence: BootloaderReclaimEvidence,
    ) -> Result<Self, BootloaderReclaimError> {
        if evidence.active_page_table_frames == 0
            || evidence.bootloader_page_table_frames == 0
            || evidence.descriptor_table_pages == 0
            || evidence.direct_map_regions == 0
            || evidence.reservation_records == 0
            || evidence.reservation_records as usize != reservations.reservation_count()
            || memory_map_fingerprint(&source) != Some(evidence.memory_map_fingerprint)
            || reservation_fingerprint(reservations) != Some(evidence.reservation_fingerprint)
        {
            return Err(BootloaderReclaimError::EvidenceIncomplete);
        }

        let (region_count, bytes) = validate_memory_map(&source)?;
        validate_reservations(&source, reservations)?;
        if evidence.task_state_segment_pages > 0
            && !reservation_source_has_kind(reservations, MemoryReservationKind::TaskStateSegment)?
        {
            return Err(BootloaderReclaimError::MissingRequiredReservation);
        }

        Ok(Self {
            source,
            report: BootloaderReclaimReport {
                region_count,
                bytes,
                active_page_table_frames: evidence.active_page_table_frames,
                bootloader_page_table_frames: evidence.bootloader_page_table_frames,
                descriptor_table_pages: evidence.descriptor_table_pages,
                task_state_segment_pages: evidence.task_state_segment_pages,
                direct_map_regions: evidence.direct_map_regions,
                reservation_records: evidence.reservation_records,
            },
        })
    }

    pub const fn report(&self) -> BootloaderReclaimReport {
        self.report
    }
}

impl<S: MemoryRegionSource> MemoryRegionSource for BootloaderReclaimMap<S> {
    fn region_count(&self) -> usize {
        self.source.region_count()
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        let mut region = self.source.region_at(index)?;
        if region.kind == MemoryRegionKind::BootloaderReclaimable {
            region.kind = MemoryRegionKind::ReclaimedBootloader;
        }
        Some(region)
    }
}

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn hash_byte(hash: &mut u64, byte: u8) {
    *hash ^= byte as u64;
    *hash = hash.wrapping_mul(FNV_PRIME);
}

fn hash_u64(hash: &mut u64, value: u64) {
    for byte in value.to_le_bytes() {
        hash_byte(hash, byte);
    }
}

fn hash_str(hash: &mut u64, value: &str) {
    hash_u64(hash, value.len() as u64);
    for byte in value.as_bytes() {
        hash_byte(hash, *byte);
    }
}

fn memory_map_fingerprint<S: MemoryRegionSource + ?Sized>(source: &S) -> Option<u64> {
    let mut hash = FNV_OFFSET_BASIS;
    hash_u64(&mut hash, source.region_count() as u64);
    for index in 0..source.region_count() {
        let region = source.region_at(index)?;
        hash_u64(&mut hash, region.base);
        hash_u64(&mut hash, region.length);
        hash_str(&mut hash, region.kind.as_str());
        if let MemoryRegionKind::Unknown(value) = region.kind {
            hash_u64(&mut hash, value);
        }
    }
    Some(hash)
}

fn reservation_fingerprint<R: MemoryReservationSource + ?Sized>(reservations: &R) -> Option<u64> {
    let mut hash = FNV_OFFSET_BASIS;
    hash_u64(&mut hash, reservations.reservation_count() as u64);
    for index in 0..reservations.reservation_count() {
        let reservation = reservations.reservation_at(index)?;
        hash_u64(&mut hash, reservation.id().value());
        hash_u64(&mut hash, reservation.base());
        hash_u64(&mut hash, reservation.length());
        hash_str(&mut hash, reservation.kind().as_str());
        hash_str(&mut hash, reservation.owner().as_str());
        hash_str(&mut hash, reservation.lifetime().as_str());
    }
    Some(hash)
}

fn reservation_source_has_kind(
    reservations: &dyn MemoryReservationSource,
    kind: MemoryReservationKind,
) -> Result<bool, BootloaderReclaimError> {
    for index in 0..reservations.reservation_count() {
        let reservation = reservations
            .reservation_at(index)
            .ok_or(BootloaderReclaimError::InvalidReservationSource)?;
        if reservation.kind() == kind {
            return Ok(true);
        }
    }
    Ok(false)
}

fn validate_memory_map<S: MemoryRegionSource + ?Sized>(
    source: &S,
) -> Result<(u64, u64), BootloaderReclaimError> {
    if source.region_count() == 0 {
        return Err(BootloaderReclaimError::EmptyMemoryMap);
    }

    let mut previous_end = 0u64;
    let mut reclaimable_regions = 0u64;
    let mut reclaimable_bytes = 0u64;

    for index in 0..source.region_count() {
        let region = source
            .region_at(index)
            .ok_or(BootloaderReclaimError::InvalidMemoryRegion)?;
        if region.length == 0 || region.kind == MemoryRegionKind::ReclaimedBootloader {
            return Err(BootloaderReclaimError::InvalidMemoryRegion);
        }
        let end = region
            .base
            .checked_add(region.length)
            .ok_or(BootloaderReclaimError::AddressOverflow)?;
        if index > 0 && region.base < previous_end {
            return Err(BootloaderReclaimError::InvalidMemoryRegion);
        }
        previous_end = end;

        if region.kind == MemoryRegionKind::BootloaderReclaimable {
            if region.base & BASE_PAGE_MASK != 0 || region.length & BASE_PAGE_MASK != 0 {
                return Err(BootloaderReclaimError::UnalignedBootloaderRegion);
            }
            reclaimable_regions = reclaimable_regions
                .checked_add(1)
                .ok_or(BootloaderReclaimError::AddressOverflow)?;
            reclaimable_bytes = reclaimable_bytes
                .checked_add(region.length)
                .ok_or(BootloaderReclaimError::AddressOverflow)?;
        }
    }

    if reclaimable_regions == 0 || reclaimable_bytes == 0 {
        return Err(BootloaderReclaimError::NoBootloaderReclaimableRegions);
    }

    Ok((reclaimable_regions, reclaimable_bytes))
}

fn validate_reservations<S: MemoryRegionSource + ?Sized>(
    source: &S,
    reservations: &dyn MemoryReservationSource,
) -> Result<(), BootloaderReclaimError> {
    let mut previous_base = 0u64;
    let mut has_kernel_image = false;
    let mut has_bootstrap_stack = false;
    let mut has_boot_snapshot = false;
    let mut has_active_page_table = false;
    let mut has_descriptor_table = false;
    let mut has_allocator_metadata = false;

    for index in 0..reservations.reservation_count() {
        let reservation = reservations
            .reservation_at(index)
            .ok_or(BootloaderReclaimError::InvalidReservationSource)?;
        if reservation.length() == 0 || (index > 0 && reservation.base() < previous_base) {
            return Err(BootloaderReclaimError::InvalidReservationSource);
        }
        let reservation_end = reservation
            .base()
            .checked_add(reservation.length())
            .ok_or(BootloaderReclaimError::AddressOverflow)?;
        previous_base = reservation.base();

        let mut contained = false;
        let mut in_reclaimable_region = false;
        for region_index in 0..source.region_count() {
            let region = source
                .region_at(region_index)
                .ok_or(BootloaderReclaimError::InvalidMemoryRegion)?;
            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(BootloaderReclaimError::AddressOverflow)?;
            if reservation.base() >= region.base && reservation_end <= region_end {
                contained = true;
                in_reclaimable_region = region.kind == MemoryRegionKind::BootloaderReclaimable;
                break;
            }
        }
        if !contained {
            return Err(BootloaderReclaimError::ReservationOutsideMemoryMap);
        }
        if in_reclaimable_region && reservation.owner() == MemoryReservationOwner::Unknown {
            return Err(BootloaderReclaimError::UnknownOwnerInReclaimableMemory);
        }

        match reservation.kind() {
            MemoryReservationKind::KernelImage => has_kernel_image = true,
            MemoryReservationKind::BootstrapStack => has_bootstrap_stack = true,
            MemoryReservationKind::BootInfoSnapshot => has_boot_snapshot = true,
            MemoryReservationKind::ActivePageTable => has_active_page_table = true,
            MemoryReservationKind::DescriptorTable => has_descriptor_table = true,
            MemoryReservationKind::AllocatorMetadata => has_allocator_metadata = true,
            _ => {}
        }

        let rounded_start = align_down(reservation.base(), BASE_PAGE_BYTES);
        let rounded_end = align_up(reservation_end, BASE_PAGE_BYTES)
            .ok_or(BootloaderReclaimError::AddressOverflow)?;
        for previous_index in 0..index {
            let previous = reservations
                .reservation_at(previous_index)
                .ok_or(BootloaderReclaimError::InvalidReservationSource)?;
            let previous_end = previous
                .base()
                .checked_add(previous.length())
                .ok_or(BootloaderReclaimError::AddressOverflow)?;
            if previous.base() < reservation_end
                && reservation.base() < previous_end
                && previous.owner() != reservation.owner()
            {
                return Err(BootloaderReclaimError::ConflictingReservationOwners);
            }

            let previous_frame_start = align_down(previous.base(), BASE_PAGE_BYTES);
            let previous_frame_end = align_up(previous_end, BASE_PAGE_BYTES)
                .ok_or(BootloaderReclaimError::AddressOverflow)?;
            if previous_frame_start < rounded_end
                && rounded_start < previous_frame_end
                && previous.owner() != reservation.owner()
            {
                return Err(BootloaderReclaimError::CrossOwnerFrameConflict);
            }
        }
    }

    if reservations.reservation_count() == 0
        || !has_kernel_image
        || !has_bootstrap_stack
        || !has_boot_snapshot
        || !has_active_page_table
        || !has_descriptor_table
        || !has_allocator_metadata
    {
        return Err(BootloaderReclaimError::MissingRequiredReservation);
    }

    Ok(())
}

fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    let mask = alignment - 1;
    value.checked_add(mask).map(|rounded| rounded & !mask)
}

/// Synthetic contract test for selective bootloader-memory admission.
pub fn test_bootloader_reclaim_contract() -> bool {
    use super::frame::{
        FrameSize, PhysicalFrameAllocator, PhysicalMemoryDomain, PhysicalMemoryDomainOwner,
    };
    use super::reservation::{
        MemoryReservationRegistry, MemoryReservationSlot, ReservationLifetime,
    };

    #[derive(Clone, Copy)]
    struct SyntheticMemoryMap {
        regions: [MemoryRegion; 10],
    }

    impl MemoryRegionSource for SyntheticMemoryMap {
        fn region_count(&self) -> usize {
            self.regions.len()
        }

        fn region_at(&self, index: usize) -> Option<MemoryRegion> {
            self.regions.get(index).copied()
        }
    }

    let source = SyntheticMemoryMap {
        regions: [
            MemoryRegion {
                base: 0x1000,
                length: 0x4000,
                kind: MemoryRegionKind::ExecutableAndModules,
            },
            MemoryRegion {
                base: 0x5000,
                length: 0x3000,
                kind: MemoryRegionKind::Usable,
            },
            MemoryRegion {
                base: 0x8000,
                length: 0x4000,
                kind: MemoryRegionKind::BootloaderReclaimable,
            },
            MemoryRegion {
                base: 0xc000,
                length: 0x2000,
                kind: MemoryRegionKind::AcpiReclaimable,
            },
            MemoryRegion {
                base: 0xe000,
                length: 0x1000,
                kind: MemoryRegionKind::Framebuffer,
            },
            MemoryRegion {
                base: 0xf000,
                length: 0x1000,
                kind: MemoryRegionKind::Reserved,
            },
            MemoryRegion {
                base: 0x10000,
                length: 0x1000,
                kind: MemoryRegionKind::ReservedMapped,
            },
            MemoryRegion {
                base: 0x11000,
                length: 0x1000,
                kind: MemoryRegionKind::AcpiNvs,
            },
            MemoryRegion {
                base: 0x12000,
                length: 0x1000,
                kind: MemoryRegionKind::BadMemory,
            },
            MemoryRegion {
                base: 0x13000,
                length: 0x1000,
                kind: MemoryRegionKind::Unknown(0xfeed),
            },
        ],
    };

    let mut slots = [MemoryReservationSlot::EMPTY; 6];
    let mut registry = MemoryReservationRegistry::new(&mut slots);
    let claims = [
        (
            0x1000,
            MemoryReservationKind::KernelImage,
            MemoryReservationOwner::Kernel,
        ),
        (
            0x2000,
            MemoryReservationKind::BootstrapStack,
            MemoryReservationOwner::Kernel,
        ),
        (
            0x3000,
            MemoryReservationKind::BootInfoSnapshot,
            MemoryReservationOwner::Kernel,
        ),
        (
            0x4000,
            MemoryReservationKind::AllocatorMetadata,
            MemoryReservationOwner::Kernel,
        ),
        (
            0x8000,
            MemoryReservationKind::ActivePageTable,
            MemoryReservationOwner::Bootloader,
        ),
        (
            0x9000,
            MemoryReservationKind::DescriptorTable,
            MemoryReservationOwner::Bootloader,
        ),
    ];
    for (base, kind, owner) in claims {
        if registry
            .reserve(
                base,
                BASE_PAGE_BYTES,
                kind,
                owner,
                match kind {
                    MemoryReservationKind::ActivePageTable => {
                        ReservationLifetime::UntilActiveAddressSpaceRetired
                    }
                    MemoryReservationKind::DescriptorTable => ReservationLifetime::UntilReplaced,
                    _ => ReservationLifetime::Permanent,
                },
            )
            .is_err()
        {
            return false;
        }
    }

    let evidence =
        match BootloaderReclaimEvidence::from_verified_audits(1, 1, 1, 0, 1, 6, &source, &registry)
        {
            Some(evidence) => evidence,
            None => return false,
        };
    let mismatch_evidence =
        match BootloaderReclaimEvidence::from_verified_audits(1, 1, 1, 0, 1, 6, &source, &registry)
        {
            Some(evidence) => evidence,
            None => return false,
        };
    let reservation_mismatch_evidence =
        match BootloaderReclaimEvidence::from_verified_audits(1, 1, 1, 0, 1, 6, &source, &registry)
        {
            Some(evidence) => evidence,
            None => return false,
        };
    let reclaim_map = match BootloaderReclaimMap::prepare(source, &registry, evidence) {
        Ok(map) => map,
        Err(_) => return false,
    };
    let report = reclaim_map.report();
    if report.region_count() != 1
        || report.bytes() != 0x4000
        || report.active_page_table_frames() != 1
        || report.bootloader_page_table_frames() != 1
        || report.descriptor_table_pages() != 1
        || report.reservation_records() != 6
    {
        return false;
    }

    if reclaim_map.region_at(0).map(|region| region.kind)
        != Some(MemoryRegionKind::ExecutableAndModules)
        || reclaim_map.region_at(1).map(|region| region.kind) != Some(MemoryRegionKind::Usable)
        || reclaim_map.region_at(2).map(|region| region.kind)
            != Some(MemoryRegionKind::ReclaimedBootloader)
        || reclaim_map.region_at(3).map(|region| region.kind)
            != Some(MemoryRegionKind::AcpiReclaimable)
        || reclaim_map.region_at(4).map(|region| region.kind) != Some(MemoryRegionKind::Framebuffer)
        || reclaim_map.region_at(5).map(|region| region.kind) != Some(MemoryRegionKind::Reserved)
        || reclaim_map.region_at(6).map(|region| region.kind)
            != Some(MemoryRegionKind::ReservedMapped)
        || reclaim_map.region_at(7).map(|region| region.kind) != Some(MemoryRegionKind::AcpiNvs)
        || reclaim_map.region_at(8).map(|region| region.kind) != Some(MemoryRegionKind::BadMemory)
        || reclaim_map.region_at(9).map(|region| region.kind)
            != Some(MemoryRegionKind::Unknown(0xfeed))
    {
        return false;
    }

    let frame_size = match FrameSize::new(BASE_PAGE_BYTES) {
        Ok(size) => size,
        Err(_) => return false,
    };
    let mut free_storage = [0u64; 5];
    // SAFETY: this contract test owns a synthetic reclaim map whose fake
    // physical ranges are not shared with another live allocator.
    let domain_owner = PhysicalMemoryDomainOwner::new();
    let domain = match unsafe { PhysicalMemoryDomain::claim_exclusive(&domain_owner, reclaim_map) }
    {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    let mut allocator = match PhysicalFrameAllocator::new_with_reservations(
        domain,
        frame_size,
        &mut free_storage,
        &registry,
    ) {
        Ok(allocator) => allocator,
        Err(_) => return false,
    };

    if allocator.total_frames() != 5
        || allocator.usable_frames() != 3
        || allocator.reclaimed_bootloader_frames() != 2
        || allocator.reserved_frames() != 2
        || allocator.bootloader_reserved_frames() != 2
    {
        return false;
    }

    let expected = [0x5000, 0x6000, 0x7000, 0xa000, 0xb000];
    let mut allocated: [Option<super::frame::PhysicalFrame<'_>>; 5] =
        [None, None, None, None, None];
    for index in 0..expected.len() {
        let frame = match allocator.allocate_frame() {
            Ok(Some(frame)) => frame,
            _ => return false,
        };
        if frame.start_address() != expected[index] {
            return false;
        }
        allocated[index] = Some(frame);
    }
    if !matches!(allocator.allocate_frame(), Ok(None)) {
        return false;
    }
    // `allocated`/`allocator` own no Drop resources;
    // their audit role ends here (QUAL-01).
    let _ = allocated;
    let _ = allocator;

    // Evidence is bound to the exact memory-map and reservation snapshots.
    let mut altered_source = source;
    altered_source.regions[2].length = 0x3000;
    if BootloaderReclaimMap::prepare(altered_source, &registry, mismatch_evidence).err()
        != Some(BootloaderReclaimError::EvidenceIncomplete)
    {
        return false;
    }

    let mut altered_slots = [MemoryReservationSlot::EMPTY; 6];
    let mut altered_registry = MemoryReservationRegistry::new(&mut altered_slots);
    for (base, kind, owner) in claims {
        let (base, length) = if kind == MemoryReservationKind::AllocatorMetadata {
            (0x4ff0, 16)
        } else {
            (base, BASE_PAGE_BYTES)
        };
        if altered_registry
            .reserve(base, length, kind, owner, ReservationLifetime::Permanent)
            .is_err()
        {
            return false;
        }
    }
    if BootloaderReclaimMap::prepare(source, &altered_registry, reservation_mismatch_evidence).err()
        != Some(BootloaderReclaimError::EvidenceIncomplete)
    {
        return false;
    }

    // Unknown ownership inside a reclaimable region must fail closed.
    let mut unknown_slots = [MemoryReservationSlot::EMPTY; 7];
    let mut unknown_registry = MemoryReservationRegistry::new(&mut unknown_slots);
    for (base, kind, owner) in claims {
        if unknown_registry
            .reserve(
                base,
                BASE_PAGE_BYTES,
                kind,
                owner,
                ReservationLifetime::Permanent,
            )
            .is_err()
        {
            return false;
        }
    }
    if unknown_registry
        .reserve(
            0xa000,
            BASE_PAGE_BYTES,
            MemoryReservationKind::Other,
            MemoryReservationOwner::Unknown,
            ReservationLifetime::ExplicitReleaseOnly,
        )
        .is_err()
    {
        return false;
    }
    let unknown_evidence = match BootloaderReclaimEvidence::from_verified_audits(
        1,
        1,
        1,
        0,
        1,
        7,
        &source,
        &unknown_registry,
    ) {
        Some(evidence) => evidence,
        None => return false,
    };
    BootloaderReclaimMap::prepare(source, &unknown_registry, unknown_evidence).err()
        == Some(BootloaderReclaimError::UnknownOwnerInReclaimableMemory)
}
