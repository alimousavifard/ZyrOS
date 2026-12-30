// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral physical-frame ownership and reuse.
//!
//! The allocator works with ZyrOS memory-region descriptions, an optional
//! ordered reservation source, and a caller-supplied metadata workspace. It
//! does not map, clear, or dereference physical frames.

use core::marker::PhantomData;
#[cfg(feature = "qemu-runtime-memory-telemetry")]
use core::sync::atomic::AtomicU64;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[cfg(feature = "qemu-runtime-memory-telemetry")]
use super::buddy::BuddyRuntimeTelemetry;
use super::buddy::{
    BuddyAccounting, BuddyAllocation, BuddyAllocator, BuddyAllocatorError, BuddyAuditError,
    BuddyFreeBlockSlot, BuddyZoneClass, DmaAllocationConstraints,
};

use super::map::MemoryRegionSource;
use super::reservation::MemoryReservationSource;
use super::zone_planner::{
    MemoryMapZonePlanner, MemoryZoneClassPolicy, MemoryZonePlan, MemoryZonePlanError,
    MemoryZonePlanSummary,
};

// Allocator identities must not be derived from caller-owned workspace
// addresses: zero-length slices may share the same dangling pointer, and a
// workspace address is not an identity for the allocator that issued a frame.
static NEXT_ALLOCATOR_ID: AtomicUsize = AtomicUsize::new(1);

/// Size of one physical allocation unit, expressed in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSize(u64);

impl FrameSize {
    /// Create a frame size. Frame sizes must be non-zero powers of two.
    pub fn new(bytes: u64) -> Result<Self, FrameAllocatorError> {
        if bytes != 0 && (bytes & (bytes - 1)) == 0 {
            Ok(Self(bytes))
        } else {
            Err(FrameAllocatorError::InvalidFrameSize)
        }
    }

    pub const fn bytes(self) -> u64 {
        self.0
    }
}

/// Consistent, read-only accounting snapshot of a physical-frame allocator.
///
/// `issued_frames` counts distinct frames that have ever been issued. The
/// allocator's counters must account for every issued frame as either a live
/// `PhysicalFrame` token or an entry in the bounded reuse workspace:
///
/// `issued_frames == allocated_frames + reusable_frames`.
///
/// A quiescent snapshot means that the allocator's consistent counters report
/// no outstanding PMM-issued frame tokens. It does **not** prove that the
/// platform has removed every mapping,
/// alias, DMA reference, or other external use of those physical ranges, and
/// it is not by itself an ownership-transfer authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalFrameAccounting {
    total_frames: u64,
    issued_frames: u64,
    allocated_frames: u64,
    retained_frames: u64,
    reusable_frames: usize,
    never_issued_frames: Option<u64>,
    consistent: bool,
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicalFrameRuntimeTelemetry {
    current_allocated_frames: u64,
    peak_allocated_frames: u64,
    peak_reusable_slots: usize,
    peak_issued_frames: u64,
    successful_allocations: u64,
    successful_releases: u64,
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
impl PhysicalFrameRuntimeTelemetry {
    pub const fn current_allocated_frames(self) -> u64 {
        self.current_allocated_frames
    }

    pub const fn peak_allocated_frames(self) -> u64 {
        self.peak_allocated_frames
    }

    pub const fn peak_reusable_slots(self) -> usize {
        self.peak_reusable_slots
    }

    pub const fn peak_issued_frames(self) -> u64 {
        self.peak_issued_frames
    }

    pub const fn successful_allocations(self) -> u64 {
        self.successful_allocations
    }

    pub const fn successful_releases(self) -> u64 {
        self.successful_releases
    }
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
fn atomic_max_u64(target: &AtomicU64, candidate: u64) {
    let mut current = target.load(Ordering::Relaxed);
    while candidate > current {
        match target.compare_exchange_weak(current, candidate, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => break,
            Err(observed) => current = observed,
        }
    }
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
fn atomic_max_usize(target: &AtomicUsize, candidate: usize) {
    let mut current = target.load(Ordering::Relaxed);
    while candidate > current {
        match target.compare_exchange_weak(current, candidate, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => break,
            Err(observed) => current = observed,
        }
    }
}

#[cfg(feature = "qemu-runtime-memory-telemetry")]
fn atomic_saturating_increment(target: &AtomicU64) {
    let mut current = target.load(Ordering::Relaxed);
    while current < u64::MAX {
        match target.compare_exchange_weak(
            current,
            current + 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(observed) => current = observed,
        }
    }
}

impl PhysicalFrameAccounting {
    pub const fn total_frames(self) -> u64 {
        self.total_frames
    }

    pub const fn issued_frames(self) -> u64 {
        self.issued_frames
    }

    pub const fn allocated_frames(self) -> u64 {
        self.allocated_frames
    }

    /// Frames permanently retired to a named kernel owner (GATE-01
    /// active page tables). Retired frames are never reissued.
    pub const fn retained_frames(self) -> u64 {
        self.retained_frames
    }

    pub const fn reusable_frames(self) -> usize {
        self.reusable_frames
    }

    /// Frames in the PMM inventory that have never been issued.
    ///
    /// `None` indicates that the snapshot detected an issued count larger than
    /// the allocator's total inventory.
    pub const fn never_issued_frames(self) -> Option<u64> {
        self.never_issued_frames
    }

    /// Whether all allocator counters and bounded-workspace counts agree.
    pub const fn is_consistent(self) -> bool {
        self.consistent
    }

    /// Whether the snapshot is consistent and every issued frame token has
    /// been returned to the allocator.
    ///
    /// This is a PMM-token quiescence check only; platform mappings, aliases,
    /// DMA activity, and other external references must be audited separately.
    pub const fn is_quiescent(self) -> bool {
        self.consistent && self.allocated_frames == 0
    }
}

/// An owned physical-frame token.
///
/// This token is deliberately not `Copy` or `Clone`. Returning it to the
/// allocator consumes the token, preventing ordinary safe Rust code from
/// releasing the same token twice.
#[must_use = "a physical frame remains allocated until returned to its allocator"]
#[derive(Debug, PartialEq, Eq)]
pub struct PhysicalFrame<'a> {
    start_address: u64,
    allocator_id: usize,
    _lifetime: PhantomData<&'a PhysicalMemoryDomainOwner>,
}

impl<'a> PhysicalFrame<'a> {
    pub const fn start_address(&self) -> u64 {
        self.start_address
    }
}

/// Errors detected while preparing or using the physical-frame allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAllocatorError {
    InvalidFrameSize,
    InvalidMemoryRegion,
    InvalidReservationSource,
    AddressOverflow,
    FrameCountOverflow,
    NoAllocatableFrames,
    InvalidFrameAddress,
    FrameNotAllocatable,
    FrameReserved,
    FrameNotIssued,
    FrameNotAllocated,
    FrameAlreadyFree,
    FrameFromDifferentAllocator,
    AllocatorIdExhausted,
    PhysicalMemoryDomainAlreadyClaimed,
    FreeStorageFull,
}

impl FrameAllocatorError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidFrameSize => "frame size must be a non-zero power of two",
            Self::InvalidMemoryRegion => "memory-region source returned an invalid entry",
            Self::InvalidReservationSource => "memory-reservation source is invalid, unordered, or has frame-level owner conflicts",
            Self::AddressOverflow => "physical memory range overflows the address space",
            Self::FrameCountOverflow => "physical frame count overflows",
            Self::NoAllocatableFrames => "memory map contains no unreserved allocatable frames",
            Self::InvalidFrameAddress => "physical frame address is zero or misaligned",
            Self::FrameNotAllocatable => "physical frame is outside allocatable memory",
            Self::FrameReserved => "physical frame overlaps an active memory reservation",
            Self::FrameNotIssued => "physical frame was not issued by this allocator",
            Self::FrameNotAllocated => "physical frame is not currently allocated",
            Self::FrameAlreadyFree => "physical frame is already in the reuse workspace",
            Self::FrameFromDifferentAllocator => "physical frame belongs to a different allocator",
            Self::AllocatorIdExhausted => "physical-frame allocator identity space is exhausted",
            Self::PhysicalMemoryDomainAlreadyClaimed => "physical-memory domain owner has already issued its exclusive claim",
            Self::FreeStorageFull => "frame reuse workspace is full",
        }
    }
}

/// A failed release returns the original ownership token to the caller.
#[must_use = "handle the failed release and retain its returned frame token"]
#[derive(Debug)]
pub struct FrameFreeError<'a> {
    reason: FrameAllocatorError,
    frame: PhysicalFrame<'a>,
}

impl<'a> FrameFreeError<'a> {
    pub const fn reason(&self) -> FrameAllocatorError {
        self.reason
    }

    pub fn into_frame(self) -> PhysicalFrame<'a> {
        self.frame
    }
}

/// One-shot authority for claiming an independently assigned physical-memory domain.
///
/// The platform/boot layer retains one owner for each independently assigned
/// range while its allocator or frame tokens exist. Separate owners may be
/// used for explicitly partitioned, non-overlapping subdomains; overlapping
/// owners remain an unsafe caller error at `PhysicalMemoryDomain::claim_exclusive`.
/// The atomic claim bit prevents the same owner from issuing two domain claims.
#[must_use = "retain the one-shot owner while its allocator or frame tokens exist"]
pub struct PhysicalMemoryDomainOwner {
    claimed: AtomicBool,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    peak_allocated_frames: AtomicU64,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    current_allocated_frames: AtomicU64,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    peak_reusable_slots: AtomicUsize,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    peak_issued_frames: AtomicU64,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    successful_allocations: AtomicU64,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    successful_releases: AtomicU64,
}

impl PhysicalMemoryDomainOwner {
    /// Create a fresh one-shot claim authority. Use separate owners only for
    /// explicitly partitioned, non-overlapping physical-memory ranges.
    pub const fn new() -> Self {
        Self {
            claimed: AtomicBool::new(false),
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            peak_allocated_frames: AtomicU64::new(0),
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            current_allocated_frames: AtomicU64::new(0),
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            peak_reusable_slots: AtomicUsize::new(0),
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            peak_issued_frames: AtomicU64::new(0),
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            successful_allocations: AtomicU64::new(0),
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            successful_releases: AtomicU64::new(0),
        }
    }

    /// Whether this owner currently retains its one-shot physical-domain claim.
    pub fn is_claimed(&self) -> bool {
        self.claimed.load(Ordering::Acquire)
    }

    /// Return cumulative PMM high-water telemetry for this physical domain.
    ///
    /// The counters are compiled only into explicit QEMU validation builds.
    /// They remain attached to the domain owner across reversible PMM
    /// reconstruction, so a fallback does not erase earlier observations.
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    pub fn runtime_telemetry_snapshot(&self) -> PhysicalFrameRuntimeTelemetry {
        PhysicalFrameRuntimeTelemetry {
            current_allocated_frames: self.current_allocated_frames.load(Ordering::Relaxed),
            peak_allocated_frames: self.peak_allocated_frames.load(Ordering::Relaxed),
            peak_reusable_slots: self.peak_reusable_slots.load(Ordering::Relaxed),
            peak_issued_frames: self.peak_issued_frames.load(Ordering::Relaxed),
            successful_allocations: self.successful_allocations.load(Ordering::Relaxed),
            successful_releases: self.successful_releases.load(Ordering::Relaxed),
        }
    }

    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    fn record_allocation(&self, allocated_frames: u64, issued_frames: u64, reusable_slots: usize) {
        self.current_allocated_frames
            .store(allocated_frames, Ordering::Relaxed);
        atomic_max_u64(&self.peak_allocated_frames, allocated_frames);
        atomic_max_u64(&self.peak_issued_frames, issued_frames);
        atomic_max_usize(&self.peak_reusable_slots, reusable_slots);
        atomic_saturating_increment(&self.successful_allocations);
    }

    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    fn record_release(&self, allocated_frames: u64, reusable_slots: usize) {
        self.current_allocated_frames
            .store(allocated_frames, Ordering::Relaxed);
        atomic_max_u64(&self.peak_allocated_frames, allocated_frames);
        atomic_max_usize(&self.peak_reusable_slots, reusable_slots);
        atomic_saturating_increment(&self.successful_releases);
    }
}

/// A linear claim to one exclusively owned physical-memory domain.
///
/// The value is intentionally neither `Copy` nor `Clone`. It owns the
/// normalized memory-map source and must be consumed by exactly one
/// `PhysicalFrameAllocator`. The owner reference is retained by the allocator
/// and every issued frame token, so it cannot be dropped while either exists.
#[must_use = "an exclusive physical-memory domain must be consumed by one allocator"]
pub struct PhysicalMemoryDomain<'a, S: MemoryRegionSource> {
    memory_map: Option<S>,
    owner: &'a PhysicalMemoryDomainOwner,
    transferred: AtomicBool,
}

impl<'a, S: MemoryRegionSource> PhysicalMemoryDomain<'a, S> {
    /// Claim the allocatable physical ranges described by `memory_map`.
    ///
    /// # Safety
    /// The caller must guarantee that every allocatable physical range exposed
    /// by `memory_map` is exclusively assigned to this owner and that no other
    /// `PhysicalMemoryDomainOwner` or live allocator can issue frames from any
    /// overlapping range. Separate owners are permitted only for explicitly
    /// partitioned, non-overlapping subdomains; this type does not track ranges
    /// and cannot enforce that partition. The source must be stable, validated,
    /// address-ordered, and non-overlapping. Any physical aliases or
    /// platform-specific exclusions must be represented by the reservation
    /// source supplied to the allocator, or the source must be an explicitly
    /// carved-out subdomain whose exclusive ownership is independently proven.
    ///
    /// The owner rejects a second claim made through the same value. The
    /// returned non-cloneable domain is consumed by one allocator; the owner
    /// remains claimed for its lifetime and is borrowed by every frame token.
    pub unsafe fn claim_exclusive(
        owner: &'a PhysicalMemoryDomainOwner,
        memory_map: S,
    ) -> Result<Self, FrameAllocatorError> {
        owner
            .claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| FrameAllocatorError::PhysicalMemoryDomainAlreadyClaimed)?;
        Ok(Self {
            memory_map: Some(memory_map),
            owner,
            transferred: AtomicBool::new(false),
        })
    }
}

impl<S: MemoryRegionSource> Drop for PhysicalMemoryDomain<'_, S> {
    fn drop(&mut self) {
        // A failed allocator construction must not permanently consume the
        // one-shot owner. Once transferred to an allocator, the claim is
        // intentionally permanent for the owner's lifetime.
        if !self.transferred.load(Ordering::Acquire) {
            self.owner.claimed.store(false, Ordering::Release);
        }
    }
}

/// An allocation-free physical-frame allocator with bounded reuse.
///
/// `free_storage` is caller-owned metadata storage. Its length determines how
/// many released frames can be held for reuse. If it is full, `free_frame`
/// returns the still-owned frame token alongside `FreeStorageFull`.
///
/// When supplied, `reservations` is an immutable, base-address-ordered list of
/// physical byte ranges. The allocator excludes the union of those ranges,
/// rounding every overlap outward to the allocator's frame size. Nested claims
/// by the same owner do not double-subtract capacity; conflicting-owner claims
/// are rejected during validation.
///
/// The allocator returns physical addresses only. It does not map, clear,
/// dereference, or reclaim the memory it manages. Its memory-map source arrives
/// through a consumed `PhysicalMemoryDomain`; safe code cannot clone that claim
/// into a second allocator. The owner borrow is also carried by every frame
/// token, so the one-shot owner cannot be dropped while issued frames exist.
pub struct PhysicalFrameAllocator<'a, S: MemoryRegionSource> {
    memory_map: S,
    reservations: Option<&'a dyn MemoryReservationSource>,
    frame_size: FrameSize,
    region_index: usize,
    next_address: u64,
    total_frames: u64,
    reserved_frames: u64,
    usable_frames: u64,
    reclaimed_bootloader_frames: u64,
    bootloader_reserved_frames: u64,
    issued_frames: u64,
    allocated_frames: u64,
    retained_frames: u64,
    excluded_addresses: &'a [u64],
    free_storage: &'a mut [u64],
    free_count: usize,
    allocator_id: usize,
    _domain_owner: &'a PhysicalMemoryDomainOwner,
}

impl<'a, S: MemoryRegionSource> PhysicalFrameAllocator<'a, S> {
    /// Prepare the allocator using regions explicitly classified as allocatable.
    ///
    /// In normal kernel boot, only `Usable` regions are supplied directly;
    /// `ReclaimedBootloader` regions are introduced by the verified reclaim map.
    /// The exclusive domain is consumed, so it cannot be reused to construct a
    /// second allocator.
    pub fn new(
        domain: PhysicalMemoryDomain<'a, S>,
        frame_size: FrameSize,
        free_storage: &'a mut [u64],
    ) -> Result<Self, FrameAllocatorError> {
        Self::new_inner(domain, frame_size, free_storage, None)
    }

    /// Prepare the allocator while excluding all active reservation ranges.
    /// The exclusive domain and its normalized memory-map source are consumed
    /// by this allocator.
    pub fn new_with_reservations(
        domain: PhysicalMemoryDomain<'a, S>,
        frame_size: FrameSize,
        free_storage: &'a mut [u64],
        reservations: &'a dyn MemoryReservationSource,
    ) -> Result<Self, FrameAllocatorError> {
        Self::new_inner(domain, frame_size, free_storage, Some(reservations))
    }

    fn new_inner(
        mut domain: PhysicalMemoryDomain<'a, S>,
        frame_size: FrameSize,
        free_storage: &'a mut [u64],
        reservations: Option<&'a dyn MemoryReservationSource>,
    ) -> Result<Self, FrameAllocatorError> {
        let memory_map = domain
            .memory_map
            .as_ref()
            .ok_or(FrameAllocatorError::PhysicalMemoryDomainAlreadyClaimed)?;
        let size = frame_size.bytes();
        validate_reservations(reservations, size)?;

        let mut total_frames = 0u64;
        let mut total_reserved_frames = 0u64;
        let mut usable_frames = 0u64;
        let mut reclaimed_bootloader_frames = 0u64;
        let mut bootloader_reserved_frames = 0u64;
        let mut previous_end = 0u64;

        for index in 0..memory_map.region_count() {
            let region = memory_map
                .region_at(index)
                .ok_or(FrameAllocatorError::InvalidMemoryRegion)?;

            if region.length == 0 {
                return Err(FrameAllocatorError::InvalidMemoryRegion);
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;

            if index > 0 && region.base < previous_end {
                return Err(FrameAllocatorError::InvalidMemoryRegion);
            }
            previous_end = region_end;

            if !region.kind.is_allocatable() {
                continue;
            }

            let start = align_up(region.base.max(size), size)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let end = align_down(region_end, size);
            if start >= end {
                continue;
            }

            let region_frames = (end - start) / size;
            let reserved_in_region = count_reserved_frames(start, end, size, reservations)?;
            let allocatable_frames = region_frames
                .checked_sub(reserved_in_region)
                .ok_or(FrameAllocatorError::InvalidReservationSource)?;
            total_reserved_frames = total_reserved_frames
                .checked_add(reserved_in_region)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;
            total_frames = total_frames
                .checked_add(allocatable_frames)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;
            if region.kind.is_reclaimed_bootloader() {
                reclaimed_bootloader_frames = reclaimed_bootloader_frames
                    .checked_add(allocatable_frames)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;
                bootloader_reserved_frames = bootloader_reserved_frames
                    .checked_add(reserved_in_region)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;
            } else {
                usable_frames = usable_frames
                    .checked_add(allocatable_frames)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;
            }
        }

        if total_frames == 0 {
            return Err(FrameAllocatorError::NoAllocatableFrames);
        }

        let allocator_id = next_allocator_id()?;
        let memory_map = domain
            .memory_map
            .take()
            .ok_or(FrameAllocatorError::PhysicalMemoryDomainAlreadyClaimed)?;
        let domain_owner = domain.owner;
        domain.transferred.store(true, Ordering::Release);

        Ok(Self {
            memory_map,
            reservations,
            frame_size,
            region_index: 0,
            next_address: 0,
            total_frames,
            reserved_frames: total_reserved_frames,
            usable_frames,
            reclaimed_bootloader_frames,
            bootloader_reserved_frames,
            issued_frames: 0,
            allocated_frames: 0,
            retained_frames: 0,
            excluded_addresses: &[],
            free_storage,
            free_count: 0,
            allocator_id,
            _domain_owner: domain_owner,
        })
    }

    /// Allocate a physical frame, preferring a previously released frame.
    ///
    /// Returns `Ok(None)` when every eligible frame has been issued and none
    /// is waiting in the reuse workspace.
    pub fn allocate_frame(&mut self) -> Result<Option<PhysicalFrame<'a>>, FrameAllocatorError> {
        if self.free_count > 0 {
            let address = self.free_storage[self.free_count - 1];
            let allocated_frames = self
                .allocated_frames
                .checked_add(1)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;

            self.free_count -= 1;
            self.allocated_frames = allocated_frames;
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            self._domain_owner.record_allocation(
                self.allocated_frames,
                self.issued_frames,
                self.free_count,
            );

            return Ok(Some(PhysicalFrame {
                start_address: address,
                allocator_id: self.allocator_id,
                _lifetime: PhantomData,
            }));
        }

        if self.issued_frames >= self.total_frames {
            return Ok(None);
        }

        let size = self.frame_size.bytes();

        while self.region_index < self.memory_map.region_count() {
            let region = self
                .memory_map
                .region_at(self.region_index)
                .ok_or(FrameAllocatorError::InvalidMemoryRegion)?;

            if !region.kind.is_allocatable() {
                self.region_index += 1;
                self.next_address = 0;
                continue;
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;

            let start = align_up(region.base.max(size), size)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let end = align_down(region_end, size);
            let mut candidate = if self.next_address == 0 {
                start
            } else {
                self.next_address.max(start)
            };

            candidate = skip_reserved_candidate(candidate, end, size, self.reservations)?;
            while candidate < end && self.excluded_addresses.contains(&candidate) {
                candidate = match candidate.checked_add(size) {
                    Some(next) => next,
                    None => break,
                };
                candidate = skip_reserved_candidate(candidate, end, size, self.reservations)?;
            }

            if candidate < end {
                let next_address = candidate
                    .checked_add(size)
                    .ok_or(FrameAllocatorError::AddressOverflow)?;
                let issued_frames = self
                    .issued_frames
                    .checked_add(1)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;
                let allocated_frames = self
                    .allocated_frames
                    .checked_add(1)
                    .ok_or(FrameAllocatorError::FrameCountOverflow)?;

                self.next_address = next_address;
                self.issued_frames = issued_frames;
                self.allocated_frames = allocated_frames;
                #[cfg(feature = "qemu-runtime-memory-telemetry")]
                self._domain_owner.record_allocation(
                    self.allocated_frames,
                    self.issued_frames,
                    self.free_count,
                );

                return Ok(Some(PhysicalFrame {
                    start_address: candidate,
                    allocator_id: self.allocator_id,
                    _lifetime: PhantomData,
                }));
            }

            self.region_index += 1;
            self.next_address = 0;
        }

        Ok(None)
    }

    /// Validate that `frame` is a currently allocated token issued by this
    /// allocator. This does not release, map, clear, or dereference the frame.
    pub fn validate_owned_frame(
        &self,
        frame: &PhysicalFrame<'_>,
    ) -> Result<(), FrameAllocatorError> {
        if frame.allocator_id != self.allocator_id {
            return Err(FrameAllocatorError::FrameFromDifferentAllocator);
        }

        let address = frame.start_address;
        if address == 0 || !address.is_multiple_of(self.frame_size.bytes()) {
            return Err(FrameAllocatorError::InvalidFrameAddress);
        }

        self.validate_issued_frame(address)?;
        if self.free_storage[..self.free_count].contains(&address) {
            return Err(FrameAllocatorError::FrameAlreadyFree);
        }

        Ok(())
    }

    /// Number of additional released frames that fit in the bounded reuse
    /// workspace without overwriting existing entries.
    pub const fn free_storage_remaining(&self) -> usize {
        self.free_storage.len() - self.free_count
    }

    /// Return an owned frame token to this allocator for later reuse.
    ///
    /// On failure, the original token is returned inside `FrameFreeError`.
    /// The caller must only release a frame when it has stopped using the
    /// frame and removed every mapping or alias to it.
    pub fn free_frame(&mut self, frame: PhysicalFrame<'a>) -> Result<(), FrameFreeError<'a>> {
        let address = frame.start_address;

        if frame.allocator_id != self.allocator_id {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::FrameFromDifferentAllocator,
                frame,
            });
        }

        if address == 0 || !address.is_multiple_of(self.frame_size.bytes()) {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::InvalidFrameAddress,
                frame,
            });
        }

        match self.validate_issued_frame(address) {
            Ok(()) => {}
            Err(reason) => return Err(FrameFreeError { reason, frame }),
        }

        if self.free_storage[..self.free_count].contains(&address) {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::FrameAlreadyFree,
                frame,
            });
        }

        if self.free_count >= self.free_storage.len() {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::FreeStorageFull,
                frame,
            });
        }

        let allocated_frames = match self.allocated_frames.checked_sub(1) {
            Some(count) => count,
            None => {
                return Err(FrameFreeError {
                    reason: FrameAllocatorError::FrameNotAllocated,
                    frame,
                });
            }
        };

        self.free_storage[self.free_count] = address;
        self.free_count += 1;
        self.allocated_frames = allocated_frames;
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        self._domain_owner
            .record_release(self.allocated_frames, self.free_count);
        Ok(())
    }

    /// Permanently retire an owned frame to a named kernel owner
    /// (GATE-01: live page-table frames of the activated root).
    /// The frame is never reissued and never enters the reuse
    /// workspace; accounting moves it from allocated to retained.
    /// The caller must exclude the frame from every later allocator
    /// (Buddy reserve-exact) before that allocator can allocate.
    #[inline(never)]
    pub fn retire_frame(&mut self, frame: PhysicalFrame<'a>) -> Result<u64, FrameFreeError<'a>> {
        let address = frame.start_address;
        if let Err(reason) = self.validate_owned_frame(&frame) {
            return Err(FrameFreeError { reason, frame });
        }
        let allocated_frames = match self.allocated_frames.checked_sub(1) {
            Some(count) => count,
            None => {
                return Err(FrameFreeError {
                    reason: FrameAllocatorError::FrameNotAllocated,
                    frame,
                });
            }
        };
        let retained_frames = match self.retained_frames.checked_add(1) {
            Some(count) => count,
            None => {
                return Err(FrameFreeError {
                    reason: FrameAllocatorError::FrameCountOverflow,
                    frame,
                });
            }
        };
        self.allocated_frames = allocated_frames;
        self.retained_frames = retained_frames;
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        self._domain_owner
            .record_release(self.allocated_frames, self.free_count);
        Ok(address)
    }

    pub const fn retained_frames(&self) -> u64 {
        self.retained_frames
    }

    /// Exclude exact frame addresses from issuance (GATE-01 fallback
    /// PMM must never reissue live page-table frames). Only valid
    /// before any frame has been issued.
    #[inline(never)]
    pub fn set_excluded_addresses(&mut self, addresses: &'a [u64]) -> bool {
        if self.issued_frames != 0 || !self.excluded_addresses.is_empty() {
            return false;
        }
        self.excluded_addresses = addresses;
        true
    }

    fn validate_issued_frame(&self, address: u64) -> Result<(), FrameAllocatorError> {
        let size = self.frame_size.bytes();
        let frame_end = address
            .checked_add(size)
            .ok_or(FrameAllocatorError::InvalidFrameAddress)?;

        if range_is_reserved(address, frame_end, self.reservations)? {
            return Err(FrameAllocatorError::FrameReserved);
        }

        for index in 0..self.memory_map.region_count() {
            let region = self
                .memory_map
                .region_at(index)
                .ok_or(FrameAllocatorError::InvalidMemoryRegion)?;

            if !region.kind.is_allocatable() {
                continue;
            }

            let region_end = region
                .base
                .checked_add(region.length)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let start = align_up(region.base.max(size), size)
                .ok_or(FrameAllocatorError::AddressOverflow)?;
            let end = align_down(region_end, size);

            if address < start || frame_end > end {
                continue;
            }

            let was_issued = index < self.region_index
                || (index == self.region_index
                    && self.next_address != 0
                    && address < self.next_address);

            return if was_issued {
                Ok(())
            } else {
                Err(FrameAllocatorError::FrameNotIssued)
            };
        }

        Err(FrameAllocatorError::FrameNotAllocatable)
    }

    /// Consume a quiescent PMM and return its exclusive physical-domain claim.
    ///
    /// The returned domain retains the original memory-map source, reservation
    /// source, frame size, and exclusive owner claim. It can be used to plan the
    /// same allocatable ranges before a later allocator is constructed.
    ///
    /// If the accounting is inconsistent or any PMM-issued frame token remains
    /// outstanding, the original allocator is returned inside
    /// `PhysicalFrameHandoffFailure` so the caller can recover and retry.
    ///
    /// # Safety
    /// The caller must independently ensure that no competing allocator, CPU
    /// client, shared-frame reference, DMA operation, device access, pin, or
    /// other external user can access the transferred ranges during or after
    /// handoff. A validated mapping such as the active HHDM may remain only as
    /// the deliberately retained access path for the receiving allocator; all
    /// accesses through it must be serialized by that allocator's owner, and
    /// no other alias may be dereferenced concurrently. The PMM accounting
    /// check proves only that no PMM-issued `PhysicalFrame` token remains with
    /// a caller; it cannot inspect mappings or device references. The caller
    /// must also keep the returned domain alive for every allocator and token
    /// later constructed over its ranges.
    pub unsafe fn into_handoff_domain(
        self,
    ) -> Result<PhysicalMemoryHandoffDomain<'a, S>, PhysicalFrameHandoffFailure<'a, S>> {
        let accounting = self.accounting_snapshot();
        if !accounting.is_consistent() {
            return Err(PhysicalFrameHandoffFailure {
                reason: PhysicalFrameHandoffError::AccountingInconsistent,
                allocator: self,
            });
        }
        if !accounting.is_quiescent() {
            return Err(PhysicalFrameHandoffFailure {
                reason: PhysicalFrameHandoffError::OutstandingFrameTokens {
                    count: accounting.allocated_frames(),
                },
                allocator: self,
            });
        }

        let Self {
            memory_map,
            reservations,
            frame_size,
            _domain_owner,
            ..
        } = self;
        let domain = PhysicalMemoryDomain {
            memory_map: Some(memory_map),
            owner: _domain_owner,
            transferred: AtomicBool::new(false),
        };

        Ok(PhysicalMemoryHandoffDomain {
            domain,
            reservations,
            frame_size,
            accounting,
            zone_claim_set_active: AtomicBool::new(false),
        })
    }

    /// Capture the allocator's current token and reuse-workspace accounting.
    ///
    /// The snapshot is read-only and does not change allocator state. It is
    /// intended for diagnostics and for checking the PMM-token quiescence
    /// precondition used by `into_handoff_domain`. It does not audit external
    /// mappings, aliases, DMA activity, or device references.
    pub fn accounting_snapshot(&self) -> PhysicalFrameAccounting {
        let reusable_as_u64 = u64::try_from(self.free_count).ok();
        let never_issued_frames = self.total_frames.checked_sub(self.issued_frames);
        let accounted_issued_frames = reusable_as_u64.and_then(|reusable| {
            self.allocated_frames
                .checked_add(reusable)
                .and_then(|count| count.checked_add(self.retained_frames))
        });
        let consistent = self.free_count <= self.free_storage.len()
            && self.issued_frames <= self.total_frames
            && accounted_issued_frames == Some(self.issued_frames)
            && never_issued_frames.is_some();

        PhysicalFrameAccounting {
            total_frames: self.total_frames,
            issued_frames: self.issued_frames,
            allocated_frames: self.allocated_frames,
            retained_frames: self.retained_frames,
            reusable_frames: self.free_count,
            never_issued_frames,
            consistent,
        }
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    pub const fn total_frames(&self) -> u64 {
        self.total_frames
    }

    /// Number of allocatable-map frames excluded by the reservation union.
    pub const fn reserved_frames(&self) -> u64 {
        self.reserved_frames
    }

    /// Number of allocatable frames originating in Limine Usable regions.
    pub const fn usable_frames(&self) -> u64 {
        self.usable_frames
    }

    /// Number of unreserved frames admitted from BootloaderReclaimable regions.
    pub const fn reclaimed_bootloader_frames(&self) -> u64 {
        self.reclaimed_bootloader_frames
    }

    /// Number of frames in BootloaderReclaimable regions kept out of PMM by reservations.
    pub const fn bootloader_reserved_frames(&self) -> u64 {
        self.bootloader_reserved_frames
    }

    /// Number of reservation records consulted by this allocator.
    pub fn reservation_count(&self) -> usize {
        self.reservations
            .map(|source| source.reservation_count())
            .unwrap_or(0)
    }

    /// Read-only access to the uniquely owned normalized memory-map source.
    pub const fn memory_map(&self) -> &S {
        &self.memory_map
    }

    /// Number of frames currently held by callers.
    pub const fn allocated_frames(&self) -> u64 {
        self.allocated_frames
    }

    /// Number of frames available, including never-issued and reusable frames.
    pub const fn remaining_frames(&self) -> u64 {
        self.total_frames - self.allocated_frames
    }

    /// Number of released frames currently waiting in the reuse workspace.
    pub const fn reusable_frames(&self) -> usize {
        self.free_count
    }

    /// Number of distinct frames issued from the memory map so far.
    pub const fn issued_frames(&self) -> u64 {
        self.issued_frames
    }
}

/// Why a physical-memory handoff could not be prepared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicalFrameHandoffError {
    /// The PMM counters or bounded reuse workspace do not agree.
    AccountingInconsistent,
    /// One or more PMM-issued frame tokens are still held by callers.
    OutstandingFrameTokens { count: u64 },
}

impl PhysicalFrameHandoffError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AccountingInconsistent => {
                "physical-frame accounting is inconsistent; ownership handoff refused"
            }
            Self::OutstandingFrameTokens { .. } => {
                "outstanding physical-frame tokens prevent ownership handoff"
            }
        }
    }
}

/// A failed handoff that preserves the original PMM for recovery or retry.
#[must_use = "recover the allocator from a failed physical-memory handoff"]
pub struct PhysicalFrameHandoffFailure<'a, S: MemoryRegionSource> {
    reason: PhysicalFrameHandoffError,
    allocator: PhysicalFrameAllocator<'a, S>,
}

impl<S: MemoryRegionSource> core::fmt::Debug for PhysicalFrameHandoffFailure<'_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("PhysicalFrameHandoffFailure")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

impl<'a, S: MemoryRegionSource> PhysicalFrameHandoffFailure<'a, S> {
    pub const fn reason(&self) -> PhysicalFrameHandoffError {
        self.reason
    }

    /// Recover the unchanged allocator after a refused handoff.
    pub fn into_allocator(self) -> PhysicalFrameAllocator<'a, S> {
        self.allocator
    }
}

/// Exclusive physical-domain claim returned after PMM token quiescence.
///
/// This value owns the same one-shot domain claim previously held by the PMM.
/// It preserves the memory-map and reservation sources so zone plans can be
/// regenerated from the exact inventory. Dropping an uncommitted handoff
/// releases the claim. After a successful domain-bound Buddy construction, the
/// owner claim is permanently committed and dropping this value does not
/// reopen the physical ranges.
///
/// This is a domain handoff, not a Buddy allocator and not proof that platform
/// mappings or device references were removed. Those obligations are part of
/// the unsafe contract on `PhysicalFrameAllocator::into_handoff_domain`.
#[must_use = "retain the exclusive physical-domain claim while planning or using its memory"]
pub struct PhysicalMemoryHandoffDomain<'a, S: MemoryRegionSource> {
    domain: PhysicalMemoryDomain<'a, S>,
    reservations: Option<&'a dyn MemoryReservationSource>,
    frame_size: FrameSize,
    accounting: PhysicalFrameAccounting,
    // At most one validated claim set may exist for this domain. Once a Buddy
    // zone is successfully constructed, the set remains permanently consumed.
    zone_claim_set_active: AtomicBool,
}

impl<S: MemoryRegionSource> core::fmt::Debug for PhysicalMemoryHandoffDomain<'_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("PhysicalMemoryHandoffDomain")
            .field("frame_size", &self.frame_size)
            .field("accounting", &self.accounting)
            .field("reservation_count", &self.reservation_count())
            .field(
                "buddy_claim_set_active",
                &self.zone_claim_set_active.load(Ordering::Acquire),
            )
            .finish_non_exhaustive()
    }
}

impl<'a, S: MemoryRegionSource> PhysicalMemoryHandoffDomain<'a, S> {
    pub const fn accounting(&self) -> PhysicalFrameAccounting {
        self.accounting
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    pub const fn total_frames(&self) -> u64 {
        self.accounting.total_frames()
    }

    pub fn reservation_count(&self) -> usize {
        self.reservations
            .map(|source| source.reservation_count())
            .unwrap_or(0)
    }

    /// Rebuild Buddy zone descriptors from the exact memory and reservation
    /// sources transferred out of the PMM. The operation remains descriptive:
    /// it does not construct an allocator or transfer individual zone claims.
    pub fn plan_zones(
        &self,
        max_order: u8,
        classes: MemoryZoneClassPolicy,
        output: &mut [MemoryZonePlan],
    ) -> Result<usize, MemoryZonePlanError> {
        let Some(memory_map) = self.domain.memory_map.as_ref() else {
            return Err(MemoryZonePlanError::InvalidMemoryMap);
        };
        MemoryMapZonePlanner::plan(
            memory_map,
            self.reservations,
            self.frame_size,
            max_order,
            classes,
            output,
        )
    }

    /// Validate a complete Buddy zone-plan slice against the exact memory map
    /// and reservation source transferred out of this PMM. The generated frame
    /// inventory must also equal the PMM accounting total.
    ///
    /// This is a read-only inventory audit. It does not consume plans or
    /// prevent duplicate preparation by itself. Use `claim_zone_plans` to
    /// acquire the domain-bound, single-use construction claims. Neither API
    /// proves external mapping or device quiescence; that remains part of the
    /// unsafe PMM-to-domain handoff contract.
    pub fn validate_zone_plans(
        &self,
        max_order: u8,
        classes: MemoryZoneClassPolicy,
        plans: &[MemoryZonePlan],
    ) -> Result<MemoryZonePlanSummary, MemoryZonePlanError> {
        let Some(memory_map) = self.domain.memory_map.as_ref() else {
            return Err(MemoryZonePlanError::InvalidMemoryMap);
        };
        let summary = MemoryMapZonePlanner::validate_plans(
            memory_map,
            self.reservations,
            self.frame_size,
            max_order,
            classes,
            plans,
        )?;
        if summary.frame_count() != self.accounting.total_frames() {
            return Err(MemoryZonePlanError::AccountingFrameCountMismatch {
                planned: summary.frame_count(),
                accounted: self.accounting.total_frames(),
            });
        }
        Ok(summary)
    }

    /// Return the original exclusive domain and its planning inputs when no
    /// Buddy zone claim set or committed Buddy ownership exists.
    ///
    /// This permits rollback to a new PMM before any Buddy allocator has been
    /// successfully constructed. Once a Buddy zone is constructed, the
    /// physical-domain claim is committed and this method returns `Err(self)`.
    pub fn into_domain_parts(
        self,
    ) -> Result<
        (
            PhysicalMemoryDomain<'a, S>,
            Option<&'a dyn MemoryReservationSource>,
            FrameSize,
            PhysicalFrameAccounting,
        ),
        Self,
    > {
        if self.zone_claim_set_active.load(Ordering::Acquire)
            || self.domain.transferred.load(Ordering::Acquire)
        {
            return Err(self);
        }
        let Self {
            domain,
            reservations,
            frame_size,
            accounting,
            ..
        } = self;
        Ok((domain, reservations, frame_size, accounting))
    }

    /// Validate a complete source-derived plan set and reserve an exclusive,
    /// single-use claim workspace for constructing Buddy allocators.
    ///
    /// The caller must provide one zero-initialized `AtomicUsize` bitset. The
    /// workspace is mutably borrowed for the claim-set lifetime, so no other
    /// safe caller can reset or alter claim bits while claims are active.
    /// Only one claim set may exist for a domain. Individual plans can be
    /// claimed once; preparation alone does not commit the domain. A prepared
    /// allocator may be audited and dropped to release its claim. Explicit
    /// `commit` permanently transfers the domain to Buddy ownership. Failed
    /// preparation releases that plan's claim and permits retry.
    pub fn claim_zone_plans<'set>(
        &'set self,
        max_order: u8,
        classes: MemoryZoneClassPolicy,
        plans: &'set [MemoryZonePlan],
        claim_words: &'set mut [AtomicUsize],
    ) -> Result<BuddyZonePlanClaimSet<'set, 'a, S>, BuddyZoneClaimError> {
        if plans.is_empty() {
            return Err(BuddyZoneClaimError::EmptyPlanSet);
        }
        let summary = self
            .validate_zone_plans(max_order, classes, plans)
            .map_err(BuddyZoneClaimError::PlanValidation)?;
        let required_words = summary
            .required_claim_words()
            .ok_or(BuddyZoneClaimError::WorkspaceSizeOverflow)?;
        if claim_words.len() < required_words {
            return Err(BuddyZoneClaimError::ClaimWorkspaceTooSmall {
                required: required_words,
                provided: claim_words.len(),
            });
        }
        if claim_words
            .iter()
            .any(|word| word.load(Ordering::Acquire) != 0)
        {
            return Err(BuddyZoneClaimError::ClaimWorkspaceNotEmpty);
        }
        if self.domain.transferred.load(Ordering::Acquire) {
            return Err(BuddyZoneClaimError::ClaimSetAlreadyActive);
        }
        self.zone_claim_set_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| BuddyZoneClaimError::ClaimSetAlreadyActive)?;

        let claim_words: &'set [AtomicUsize] = claim_words;
        Ok(BuddyZonePlanClaimSet {
            domain: self,
            plans,
            claim_words,
            summary,
        })
    }
}

/// Errors returned while acquiring an exclusive claim for a validated Buddy
/// zone plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuddyZoneClaimError {
    EmptyPlanSet,
    PlanValidation(MemoryZonePlanError),
    WorkspaceSizeOverflow,
    ClaimWorkspaceTooSmall { required: usize, provided: usize },
    ClaimWorkspaceNotEmpty,
    ClaimSetAlreadyActive,
    PlanIndexOutOfRange { index: usize, plan_count: usize },
    PlanAlreadyClaimed { index: usize },
}

impl BuddyZoneClaimError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyPlanSet => "a Buddy zone claim set requires at least one validated plan",
            Self::PlanValidation(_) => "Buddy zone plans failed source-derived validation",
            Self::WorkspaceSizeOverflow => "Buddy zone claim workspace size overflowed",
            Self::ClaimWorkspaceTooSmall { .. } => "Buddy zone claim workspace is too small",
            Self::ClaimWorkspaceNotEmpty => "Buddy zone claim workspace must be zero-initialized",
            Self::ClaimSetAlreadyActive => {
                "this physical-memory domain already has an active or committed Buddy claim set"
            }
            Self::PlanIndexOutOfRange { .. } => {
                "Buddy zone plan index is outside the validated plan set"
            }
            Self::PlanAlreadyClaimed { .. } => "Buddy zone plan has already been claimed",
        }
    }
}

/// Exclusive claim set for one exact, source-validated Buddy plan slice.
///
/// The set owns the domain's claim-set gate and borrows its bitset mutably for
/// its entire lifetime. Distinct plan indices may be claimed concurrently;
/// the atomic bitset rejects duplicate claims for the same plan. Preparation
/// keeps a plan claim reversible; only explicit allocator commit transfers
/// physical-domain ownership to Buddy.
#[must_use = "retain the exclusive Buddy zone claim set while constructing and using its claimed allocators"]
pub struct BuddyZonePlanClaimSet<'set, 'source, S: MemoryRegionSource> {
    domain: &'set PhysicalMemoryHandoffDomain<'source, S>,
    plans: &'set [MemoryZonePlan],
    claim_words: &'set [AtomicUsize],
    summary: MemoryZonePlanSummary,
}

impl<'set, 'source, S: MemoryRegionSource> BuddyZonePlanClaimSet<'set, 'source, S> {
    pub const fn summary(&self) -> MemoryZonePlanSummary {
        self.summary
    }

    pub const fn plan_count(&self) -> usize {
        self.plans.len()
    }

    /// Acquire the exclusive construction claim for one plan index.
    pub fn claim<'claim>(
        &'claim self,
        index: usize,
    ) -> Result<BuddyZonePlanClaim<'claim, 'set, 'source, S>, BuddyZoneClaimError> {
        let Some(plan) = self.plans.get(index).copied() else {
            return Err(BuddyZoneClaimError::PlanIndexOutOfRange {
                index,
                plan_count: self.plans.len(),
            });
        };
        let bits_per_word = usize::BITS as usize;
        let word_index = index / bits_per_word;
        let mask = 1usize << (index % bits_per_word);
        let word = &self.claim_words[word_index];
        let previous = word.fetch_or(mask, Ordering::AcqRel);
        if previous & mask != 0 {
            return Err(BuddyZoneClaimError::PlanAlreadyClaimed { index });
        }
        Ok(BuddyZonePlanClaim {
            set: self,
            plan,
            plan_index: index,
            word,
            mask,
            release_on_drop: true,
        })
    }

    /// Number of plan indices currently claimed or permanently committed.
    pub fn claimed_count(&self) -> usize {
        self.claim_words
            .iter()
            .map(|word| word.load(Ordering::Acquire).count_ones() as usize)
            .sum()
    }
}

impl<S: MemoryRegionSource> Drop for BuddyZonePlanClaimSet<'_, '_, S> {
    fn drop(&mut self) {
        // Do not reopen the domain after any successful Buddy construction or
        // forgotten claim. This is intentionally fail-closed: a stale bit can
        // leak capacity, but can never authorize a second overlapping owner.
        if self
            .claim_words
            .iter()
            .all(|word| word.load(Ordering::Acquire) == 0)
        {
            self.domain
                .zone_claim_set_active
                .store(false, Ordering::Release);
        }
    }
}

/// Move-only authority to prepare one Buddy allocator from a validated plan.
#[must_use = "retain or consume the Buddy zone claim; dropping an uncommitted claim releases it"]
pub struct BuddyZonePlanClaim<'claim, 'set, 'source, S: MemoryRegionSource> {
    set: &'claim BuddyZonePlanClaimSet<'set, 'source, S>,
    plan: MemoryZonePlan,
    plan_index: usize,
    word: &'claim AtomicUsize,
    mask: usize,
    release_on_drop: bool,
}

impl<'claim, 'set, 'source, S: MemoryRegionSource> BuddyZonePlanClaim<'claim, 'set, 'source, S> {
    pub const fn plan(&self) -> MemoryZonePlan {
        self.plan
    }

    /// Construct and audit a domain-bound Buddy allocator without committing
    /// the physical-memory domain to Buddy ownership.
    ///
    /// The returned prepared allocator retains this plan's exclusive claim.
    /// Dropping it releases the claim bit, so the handoff domain can still be
    /// restored to a PMM while no prepared or committed Buddy allocator exists.
    /// A crate-internal batch manager may commit prepared zones only after the
    /// complete multi-zone set has been prepared and audited successfully.
    pub fn prepare_buddy_allocator<'workspace>(
        self,
        free_blocks: &'workspace mut [BuddyFreeBlockSlot],
        allocation_bitmap: &'workspace mut [u64],
    ) -> Result<
        PreparedClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>,
        BuddyAllocatorError,
    > {
        let frame_size = self.set.domain.frame_size;
        // SAFETY: the plan was replay-validated against the domain's exact map
        // and reservations. The one-shot domain owner excludes another safe
        // claim, and this claim bit excludes a duplicate plan construction.
        // The caller established external CPU/device quiescence at the unsafe
        // PMM-to-domain handoff. The mutable metadata slices are dedicated to
        // this prepared allocator's lifetime.
        let allocator = unsafe {
            self.plan
                .into_buddy_allocator(frame_size, free_blocks, allocation_bitmap)?
        };
        Ok(PreparedClaimedBuddyAllocator {
            allocator,
            claim: self,
        })
    }

    /// Construct a domain-bound Buddy allocator and immediately commit the
    /// physical-memory domain to Buddy ownership.
    ///
    /// This single-zone convenience API preserves the original behavior.
    /// Multi-zone boot activation should prepare and audit every zone first,
    /// then commit only after the complete set is known to be constructible.
    pub fn into_buddy_allocator<'workspace>(
        self,
        free_blocks: &'workspace mut [BuddyFreeBlockSlot],
        allocation_bitmap: &'workspace mut [u64],
    ) -> Result<ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>, BuddyAllocatorError>
    {
        let prepared = self.prepare_buddy_allocator(free_blocks, allocation_bitmap)?;
        Ok(prepared.commit())
    }
}

/// A constructed Buddy zone that has not yet committed its physical-memory
/// domain claim. Dropping this value releases its single-use plan claim.
#[must_use = "drop an uncommitted prepared Buddy allocator to release its zone claim"]
pub struct PreparedClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S: MemoryRegionSource> {
    allocator: BuddyAllocator<'workspace>,
    claim: BuddyZonePlanClaim<'claim, 'set, 'source, S>,
}

impl<'claim, 'set, 'workspace, 'source, S: MemoryRegionSource>
    PreparedClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>
{
    pub const fn plan(&self) -> MemoryZonePlan {
        self.claim.plan
    }

    /// Audit the prepared allocator without committing domain ownership.
    pub fn audit(&self) -> Result<BuddyAccounting, BuddyAuditError> {
        self.allocator.audit()
    }

    /// Convert this prepared zone into a claimed allocator without publishing
    /// the domain-wide ownership transfer. Only the batch manager may use this
    /// while it is building the complete committed output slice.
    fn commit_for_batch(self) -> ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S> {
        let Self {
            allocator,
            mut claim,
        } = self;
        claim.release_on_drop = false;
        ClaimedBuddyAllocator { allocator, claim }
    }

    /// Permanently commit this single prepared zone to Buddy ownership.
    ///
    /// Multi-zone activation must use `PreparedClaimedBuddyZoneManager`, which
    /// converts every zone first and publishes the domain transfer once.
    pub(crate) fn commit(self) -> ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S> {
        let claimed = self.commit_for_batch();
        claimed
            .claim
            .set
            .domain
            .domain
            .transferred
            .store(true, Ordering::Release);
        claimed
    }
}

impl<S: MemoryRegionSource> Drop for BuddyZonePlanClaim<'_, '_, '_, S> {
    fn drop(&mut self) {
        if self.release_on_drop {
            self.word.fetch_and(!self.mask, Ordering::Release);
        }
    }
}

/// Buddy allocator whose physical range is backed by a committed domain claim.
///
/// This wrapper deliberately does not expose a way to detach the allocator
/// from its claim. A successful construction is a one-way ownership handoff;
/// dropping it never releases the domain's one-shot owner claim.
#[must_use = "retain the claimed Buddy allocator while its physical zone is in use"]
pub struct ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S: MemoryRegionSource> {
    allocator: BuddyAllocator<'workspace>,
    claim: BuddyZonePlanClaim<'claim, 'set, 'source, S>,
}

impl<'claim, 'set, 'workspace, 'source, S: MemoryRegionSource>
    ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>
{
    pub const fn plan(&self) -> MemoryZonePlan {
        self.claim.plan
    }

    /// Allocate a block while retaining the physical-domain claim in the
    /// returned move-only token. Multiple allocation tokens may coexist.
    pub fn allocate(
        &mut self,
        order: u8,
    ) -> Result<
        Option<ClaimedBuddyAllocation<'claim, 'workspace, 'set, 'source, S>>,
        BuddyAllocatorError,
    > {
        self.allocate_with_dma_constraints(order, DmaAllocationConstraints::new())
    }

    /// Allocate a domain-bound token while preserving the Buddy allocator's
    /// physical DMA-placement constraints. This does not establish DMA
    /// mapping, cache coherency, or device quiescence.
    pub fn allocate_with_dma_constraints(
        &mut self,
        order: u8,
        constraints: DmaAllocationConstraints,
    ) -> Result<
        Option<ClaimedBuddyAllocation<'claim, 'workspace, 'set, 'source, S>>,
        BuddyAllocatorError,
    > {
        let Some(allocation) = self
            .allocator
            .allocate_with_dma_constraints(order, constraints)?
        else {
            return Ok(None);
        };
        Ok(Some(ClaimedBuddyAllocation {
            allocation,
            _claim_set: self.claim.set,
        }))
    }

    /// Return an allocation to this exact claimed zone. A failed release
    /// returns the original domain-bound token for retry or recovery.
    pub fn free(
        &mut self,
        allocation: ClaimedBuddyAllocation<'claim, 'workspace, 'set, 'source, S>,
    ) -> Result<(), ClaimedBuddyFreeError<'claim, 'workspace, 'set, 'source, S>> {
        let claim_set = allocation._claim_set;
        match self.allocator.free(allocation.allocation) {
            Ok(()) => Ok(()),
            Err(error) => {
                let reason = error.reason();
                let allocation = error.into_allocation();
                Err(ClaimedBuddyFreeError {
                    reason,
                    allocation: ClaimedBuddyAllocation {
                        allocation,
                        _claim_set: claim_set,
                    },
                })
            }
        }
    }

    pub const fn base_address(&self) -> u64 {
        self.allocator.base_address()
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.allocator.frame_size()
    }

    pub const fn total_frames(&self) -> u64 {
        self.allocator.total_frames()
    }

    pub const fn allocated_frames(&self) -> u64 {
        self.allocator.allocated_frames()
    }

    pub const fn free_frames(&self) -> u64 {
        self.allocator.free_frames()
    }

    pub const fn max_order(&self) -> u8 {
        self.allocator.max_order()
    }

    pub const fn allocated_blocks(&self) -> u64 {
        self.allocator.allocated_blocks()
    }

    pub fn free_block_count(&self) -> usize {
        self.allocator.free_block_count()
    }

    pub fn free_metadata_slots(&self) -> usize {
        self.allocator.free_metadata_slots()
    }

    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    pub const fn runtime_telemetry_snapshot(&self) -> BuddyRuntimeTelemetry {
        self.allocator.runtime_telemetry_snapshot()
    }

    pub fn largest_free_order(&self) -> Option<u8> {
        self.allocator.largest_free_order()
    }

    /// Validate the underlying Buddy metadata while retaining this zone's
    /// domain claim. This is a read-only diagnostic operation.
    pub fn audit(&self) -> Result<BuddyAccounting, BuddyAuditError> {
        self.allocator.audit()
    }
}

/// Allocation token that keeps the validated handoff domain borrowed even if
/// its `ClaimedBuddyAllocator` wrapper is dropped.
#[must_use = "a claimed Buddy block remains allocated until returned to its zone"]
pub struct ClaimedBuddyAllocation<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource> {
    allocation: BuddyAllocation<'workspace>,
    _claim_set: &'claim BuddyZonePlanClaimSet<'set, 'source, S>,
}

impl<S: MemoryRegionSource> ClaimedBuddyAllocation<'_, '_, '_, '_, S> {
    pub const fn physical_start(&self) -> u64 {
        self.allocation.physical_start()
    }

    pub const fn start_frame(&self) -> u64 {
        self.allocation.start_frame()
    }

    pub const fn order(&self) -> u8 {
        self.allocation.order()
    }

    pub const fn frame_count(&self) -> u64 {
        self.allocation.frame_count()
    }

    pub const fn frame_size_bytes(&self) -> u64 {
        self.allocation.frame_size_bytes()
    }
}

impl<S: MemoryRegionSource> core::fmt::Debug for ClaimedBuddyAllocation<'_, '_, '_, '_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_tuple("ClaimedBuddyAllocation")
            .field(&self.allocation)
            .finish()
    }
}

/// Failed release that preserves the original domain-bound Buddy token.
#[must_use = "retain the claimed Buddy allocation after a failed release"]
pub struct ClaimedBuddyFreeError<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource> {
    reason: BuddyAllocatorError,
    allocation: ClaimedBuddyAllocation<'claim, 'workspace, 'set, 'source, S>,
}

impl<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource>
    ClaimedBuddyFreeError<'claim, 'workspace, 'set, 'source, S>
{
    pub const fn reason(&self) -> BuddyAllocatorError {
        self.reason
    }

    pub fn into_allocation(self) -> ClaimedBuddyAllocation<'claim, 'workspace, 'set, 'source, S> {
        self.allocation
    }
}

impl<S: MemoryRegionSource> core::fmt::Debug for ClaimedBuddyFreeError<'_, '_, '_, '_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("ClaimedBuddyFreeError")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

fn next_allocator_id() -> Result<usize, FrameAllocatorError> {
    NEXT_ALLOCATOR_ID
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .map_err(|_| FrameAllocatorError::AllocatorIdExhausted)
}

fn validate_reservations(
    reservations: Option<&dyn MemoryReservationSource>,
    frame_size: u64,
) -> Result<(), FrameAllocatorError> {
    let Some(reservations) = reservations else {
        return Ok(());
    };

    let mut previous_base = 0u64;
    for index in 0..reservations.reservation_count() {
        let reservation = reservations
            .reservation_at(index)
            .ok_or(FrameAllocatorError::InvalidReservationSource)?;
        if reservation.length() == 0
            || reservation
                .base()
                .checked_add(reservation.length())
                .is_none()
            || (index > 0 && reservation.base() < previous_base)
        {
            return Err(FrameAllocatorError::InvalidReservationSource);
        }
        previous_base = reservation.base();
        let reservation_frame_start = align_down(reservation.base(), frame_size);
        let reservation_frame_end = align_up(
            reservation
                .base()
                .checked_add(reservation.length())
                .ok_or(FrameAllocatorError::InvalidReservationSource)?,
            frame_size,
        )
        .ok_or(FrameAllocatorError::AddressOverflow)?;

        for previous_index in 0..index {
            let previous = reservations
                .reservation_at(previous_index)
                .ok_or(FrameAllocatorError::InvalidReservationSource)?;
            let previous_frame_start = align_down(previous.base(), frame_size);
            let previous_frame_end = align_up(
                previous
                    .base()
                    .checked_add(previous.length())
                    .ok_or(FrameAllocatorError::InvalidReservationSource)?,
                frame_size,
            )
            .ok_or(FrameAllocatorError::AddressOverflow)?;
            let share_allocation_frame = previous_frame_start < reservation_frame_end
                && reservation_frame_start < previous_frame_end;
            if share_allocation_frame && previous.owner() != reservation.owner() {
                return Err(FrameAllocatorError::InvalidReservationSource);
            }
        }
    }
    Ok(())
}

/// Count the union of reserved frame slots intersecting one aligned usable
/// region. Partial-page reservations exclude the complete touched frame.
fn count_reserved_frames(
    region_start: u64,
    region_end: u64,
    frame_size: u64,
    reservations: Option<&dyn MemoryReservationSource>,
) -> Result<u64, FrameAllocatorError> {
    let Some(reservations) = reservations else {
        return Ok(0);
    };

    let mut covered_until = region_start;
    let mut reserved_frames = 0u64;

    for index in 0..reservations.reservation_count() {
        let reservation = reservations
            .reservation_at(index)
            .ok_or(FrameAllocatorError::InvalidReservationSource)?;
        let reservation_end = reservation
            .base()
            .checked_add(reservation.length())
            .ok_or(FrameAllocatorError::InvalidReservationSource)?;

        if reservation_end <= region_start {
            continue;
        }
        if reservation.base() >= region_end {
            break;
        }

        let rounded_start = align_down(reservation.base(), frame_size).max(region_start);
        let clipped_end = reservation_end.min(region_end);
        let rounded_end = align_up(clipped_end, frame_size)
            .ok_or(FrameAllocatorError::AddressOverflow)?
            .min(region_end);

        if rounded_end <= covered_until {
            continue;
        }
        let union_start = rounded_start.max(covered_until);
        if union_start < rounded_end {
            let bytes = rounded_end - union_start;
            if !bytes.is_multiple_of(frame_size) {
                return Err(FrameAllocatorError::InvalidReservationSource);
            }
            reserved_frames = reserved_frames
                .checked_add(bytes / frame_size)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;
            covered_until = rounded_end;
        }
    }

    Ok(reserved_frames)
}

/// Advance a candidate to the first frame that does not overlap a reservation.
fn skip_reserved_candidate(
    mut candidate: u64,
    region_end: u64,
    frame_size: u64,
    reservations: Option<&dyn MemoryReservationSource>,
) -> Result<u64, FrameAllocatorError> {
    let Some(reservations) = reservations else {
        return Ok(candidate);
    };

    loop {
        if candidate >= region_end {
            return Ok(region_end);
        }
        let candidate_end = candidate
            .checked_add(frame_size)
            .ok_or(FrameAllocatorError::AddressOverflow)?;
        let mut next_candidate = None;

        for index in 0..reservations.reservation_count() {
            let reservation = reservations
                .reservation_at(index)
                .ok_or(FrameAllocatorError::InvalidReservationSource)?;
            let reservation_end = reservation
                .base()
                .checked_add(reservation.length())
                .ok_or(FrameAllocatorError::InvalidReservationSource)?;

            if reservation_end <= candidate {
                continue;
            }
            if reservation.base() >= candidate_end {
                break;
            }

            let clipped_end = reservation_end.min(region_end);
            next_candidate = Some(
                align_up(clipped_end, frame_size).ok_or(FrameAllocatorError::AddressOverflow)?,
            );
            break;
        }

        match next_candidate {
            Some(next) if next > candidate => candidate = next,
            Some(_) => return Err(FrameAllocatorError::InvalidReservationSource),
            None => return Ok(candidate),
        }
    }
}

fn range_is_reserved(
    range_start: u64,
    range_end: u64,
    reservations: Option<&dyn MemoryReservationSource>,
) -> Result<bool, FrameAllocatorError> {
    let Some(reservations) = reservations else {
        return Ok(false);
    };

    for index in 0..reservations.reservation_count() {
        let reservation = reservations
            .reservation_at(index)
            .ok_or(FrameAllocatorError::InvalidReservationSource)?;
        let reservation_end = reservation
            .base()
            .checked_add(reservation.length())
            .ok_or(FrameAllocatorError::InvalidReservationSource)?;
        if reservation.base() >= range_end {
            break;
        }
        if reservation_end > range_start {
            return Ok(true);
        }
    }
    Ok(false)
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    let mask = alignment - 1;
    value.checked_add(mask).map(|value| value & !mask)
}

fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

/// Aggregate accounting returned by a successful claimed multi-zone audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClaimedBuddyZoneAccounting {
    zone_count: usize,
    total_frames: u64,
    allocated_frames: u64,
    free_frames: u64,
    allocated_blocks: u64,
    free_block_count: usize,
    free_metadata_slots: usize,
    largest_free_order: Option<u8>,
}

impl ClaimedBuddyZoneAccounting {
    pub const fn zone_count(self) -> usize {
        self.zone_count
    }

    pub const fn total_frames(self) -> u64 {
        self.total_frames
    }

    pub const fn allocated_frames(self) -> u64 {
        self.allocated_frames
    }

    pub const fn free_frames(self) -> u64 {
        self.free_frames
    }

    pub const fn allocated_blocks(self) -> u64 {
        self.allocated_blocks
    }

    pub const fn free_block_count(self) -> usize {
        self.free_block_count
    }

    pub const fn free_metadata_slots(self) -> usize {
        self.free_metadata_slots
    }

    pub const fn largest_free_order(self) -> Option<u8> {
        self.largest_free_order
    }

    pub const fn is_quiescent(self) -> bool {
        self.allocated_frames == 0
    }
}

/// Failures detected while auditing a claimed multi-zone manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimedBuddyZoneAuditError {
    EmptyManager,
    DifferentClaimSets,
    FrameSizeMismatch {
        index: usize,
    },
    ZonePlanMismatch {
        index: usize,
    },
    AddressOverflow {
        index: usize,
    },
    OverlappingZones {
        first_index: usize,
        second_index: usize,
    },
    ZoneAuditFailed {
        index: usize,
        reason: BuddyAuditError,
    },
    AggregateOverflow,
    AggregateAccountingMismatch,
}

impl ClaimedBuddyZoneAuditError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyManager => "claimed Buddy manager has no zones",
            Self::DifferentClaimSets => "claimed Buddy zones do not share one claim set",
            Self::FrameSizeMismatch { .. } => {
                "claimed Buddy zone frame size differs from manager frame size"
            }
            Self::ZonePlanMismatch { .. } => {
                "claimed Buddy zone geometry differs from its source-derived plan"
            }
            Self::AddressOverflow { .. } => "claimed Buddy zone address range overflows",
            Self::OverlappingZones { .. } => "claimed Buddy zone ranges overlap",
            Self::ZoneAuditFailed { .. } => {
                "a claimed Buddy zone failed its internal metadata audit"
            }
            Self::AggregateOverflow => "claimed Buddy aggregate accounting overflowed",
            Self::AggregateAccountingMismatch => {
                "claimed Buddy aggregate frame accounting is inconsistent"
            }
        }
    }
}

/// Errors detected while composing domain-bound Buddy zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimedBuddyZoneManagerError {
    NoZones,
    DifferentClaimSets,
    FrameSizeMismatch,
    ZonePlanMismatch {
        index: usize,
    },
    ZoneAuditFailed {
        index: usize,
        reason: BuddyAuditError,
    },
    AddressOverflow,
    OverlappingZones,
}

impl ClaimedBuddyZoneManagerError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoZones => "a claimed Buddy zone manager requires at least one zone",
            Self::DifferentClaimSets => {
                "all claimed Buddy zones must originate from the same domain claim set"
            }
            Self::FrameSizeMismatch => "all claimed Buddy zones must use the same frame size",
            Self::ZonePlanMismatch { .. } => {
                "claimed Buddy zone geometry differs from its source-derived plan"
            }
            Self::ZoneAuditFailed { .. } => {
                "a claimed Buddy zone failed its internal metadata audit"
            }
            Self::AddressOverflow => "a claimed Buddy zone end address overflows",
            Self::OverlappingZones => "claimed Buddy zones must have disjoint physical ranges",
        }
    }
}

/// Failures detected before committing a complete prepared Buddy zone set.
///
/// Every error is reported before any zone changes its ownership state. The
/// caller retains all prepared slots and may correct the workspace or drop
/// the prepared values to restore the original PMM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreparedClaimedBuddyZoneManagerError {
    NoZones,
    PreparedZoneMissing {
        index: usize,
    },
    OutputWorkspaceTooSmall {
        required: usize,
        provided: usize,
    },
    IncompletePlanSet {
        expected: usize,
        provided: usize,
    },
    DifferentClaimSets,
    ClaimSetClaimCountMismatch {
        expected: usize,
        actual: usize,
    },
    DomainAlreadyTransferred,
    PlanIndexOutOfRange {
        index: usize,
        plan_count: usize,
    },
    DuplicatePlanIndex {
        index: usize,
    },
    FrameSizeMismatch {
        index: usize,
    },
    ZonePlanMismatch {
        index: usize,
    },
    ZoneAuditFailed {
        index: usize,
        reason: BuddyAuditError,
    },
    ZoneNotQuiescent {
        index: usize,
    },
    AddressOverflow {
        index: usize,
    },
    OverlappingZones {
        first_index: usize,
        second_index: usize,
    },
    AggregateOverflow,
    AggregateFrameCountMismatch {
        planned: u64,
        prepared: u64,
    },
}

impl PreparedClaimedBuddyZoneManagerError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoZones => "a prepared Buddy manager requires at least one zone",
            Self::PreparedZoneMissing { .. } => "a prepared Buddy zone slot is empty",
            Self::OutputWorkspaceTooSmall { .. } => {
                "the committed Buddy zone output workspace is too small"
            }
            Self::IncompletePlanSet { .. } => {
                "the prepared Buddy zones do not cover the complete source-derived plan set"
            }
            Self::DifferentClaimSets => {
                "all prepared Buddy zones must originate from the same claim set"
            }
            Self::ClaimSetClaimCountMismatch { .. } => {
                "the Buddy claim bitset does not contain exactly one claim for every planned zone"
            }
            Self::DomainAlreadyTransferred => {
                "the physical-memory domain has already transferred to Buddy"
            }
            Self::PlanIndexOutOfRange { .. } => {
                "a prepared Buddy zone has an out-of-range source-plan index"
            }
            Self::DuplicatePlanIndex { .. } => {
                "the prepared Buddy zone set contains a duplicate source-plan index"
            }
            Self::FrameSizeMismatch { .. } => "prepared Buddy zones do not share one frame size",
            Self::ZonePlanMismatch { .. } => {
                "a prepared Buddy allocator differs from its source-derived plan"
            }
            Self::ZoneAuditFailed { .. } => "a prepared Buddy allocator failed its metadata audit",
            Self::ZoneNotQuiescent { .. } => {
                "a prepared Buddy zone is not completely free before activation"
            }
            Self::AddressOverflow { .. } => "a prepared Buddy zone end address overflows",
            Self::OverlappingZones { .. } => {
                "prepared Buddy zones have overlapping physical ranges"
            }
            Self::AggregateOverflow => "prepared Buddy aggregate accounting overflowed",
            Self::AggregateFrameCountMismatch { .. } => {
                "prepared Buddy frame total differs from the validated PMM inventory"
            }
        }
    }
}

/// A fully validated, but not yet committed, multi-zone Buddy manager.
///
/// `prepared_zones` must contain one `Some` value for every source-derived
/// plan, in any order. `committed_zones` is caller-owned, initially
/// uninitialized output storage with room for at least the same number of
/// `ClaimedBuddyAllocator` values. The constructor performs every fallible
/// validation before the ownership commit.
///
/// Dropping this value without calling `commit` leaves the prepared zones
/// uncommitted. Dropping the prepared slots afterwards releases their claims
/// and permits PMM restoration.
#[must_use = "commit the fully validated zone set or drop it to retain reversible prepared ownership"]
pub struct PreparedClaimedBuddyZoneManager<
    'zones,
    'claim,
    'set,
    'workspace,
    'source,
    S: MemoryRegionSource,
> {
    prepared_zones:
        &'zones mut [Option<PreparedClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>>],
    committed_zones: &'zones mut [core::mem::MaybeUninit<
        ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>,
    >],
    frame_size: FrameSize,
    total_frames: u64,
}

impl<'zones, 'claim, 'set, 'workspace, 'source, S: MemoryRegionSource>
    PreparedClaimedBuddyZoneManager<'zones, 'claim, 'set, 'workspace, 'source, S>
{
    /// Validate the complete prepared zone set and reserve its committed output
    /// workspace. No claim is committed and no prepared slot is consumed.
    pub fn new(
        prepared_zones: &'zones mut [Option<
            PreparedClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>,
        >],
        committed_zones: &'zones mut [core::mem::MaybeUninit<
            ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>,
        >],
    ) -> Result<Self, PreparedClaimedBuddyZoneManagerError> {
        if prepared_zones.is_empty() {
            return Err(PreparedClaimedBuddyZoneManagerError::NoZones);
        }
        if committed_zones.len() < prepared_zones.len() {
            return Err(
                PreparedClaimedBuddyZoneManagerError::OutputWorkspaceTooSmall {
                    required: prepared_zones.len(),
                    provided: committed_zones.len(),
                },
            );
        }

        let first = prepared_zones[0]
            .as_ref()
            .ok_or(PreparedClaimedBuddyZoneManagerError::PreparedZoneMissing { index: 0 })?;
        let claim_set = first.claim.set;
        let plan_count = claim_set.plan_count();

        if prepared_zones.len() != plan_count || claim_set.summary.zone_count() != plan_count {
            return Err(PreparedClaimedBuddyZoneManagerError::IncompletePlanSet {
                expected: plan_count,
                provided: prepared_zones.len(),
            });
        }
        if claim_set.domain.domain.transferred.load(Ordering::Acquire) {
            return Err(PreparedClaimedBuddyZoneManagerError::DomainAlreadyTransferred);
        }

        // Check that every slot exists before relying on the claim bitset
        // count. This keeps malformed/incomplete batches fully reversible.
        for (index, prepared) in prepared_zones.iter().enumerate() {
            if prepared.is_none() {
                return Err(PreparedClaimedBuddyZoneManagerError::PreparedZoneMissing { index });
            }
        }

        let claimed_count = claim_set.claimed_count();
        if claimed_count != plan_count {
            return Err(
                PreparedClaimedBuddyZoneManagerError::ClaimSetClaimCountMismatch {
                    expected: plan_count,
                    actual: claimed_count,
                },
            );
        }

        let frame_size = first.allocator.frame_size();
        let mut aggregate_frames = 0u64;

        for (index, prepared_slot) in prepared_zones.iter().enumerate() {
            // SAFETY: the preceding pass proved that every slot is Some, and
            // the exclusive mutable slice borrow prevents replacement until
            // this prepared-manager value is dropped or consumed.
            let prepared = unsafe { prepared_slot.as_ref().unwrap_unchecked() };

            if !core::ptr::eq(claim_set, prepared.claim.set) {
                return Err(PreparedClaimedBuddyZoneManagerError::DifferentClaimSets);
            }
            if prepared.allocator.frame_size() != frame_size {
                return Err(PreparedClaimedBuddyZoneManagerError::FrameSizeMismatch { index });
            }

            let plan_index = prepared.claim.plan_index;
            if plan_index >= plan_count {
                return Err(PreparedClaimedBuddyZoneManagerError::PlanIndexOutOfRange {
                    index: plan_index,
                    plan_count,
                });
            }
            if claim_set.plans.get(plan_index).copied() != Some(prepared.plan()) {
                return Err(PreparedClaimedBuddyZoneManagerError::ZonePlanMismatch { index });
            }
            for previous in prepared_zones.iter().take(index).flatten() {
                if previous.claim.plan_index == plan_index {
                    return Err(PreparedClaimedBuddyZoneManagerError::DuplicatePlanIndex {
                        index: plan_index,
                    });
                }
            }

            let plan = prepared.plan();
            if plan.base_address() != prepared.allocator.base_address()
                || plan.frame_count() != prepared.allocator.total_frames()
                || plan.frame_size_bytes() != frame_size.bytes()
                || plan.order() != prepared.allocator.max_order()
            {
                return Err(PreparedClaimedBuddyZoneManagerError::ZonePlanMismatch { index });
            }

            let accounting = prepared.audit().map_err(|reason| {
                PreparedClaimedBuddyZoneManagerError::ZoneAuditFailed { index, reason }
            })?;
            if accounting.total_frames() != plan.frame_count()
                || accounting.free_frames() != plan.frame_count()
                || accounting.allocated_frames() != 0
                || accounting.allocated_blocks() != 0
            {
                return Err(PreparedClaimedBuddyZoneManagerError::ZoneNotQuiescent { index });
            }

            let zone_end = plan
                .end_address_exclusive(frame_size)
                .ok_or(PreparedClaimedBuddyZoneManagerError::AddressOverflow { index })?;
            for (previous_index, previous) in prepared_zones.iter().take(index).enumerate() {
                // SAFETY: the complete Some pass above also covers all
                // preceding slots.
                let previous = unsafe { previous.as_ref().unwrap_unchecked() };
                let previous_end = previous.plan().end_address_exclusive(frame_size).ok_or(
                    PreparedClaimedBuddyZoneManagerError::AddressOverflow {
                        index: previous_index,
                    },
                )?;
                if claimed_ranges_overlap(
                    plan.base_address(),
                    zone_end,
                    previous.plan().base_address(),
                    previous_end,
                ) {
                    return Err(PreparedClaimedBuddyZoneManagerError::OverlappingZones {
                        first_index: previous_index,
                        second_index: index,
                    });
                }
            }

            aggregate_frames = aggregate_frames
                .checked_add(accounting.total_frames())
                .ok_or(PreparedClaimedBuddyZoneManagerError::AggregateOverflow)?;
        }

        if aggregate_frames != claim_set.summary.frame_count() {
            return Err(
                PreparedClaimedBuddyZoneManagerError::AggregateFrameCountMismatch {
                    planned: claim_set.summary.frame_count(),
                    prepared: aggregate_frames,
                },
            );
        }

        Ok(Self {
            prepared_zones,
            committed_zones,
            frame_size,
            total_frames: aggregate_frames,
        })
    }

    pub const fn zone_count(&self) -> usize {
        self.prepared_zones.len()
    }

    pub const fn total_frames(&self) -> u64 {
        self.total_frames
    }

    /// Commit the complete validated batch without performing any fallible
    /// work after the first zone changes state.
    ///
    /// All source-plan indices, claim-set identities, frame geometry, metadata
    /// audits, range overlaps, aggregate totals and output capacity were
    /// checked by `new`. The per-zone conversion only moves already-built
    /// allocators into caller-owned slots. The domain's transferred flag is
    /// published exactly once, after every committed allocator is initialized.
    ///
    /// # Output storage
    ///
    /// The caller must provide uninitialized `MaybeUninit` slots. After the
    /// returned manager is dropped, the caller remains responsible for
    /// dropping each initialized allocator in the output prefix.
    pub fn commit(self) -> ClaimedBuddyZoneManager<'zones, 'claim, 'set, 'workspace, 'source, S> {
        let Self {
            prepared_zones,
            committed_zones,
            frame_size,
            total_frames: _,
        } = self;
        let zone_count = prepared_zones.len();

        for (prepared_slot, committed_slot) in
            prepared_zones.iter_mut().zip(committed_zones.iter_mut())
        {
            // SAFETY: `new` proved every prepared slot is Some, and this
            // manager holds the exclusive borrow, so the slot cannot change
            // before commit.
            let prepared = unsafe { prepared_slot.take().unwrap_unchecked() };
            committed_slot.write(prepared.commit_for_batch());
        }

        // SAFETY: the output workspace was checked for capacity and the loop
        // initialized every slot in the manager's prefix exactly once.
        let first_committed = unsafe { committed_zones.get_unchecked(0).assume_init_ref() };
        first_committed
            .claim
            .set
            .domain
            .domain
            .transferred
            .store(true, Ordering::Release);

        // SAFETY: MaybeUninit<T> has T's layout, and every element in the
        // prefix has been initialized above. The resulting slice is uniquely
        // borrowed for the returned manager's lifetime.
        let committed_slice = unsafe {
            core::slice::from_raw_parts_mut(
                committed_zones.as_mut_ptr().cast::<ClaimedBuddyAllocator<
                    'claim,
                    'set,
                    'workspace,
                    'source,
                    S,
                >>(),
                zone_count,
            )
        };

        ClaimedBuddyZoneManager::from_validated(committed_slice, frame_size)
    }
}

/// Fixed-capacity manager for Buddy allocators that retain one validated
/// physical-memory handoff-domain claim set.
///
/// The manager composes only `ClaimedBuddyAllocator` values. It verifies that
/// every zone belongs to the same claim set, uses the same frame size, and
/// covers a disjoint physical range. Allocation uses global best fit across
/// eligible zones, with the candidate block order and physical address as
/// deterministic selection keys. The manager does not activate Buddy in the
/// normal kernel boot path or provide hardware DMA/cache-coherency operations.
pub struct ClaimedBuddyZoneManager<'zones, 'claim, 'set, 'workspace, 'source, S: MemoryRegionSource>
{
    zones: &'zones mut [ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>],
    frame_size: FrameSize,
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    runtime_telemetry: BuddyRuntimeTelemetry,
}

impl<'zones, 'claim, 'set, 'workspace, 'source, S: MemoryRegionSource>
    ClaimedBuddyZoneManager<'zones, 'claim, 'set, 'workspace, 'source, S>
{
    /// Validate and compose claimed zones from one domain claim set.
    pub fn new(
        zones: &'zones mut [ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>],
    ) -> Result<Self, ClaimedBuddyZoneManagerError> {
        let Some(first) = zones.first() else {
            return Err(ClaimedBuddyZoneManagerError::NoZones);
        };
        let frame_size = first.frame_size();

        for (index, zone) in zones.iter().enumerate() {
            if !core::ptr::eq(first.claim.set, zone.claim.set) {
                return Err(ClaimedBuddyZoneManagerError::DifferentClaimSets);
            }
            if zone.frame_size() != frame_size {
                return Err(ClaimedBuddyZoneManagerError::FrameSizeMismatch);
            }
            let plan = zone.plan();
            if plan.base_address() != zone.base_address()
                || plan.frame_count() != zone.total_frames()
                || plan.frame_size_bytes() != frame_size.bytes()
                || plan.order() != zone.max_order()
            {
                return Err(ClaimedBuddyZoneManagerError::ZonePlanMismatch { index });
            }
            zone.audit()
                .map_err(|reason| ClaimedBuddyZoneManagerError::ZoneAuditFailed {
                    index,
                    reason,
                })?;
            let zone_end =
                claimed_zone_end(zone).ok_or(ClaimedBuddyZoneManagerError::AddressOverflow)?;

            for previous in zones.iter().take(index) {
                let previous_end = claimed_zone_end(previous)
                    .ok_or(ClaimedBuddyZoneManagerError::AddressOverflow)?;
                if claimed_ranges_overlap(
                    zone.base_address(),
                    zone_end,
                    previous.base_address(),
                    previous_end,
                ) {
                    return Err(ClaimedBuddyZoneManagerError::OverlappingZones);
                }
            }
        }

        Ok(Self::from_validated(zones, frame_size))
    }

    fn from_validated(
        zones: &'zones mut [ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>],
        frame_size: FrameSize,
    ) -> Self {
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        let runtime_telemetry = {
            let mut telemetry = BuddyRuntimeTelemetry::empty();
            for zone in zones.iter() {
                let zone_telemetry = zone.runtime_telemetry_snapshot();
                match telemetry
                    .current_allocated_frames
                    .checked_add(zone_telemetry.current_allocated_frames)
                {
                    Some(value) => telemetry.current_allocated_frames = value,
                    None => telemetry.valid = false,
                }
                match telemetry
                    .current_allocated_blocks
                    .checked_add(zone_telemetry.current_allocated_blocks)
                {
                    Some(value) => telemetry.current_allocated_blocks = value,
                    None => telemetry.valid = false,
                }
                match telemetry
                    .current_free_block_slots_occupied
                    .checked_add(zone_telemetry.current_free_block_slots_occupied)
                {
                    Some(value) => telemetry.current_free_block_slots_occupied = value,
                    None => telemetry.valid = false,
                }
                telemetry.valid &= zone_telemetry.valid;
            }
            telemetry.peak_allocated_frames = telemetry.current_allocated_frames;
            telemetry.peak_allocated_blocks = telemetry.current_allocated_blocks;
            telemetry.peak_free_block_slots_occupied = telemetry.current_free_block_slots_occupied;
            telemetry
        };
        Self {
            zones,
            frame_size,
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            runtime_telemetry,
        }
    }

    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    fn refresh_runtime_telemetry(&mut self, allocation: bool) {
        let mut allocated_frames = 0u64;
        let mut allocated_blocks = 0u64;
        let mut occupied_free_block_slots = 0usize;
        let mut valid = true;

        for zone in self.zones.iter() {
            let zone_telemetry = zone.runtime_telemetry_snapshot();
            match allocated_frames.checked_add(zone_telemetry.current_allocated_frames) {
                Some(value) => allocated_frames = value,
                None => valid = false,
            }
            match allocated_blocks.checked_add(zone_telemetry.current_allocated_blocks) {
                Some(value) => allocated_blocks = value,
                None => valid = false,
            }
            match occupied_free_block_slots
                .checked_add(zone_telemetry.current_free_block_slots_occupied)
            {
                Some(value) => occupied_free_block_slots = value,
                None => valid = false,
            }
            valid &= zone_telemetry.valid;
        }

        let telemetry = &mut self.runtime_telemetry;
        telemetry.current_allocated_frames = allocated_frames;
        telemetry.current_allocated_blocks = allocated_blocks;
        telemetry.current_free_block_slots_occupied = occupied_free_block_slots;
        telemetry.peak_allocated_frames = telemetry.peak_allocated_frames.max(allocated_frames);
        telemetry.peak_allocated_blocks = telemetry.peak_allocated_blocks.max(allocated_blocks);
        telemetry.peak_free_block_slots_occupied = telemetry
            .peak_free_block_slots_occupied
            .max(occupied_free_block_slots);
        telemetry.valid &= valid;
        if allocation {
            telemetry.successful_allocations = telemetry.successful_allocations.saturating_add(1);
        } else {
            telemetry.successful_releases = telemetry.successful_releases.saturating_add(1);
        }
    }

    /// Revalidate every zone's source-derived geometry and internal Buddy
    /// metadata, then return checked aggregate accounting. This is read-only
    /// and does not synchronize with concurrent users; the manager currently
    /// requires exclusive mutable access for allocation and release.
    pub fn audit(&self) -> Result<ClaimedBuddyZoneAccounting, ClaimedBuddyZoneAuditError> {
        let Some(first) = self.zones.first() else {
            return Err(ClaimedBuddyZoneAuditError::EmptyManager);
        };

        let mut total_frames = 0u64;
        let mut allocated_frames = 0u64;
        let mut free_frames = 0u64;
        let mut allocated_blocks = 0u64;
        let mut free_block_count = 0usize;
        let mut free_metadata_slots = 0usize;
        let mut largest_free_order = None;

        for (index, zone) in self.zones.iter().enumerate() {
            if !core::ptr::eq(first.claim.set, zone.claim.set) {
                return Err(ClaimedBuddyZoneAuditError::DifferentClaimSets);
            }
            if zone.frame_size() != self.frame_size {
                return Err(ClaimedBuddyZoneAuditError::FrameSizeMismatch { index });
            }

            let plan = zone.plan();
            if plan.base_address() != zone.base_address()
                || plan.frame_count() != zone.total_frames()
                || plan.frame_size_bytes() != self.frame_size.bytes()
                || plan.order() != zone.max_order()
            {
                return Err(ClaimedBuddyZoneAuditError::ZonePlanMismatch { index });
            }

            let zone_end = claimed_zone_end(zone)
                .ok_or(ClaimedBuddyZoneAuditError::AddressOverflow { index })?;
            for (previous_index, previous) in self.zones.iter().take(index).enumerate() {
                let previous_end = claimed_zone_end(previous).ok_or(
                    ClaimedBuddyZoneAuditError::AddressOverflow {
                        index: previous_index,
                    },
                )?;
                if claimed_ranges_overlap(
                    zone.base_address(),
                    zone_end,
                    previous.base_address(),
                    previous_end,
                ) {
                    return Err(ClaimedBuddyZoneAuditError::OverlappingZones {
                        first_index: previous_index,
                        second_index: index,
                    });
                }
            }

            let accounting = zone
                .audit()
                .map_err(|reason| ClaimedBuddyZoneAuditError::ZoneAuditFailed { index, reason })?;
            total_frames = total_frames
                .checked_add(accounting.total_frames())
                .ok_or(ClaimedBuddyZoneAuditError::AggregateOverflow)?;
            allocated_frames = allocated_frames
                .checked_add(accounting.allocated_frames())
                .ok_or(ClaimedBuddyZoneAuditError::AggregateOverflow)?;
            free_frames = free_frames
                .checked_add(accounting.free_frames())
                .ok_or(ClaimedBuddyZoneAuditError::AggregateOverflow)?;
            allocated_blocks = allocated_blocks
                .checked_add(accounting.allocated_blocks())
                .ok_or(ClaimedBuddyZoneAuditError::AggregateOverflow)?;
            free_block_count = free_block_count
                .checked_add(accounting.free_block_count())
                .ok_or(ClaimedBuddyZoneAuditError::AggregateOverflow)?;
            free_metadata_slots = free_metadata_slots
                .checked_add(accounting.free_metadata_slots())
                .ok_or(ClaimedBuddyZoneAuditError::AggregateOverflow)?;
            largest_free_order = match (largest_free_order, accounting.largest_free_order()) {
                (Some(current), Some(next)) => Some(current.max(next)),
                (None, value) | (value, None) => value,
            };
        }

        if free_frames.checked_add(allocated_frames) != Some(total_frames) {
            return Err(ClaimedBuddyZoneAuditError::AggregateAccountingMismatch);
        }

        Ok(ClaimedBuddyZoneAccounting {
            zone_count: self.zones.len(),
            total_frames,
            allocated_frames,
            free_frames,
            allocated_blocks,
            free_block_count,
            free_metadata_slots,
            largest_free_order,
        })
    }

    /// Allocate from the globally best-fitting zone matching the optional
    /// opaque class. A missing class or exhausted matching zones returns
    /// `Ok(None)`; an order unsupported by every matching zone returns
    /// `InvalidOrder`.
    pub fn allocate(
        &mut self,
        order: u8,
        class: Option<BuddyZoneClass>,
    ) -> Result<
        Option<ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>>,
        BuddyAllocatorError,
    > {
        self.allocate_with_dma_constraints(order, class, DmaAllocationConstraints::new())
    }

    /// Allocate across claimed zones while preserving physical DMA placement
    /// constraints. This checks physical placement only; it does not establish
    /// pinning, bus-address translation, cache coherency, IOMMU mappings, or
    /// device ownership.
    pub fn allocate_with_dma_constraints(
        &mut self,
        order: u8,
        class: Option<BuddyZoneClass>,
        constraints: DmaAllocationConstraints,
    ) -> Result<
        Option<ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>>,
        BuddyAllocatorError,
    > {
        let mut selected: Option<(usize, u8, u64)> = None;
        let mut matching_zones = 0usize;
        let mut order_capable_zones = 0usize;
        let mut metadata_full = false;

        for (index, zone) in self.zones.iter().enumerate() {
            if class.is_some_and(|required| required != zone.plan().class()) {
                continue;
            }
            matching_zones += 1;
            if order > zone.max_order() {
                continue;
            }
            order_capable_zones += 1;

            match zone
                .allocator
                .best_candidate_summary_with_dma_constraints(order, constraints)
            {
                Ok(Some((candidate_order, physical_start))) => {
                    let replace = match selected {
                        None => true,
                        Some((best_index, best_order, best_start)) => {
                            candidate_order < best_order
                                || (candidate_order == best_order && physical_start < best_start)
                                || (candidate_order == best_order
                                    && physical_start == best_start
                                    && zone.base_address() < self.zones[best_index].base_address())
                        }
                    };
                    if replace {
                        selected = Some((index, candidate_order, physical_start));
                    }
                }
                Ok(None) => {}
                Err(BuddyAllocatorError::MetadataFull) => metadata_full = true,
                Err(BuddyAllocatorError::InvalidOrder) => {}
                Err(error) => return Err(error),
            }
        }

        if let Some((index, _, _)) = selected {
            let allocation = self.zones[index]
                .allocate_with_dma_constraints(order, constraints)?
                .ok_or(BuddyAllocatorError::CorruptMetadata)?;
            #[cfg(feature = "qemu-runtime-memory-telemetry")]
            self.refresh_runtime_telemetry(true);
            return Ok(Some(ClaimedBuddyZoneAllocation { allocation }));
        }
        if metadata_full {
            return Err(BuddyAllocatorError::MetadataFull);
        }
        if matching_zones > 0 && order_capable_zones == 0 {
            return Err(BuddyAllocatorError::InvalidOrder);
        }
        Ok(None)
    }

    /// Allocate exactly one minimum-size physical frame from the selected
    /// zone class. This is a frame-granular adapter over the order-zero Buddy
    /// path; it returns physical metadata only and does not map, clear, pin, or
    /// otherwise access the frame.
    ///
    /// `Ok(None)` means that no frame is available in the selected class.
    pub fn allocate_frame(
        &mut self,
        class: Option<BuddyZoneClass>,
    ) -> Result<
        Option<ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S>>,
        BuddyAllocatorError,
    > {
        self.allocate(0, class)
            .map(|allocation| allocation.map(|allocation| ClaimedBuddyPhysicalFrame { allocation }))
    }

    /// Reserve exactly one frame by physical address (GATE-01 live
    /// page tables). `Ok(None)` when no zone contains the frame.
    #[inline(never)]
    pub fn reserve_exact(
        &mut self,
        physical_start: u64,
    ) -> Result<
        Option<ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>>,
        BuddyAllocatorError,
    > {
        let mut found = None;
        for (index, zone) in self.zones.iter_mut().enumerate() {
            if let Some(allocation) = zone.allocator.reserve_exact(physical_start)? {
                found = Some((index, allocation));
                break;
            }
        }
        let Some((index, allocation)) = found else {
            return Ok(None);
        };
        #[cfg(feature = "qemu-runtime-memory-telemetry")]
        self.refresh_runtime_telemetry(true);
        Ok(Some(ClaimedBuddyZoneAllocation {
            allocation: ClaimedBuddyAllocation {
                allocation,
                _claim_set: self.zones[index].claim.set,
            },
        }))
    }

    /// Return a frame-granular token to the manager that issued it.
    ///
    /// A rejected or foreign token is preserved in the error value so its
    /// originating manager can retry the release.
    pub fn free_frame(
        &mut self,
        frame: ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S>,
    ) -> Result<(), ClaimedBuddyPhysicalFrameFreeError<'claim, 'workspace, 'set, 'source, S>> {
        match self.free(frame.allocation) {
            Ok(()) => Ok(()),
            Err(error) => {
                let reason = error.reason();
                Err(ClaimedBuddyPhysicalFrameFreeError {
                    reason,
                    frame: ClaimedBuddyPhysicalFrame {
                        allocation: error.into_allocation(),
                    },
                })
            }
        }
    }

    /// Return an allocation to the exact claimed zone that issued it. The
    /// token is retained in the error value if no matching zone is found or
    /// the underlying allocator rejects the release.
    pub fn free(
        &mut self,
        allocation: ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>,
    ) -> Result<(), ClaimedBuddyZoneFreeError<'claim, 'workspace, 'set, 'source, S>> {
        let start = allocation.physical_start();
        let Some(byte_length) = allocation
            .frame_count()
            .checked_mul(allocation.frame_size_bytes())
        else {
            return Err(claimed_zone_free_error(
                BuddyAllocatorError::CorruptMetadata,
                allocation,
            ));
        };
        let Some(end) = start.checked_add(byte_length) else {
            return Err(claimed_zone_free_error(
                BuddyAllocatorError::CorruptMetadata,
                allocation,
            ));
        };
        if allocation.frame_size_bytes() != self.frame_size.bytes() {
            return Err(claimed_zone_free_error(
                BuddyAllocatorError::AllocationFromDifferentAllocator,
                allocation,
            ));
        }

        let selected = self.zones.iter().position(|zone| {
            let Some(zone_end) = claimed_zone_end(zone) else {
                return false;
            };
            start >= zone.base_address() && end <= zone_end && start < end
        });
        let Some(index) = selected else {
            return Err(claimed_zone_free_error(
                BuddyAllocatorError::AllocationFromDifferentAllocator,
                allocation,
            ));
        };

        match self.zones[index].free(allocation.allocation) {
            Ok(()) => {
                #[cfg(feature = "qemu-runtime-memory-telemetry")]
                self.refresh_runtime_telemetry(false);
                Ok(())
            }
            Err(error) => Err(claimed_zone_free_error(
                error.reason(),
                ClaimedBuddyZoneAllocation {
                    allocation: error.into_allocation(),
                },
            )),
        }
    }

    /// Conservatively verify that the manager can accept every supplied
    /// order-zero frame token without exhausting any individual zone's bounded
    /// free-block metadata workspace. Token ownership is still checked by the
    /// actual `free_frame` operation; callers must supply tokens issued by this
    /// exact manager.
    pub fn has_release_capacity_for_frames(
        &self,
        frames: &[Option<ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S>>],
    ) -> bool {
        if self.audit().is_err() {
            return false;
        }

        for frame in frames.iter().filter_map(Option::as_ref) {
            if frame.frame_count() != 1
                || frame.frame_size_bytes() != self.frame_size.bytes()
                || frame.start_address() == 0
                || frame.start_address() % self.frame_size.bytes() != 0
            {
                return false;
            }

            let Some(frame_end) = frame.start_address().checked_add(self.frame_size.bytes()) else {
                return false;
            };
            let mut matching_zones = 0usize;
            for zone in self.zones.iter() {
                let Some(zone_end) = claimed_zone_end(zone) else {
                    return false;
                };
                if frame.start_address() >= zone.base_address() && frame_end <= zone_end {
                    matching_zones += 1;
                }
            }
            if matching_zones != 1 {
                return false;
            }
        }

        for zone in self.zones.iter() {
            let Some(zone_end) = claimed_zone_end(zone) else {
                return false;
            };
            let required = frames
                .iter()
                .filter_map(Option::as_ref)
                .filter(|frame| {
                    frame.start_address() >= zone.base_address() && frame.start_address() < zone_end
                })
                .count();
            if zone.free_metadata_slots() < required {
                return false;
            }
        }

        true
    }

    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    pub fn zone_class(&self, index: usize) -> Option<BuddyZoneClass> {
        self.zones.get(index).map(|zone| zone.plan().class())
    }

    pub fn zone_base_address(&self, index: usize) -> Option<u64> {
        self.zones.get(index).map(|zone| zone.base_address())
    }

    pub fn zone_free_frames(&self, index: usize) -> Option<u64> {
        self.zones.get(index).map(|zone| zone.free_frames())
    }

    pub fn zone_allocated_frames(&self, index: usize) -> Option<u64> {
        self.zones.get(index).map(|zone| zone.allocated_frames())
    }

    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    pub const fn runtime_telemetry_snapshot(&self) -> BuddyRuntimeTelemetry {
        self.runtime_telemetry
    }

    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    pub fn zone_runtime_telemetry(&self, index: usize) -> Option<BuddyRuntimeTelemetry> {
        self.zones
            .get(index)
            .map(|zone| zone.runtime_telemetry_snapshot())
    }

    pub fn total_frames(&self) -> Option<u64> {
        self.zones
            .iter()
            .try_fold(0u64, |total, zone| total.checked_add(zone.total_frames()))
    }

    pub fn free_frames(&self) -> Option<u64> {
        self.zones
            .iter()
            .try_fold(0u64, |total, zone| total.checked_add(zone.free_frames()))
    }

    pub fn allocated_frames(&self) -> Option<u64> {
        self.zones.iter().try_fold(0u64, |total, zone| {
            total.checked_add(zone.allocated_frames())
        })
    }
}

/// A move-only allocation token returned by a claimed multi-zone manager.
/// It retains the originating domain claim through the underlying token.
///
/// Safe Rust prevents the same token from being submitted to `free` twice:
///
/// ```compile_fail
/// use zyros_memory_core::{
///     ClaimedBuddyZoneAllocation, ClaimedBuddyZoneManager, MemoryRegionSource,
/// };
///
/// fn attempt_double_release<'zones, 'claim, 'set, 'workspace, 'source, S>(
///     manager: &mut ClaimedBuddyZoneManager<'zones, 'claim, 'set, 'workspace, 'source, S>,
///     token: ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>,
/// )
/// where
///     S: MemoryRegionSource,
/// {
///     let _ = manager.free(token);
///     let _ = manager.free(token);
/// }
/// ```
#[must_use = "return a claimed multi-zone allocation through its manager"]
pub struct ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource> {
    allocation: ClaimedBuddyAllocation<'claim, 'workspace, 'set, 'source, S>,
}

impl<S: MemoryRegionSource> ClaimedBuddyZoneAllocation<'_, '_, '_, '_, S> {
    pub const fn physical_start(&self) -> u64 {
        self.allocation.physical_start()
    }

    pub const fn frame_count(&self) -> u64 {
        self.allocation.frame_count()
    }

    pub const fn frame_size_bytes(&self) -> u64 {
        self.allocation.frame_size_bytes()
    }

    pub const fn order(&self) -> u8 {
        self.allocation.order()
    }
}

/// A move-only order-zero allocation returned through the claimed multi-zone
/// manager. The token keeps the originating domain claim alive and exposes
/// only the physical frame description; it does not provide a mapping or a
/// CPU-accessible pointer.
#[must_use = "return the claimed Buddy frame through its originating manager"]
pub struct ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource> {
    allocation: ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>,
}

impl<S: MemoryRegionSource> ClaimedBuddyPhysicalFrame<'_, '_, '_, '_, S> {
    /// Physical start address of this one-frame allocation.
    pub const fn start_address(&self) -> u64 {
        self.allocation.physical_start()
    }

    /// Minimum frame size used by the originating Buddy zones.
    pub const fn frame_size_bytes(&self) -> u64 {
        self.allocation.frame_size_bytes()
    }

    /// This adapter only creates order-zero allocations, so the count is one.
    pub const fn frame_count(&self) -> u64 {
        self.allocation.frame_count()
    }

    /// Buddy order of this frame-granular allocation (always zero).
    pub const fn order(&self) -> u8 {
        self.allocation.order()
    }
}

/// A failed frame release that preserves the original frame token.
#[must_use = "retain the frame token after a failed Buddy frame release"]
pub struct ClaimedBuddyPhysicalFrameFreeError<
    'claim,
    'workspace,
    'set,
    'source,
    S: MemoryRegionSource,
> {
    reason: BuddyAllocatorError,
    frame: ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S>,
}

impl<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource>
    ClaimedBuddyPhysicalFrameFreeError<'claim, 'workspace, 'set, 'source, S>
{
    pub const fn reason(&self) -> BuddyAllocatorError {
        self.reason
    }

    pub fn into_frame(self) -> ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S> {
        self.frame
    }
}

impl<S: MemoryRegionSource> core::fmt::Debug for ClaimedBuddyPhysicalFrame<'_, '_, '_, '_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("ClaimedBuddyPhysicalFrame")
            .field("start_address", &self.start_address())
            .field("frame_size_bytes", &self.frame_size_bytes())
            .finish()
    }
}

impl<S: MemoryRegionSource> core::fmt::Debug
    for ClaimedBuddyPhysicalFrameFreeError<'_, '_, '_, '_, S>
{
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("ClaimedBuddyPhysicalFrameFreeError")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

/// A failed multi-zone release that preserves the original allocation token.
#[must_use = "retain the claimed allocation after a failed multi-zone release"]
pub struct ClaimedBuddyZoneFreeError<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource> {
    reason: BuddyAllocatorError,
    allocation: ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>,
}

impl<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource>
    ClaimedBuddyZoneFreeError<'claim, 'workspace, 'set, 'source, S>
{
    pub const fn reason(&self) -> BuddyAllocatorError {
        self.reason
    }

    pub fn into_allocation(
        self,
    ) -> ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S> {
        self.allocation
    }
}

impl<S: MemoryRegionSource> core::fmt::Debug for ClaimedBuddyZoneAllocation<'_, '_, '_, '_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_tuple("ClaimedBuddyZoneAllocation")
            .field(&self.allocation)
            .finish()
    }
}

impl<S: MemoryRegionSource> core::fmt::Debug for ClaimedBuddyZoneFreeError<'_, '_, '_, '_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("ClaimedBuddyZoneFreeError")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

fn claimed_zone_end<S: MemoryRegionSource>(
    zone: &ClaimedBuddyAllocator<'_, '_, '_, '_, S>,
) -> Option<u64> {
    zone.total_frames()
        .checked_mul(zone.frame_size().bytes())?
        .checked_add(zone.base_address())
}

fn claimed_ranges_overlap(a_start: u64, a_end: u64, b_start: u64, b_end: u64) -> bool {
    a_start < b_end && b_start < a_end
}

fn claimed_zone_free_error<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource>(
    reason: BuddyAllocatorError,
    allocation: ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>,
) -> ClaimedBuddyZoneFreeError<'claim, 'workspace, 'set, 'source, S> {
    ClaimedBuddyZoneFreeError { reason, allocation }
}
