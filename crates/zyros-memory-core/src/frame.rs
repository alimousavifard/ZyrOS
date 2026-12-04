//! Platform-neutral physical-frame ownership and reuse.
//!
//! The allocator works with ZyrOS memory-region descriptions, an optional
//! ordered reservation source, and a caller-supplied metadata workspace. It
//! does not map, clear, or dereference physical frames.

use core::marker::PhantomData;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
    reusable_frames: usize,
    never_issued_frames: Option<u64>,
    consistent: bool,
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

/// One-shot authority for claiming a physical-memory domain.
///
/// The platform/boot layer creates exactly one owner for a physical address
/// space and keeps it alive while the allocator or any frame token exists. The
/// atomic claim bit prevents the same owner from issuing two domain claims.
/// Creating another owner for overlapping physical memory is an unsafe caller
/// error at `PhysicalMemoryDomain::claim_exclusive`.
#[must_use = "retain the one-shot owner while its allocator or frame tokens exist"]
pub struct PhysicalMemoryDomainOwner {
    claimed: AtomicBool,
}

impl PhysicalMemoryDomainOwner {
    /// Create a fresh one-shot claim authority. Do not create multiple owners
    /// for overlapping physical-memory ranges.
    pub const fn new() -> Self {
        Self {
            claimed: AtomicBool::new(false),
        }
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
    transferred: bool,
}

impl<'a, S: MemoryRegionSource> PhysicalMemoryDomain<'a, S> {
    /// Claim the allocatable physical ranges described by `memory_map`.
    ///
    /// # Safety
    /// The caller must guarantee that every allocatable physical range exposed
    /// by `memory_map` is exclusively assigned to this owner and that no other
    /// `PhysicalMemoryDomainOwner` or live allocator can issue frames from any
    /// overlapping range. Use one owner per physical address space. The source
    /// must be stable, validated, address-ordered, and non-overlapping. Any
    /// physical aliases or platform-specific exclusions must be represented by
    /// the reservation source supplied to the allocator.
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
            transferred: false,
        })
    }
}

impl<S: MemoryRegionSource> Drop for PhysicalMemoryDomain<'_, S> {
    fn drop(&mut self) {
        // A failed allocator construction must not permanently consume the
        // one-shot owner. Once transferred to an allocator, the claim is
        // intentionally permanent for the owner's lifetime.
        if !self.transferred {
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
            let reserved_in_region = count_reserved_frames(
                start,
                end,
                size,
                reservations,
            )?;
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
        domain.transferred = true;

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
    pub fn allocate_frame(
        &mut self,
    ) -> Result<Option<PhysicalFrame<'a>>, FrameAllocatorError> {
        if self.free_count > 0 {
            let address = self.free_storage[self.free_count - 1];
            let allocated_frames = self
                .allocated_frames
                .checked_add(1)
                .ok_or(FrameAllocatorError::FrameCountOverflow)?;

            self.free_count -= 1;
            self.allocated_frames = allocated_frames;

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

            while candidate < end {
                candidate = skip_reserved_candidate(
                    candidate,
                    end,
                    size,
                    self.reservations,
                )?;
                if candidate >= end {
                    break;
                }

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
        if address == 0 || address % self.frame_size.bytes() != 0 {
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
    pub fn free_frame(
        &mut self,
        frame: PhysicalFrame<'a>,
    ) -> Result<(), FrameFreeError<'a>> {
        let address = frame.start_address;

        if frame.allocator_id != self.allocator_id {
            return Err(FrameFreeError {
                reason: FrameAllocatorError::FrameFromDifferentAllocator,
                frame,
            });
        }

        if address == 0 || address % self.frame_size.bytes() != 0 {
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
        Ok(())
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
    /// The caller must independently ensure that every allocatable physical
    /// range has no remaining external use before calling this method and that
    /// no such use can be introduced during the handoff. This includes active
    /// page-table mappings, direct-map aliases, shared-frame references, DMA
    /// mappings or transfers, device accesses, pinned references, and any other
    /// CPU or device access path. The PMM accounting check only proves that no
    /// PMM-issued `PhysicalFrame` token remains with a caller; it cannot inspect
    /// those external resources. The caller must also ensure that the returned
    /// domain remains alive for the entire lifetime of any allocator later
    /// constructed over its ranges.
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
            transferred: false,
        };

        Ok(PhysicalMemoryHandoffDomain {
            domain,
            reservations,
            frame_size,
            accounting,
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
        let accounted_issued_frames = reusable_as_u64
            .and_then(|reusable| self.allocated_frames.checked_add(reusable));
        let consistent = self.free_count <= self.free_storage.len()
            && self.issued_frames <= self.total_frames
            && accounted_issued_frames == Some(self.issued_frames)
            && never_issued_frames.is_some();

        PhysicalFrameAccounting {
            total_frames: self.total_frames,
            issued_frames: self.issued_frames,
            allocated_frames: self.allocated_frames,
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
/// regenerated from the exact inventory. Dropping it releases the one-shot
/// claim; any allocator built over its ranges must therefore be dropped first.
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
    /// This is a read-only inventory audit. It does not consume plans, prevent
    /// duplicate construction, prove that external mappings or devices are
    /// quiescent, or make `MemoryZonePlan::into_buddy_allocator` safe. Those
    /// remain explicit caller obligations until a single-use zone-ownership
    /// API is implemented.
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

    /// Return the original exclusive domain and its planning inputs.
    ///
    /// This is useful for a controlled rollback to a new PMM instance. The
    /// returned domain remains claimed until it is consumed by an allocator or
    /// dropped. `accounting` describes the PMM at the handoff boundary.
    pub fn into_domain_parts(
        self,
    ) -> (
        PhysicalMemoryDomain<'a, S>,
        Option<&'a dyn MemoryReservationSource>,
        FrameSize,
        PhysicalFrameAccounting,
    ) {
        (
            self.domain,
            self.reservations,
            self.frame_size,
            self.accounting,
        )
    }
}

fn next_allocator_id() -> Result<usize, FrameAllocatorError> {
    NEXT_ALLOCATOR_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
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
            || reservation.base().checked_add(reservation.length()).is_none()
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
            if bytes % frame_size != 0 {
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
                align_up(clipped_end, frame_size)
                    .ok_or(FrameAllocatorError::AddressOverflow)?,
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
