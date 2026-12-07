// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral physical-memory reservations and ownership metadata.
//!
//! Reservations are immutable claims over physical byte ranges. Nested claims
//! are permitted when they describe sub-objects owned by the same party (for
//! example, the boot snapshot inside the kernel image). Claims by different
//! owners may not overlap. The physical allocator excludes the union of all
//! claims, so same-owner overlap never double-subtracts allocatable capacity.

use core::mem::MaybeUninit;

/// Stable identity for one reservation record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryReservationId(u64);

impl MemoryReservationId {
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Semantic purpose of a reserved physical range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryReservationKind {
    KernelImage,
    BootstrapStack,
    BootInfoSnapshot,
    ActivePageTable,
    DescriptorTable,
    TaskStateSegment,
    AllocatorMetadata,
    BootloaderRuntime,
    Firmware,
    Device,
    Other,
}

impl MemoryReservationKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KernelImage => "kernel-image",
            Self::BootstrapStack => "bootstrap-stack",
            Self::BootInfoSnapshot => "boot-info-snapshot",
            Self::ActivePageTable => "active-page-table",
            Self::DescriptorTable => "descriptor-table",
            Self::TaskStateSegment => "task-state-segment",
            Self::AllocatorMetadata => "allocator-metadata",
            Self::BootloaderRuntime => "bootloader-runtime",
            Self::Firmware => "firmware",
            Self::Device => "device",
            Self::Other => "other",
        }
    }
}

/// Current logical owner responsible for keeping a physical range unavailable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryReservationOwner {
    Kernel,
    Bootloader,
    Firmware,
    Device,
    Unknown,
}

impl MemoryReservationOwner {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Kernel => "kernel",
            Self::Bootloader => "bootloader",
            Self::Firmware => "firmware",
            Self::Device => "device",
            Self::Unknown => "unknown",
        }
    }
}

/// Earliest event after which a future lifecycle manager may evaluate release.
///
/// This is descriptive metadata only. Version 0.0.29 does not remove
/// reservation records; it admits only unreserved bootloader-reclaimable pages
/// after a verified handoff audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReservationLifetime {
    Permanent,
    UntilBootInfoCaptured,
    UntilActiveAddressSpaceRetired,
    UntilReplaced,
    UntilFirmwareInitialized,
    ExplicitReleaseOnly,
}

impl ReservationLifetime {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Permanent => "permanent",
            Self::UntilBootInfoCaptured => "until-boot-info-captured",
            Self::UntilActiveAddressSpaceRetired => "until-active-address-space-retired",
            Self::UntilReplaced => "until-replaced",
            Self::UntilFirmwareInitialized => "until-firmware-initialized",
            Self::ExplicitReleaseOnly => "explicit-release-only",
        }
    }
}

/// One physical byte range retained by an owner for a documented purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryReservation {
    id: MemoryReservationId,
    base: u64,
    length: u64,
    kind: MemoryReservationKind,
    owner: MemoryReservationOwner,
    lifetime: ReservationLifetime,
}

impl MemoryReservation {
    pub const fn id(self) -> MemoryReservationId {
        self.id
    }

    pub const fn base(self) -> u64 {
        self.base
    }

    pub const fn length(self) -> u64 {
        self.length
    }

    pub const fn kind(self) -> MemoryReservationKind {
        self.kind
    }

    pub const fn owner(self) -> MemoryReservationOwner {
        self.owner
    }

    pub const fn lifetime(self) -> ReservationLifetime {
        self.lifetime
    }

    pub fn end_exclusive(self) -> Option<u64> {
        self.base.checked_add(self.length)
    }

    pub fn overlaps(self, base: u64, length: u64) -> bool {
        let Some(end) = self.base.checked_add(self.length) else {
            return true;
        };
        let Some(other_end) = base.checked_add(length) else {
            return true;
        };
        self.base < other_end && base < end
    }
}

/// Errors returned while recording bounded physical-memory reservations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryReservationError {
    EmptyRange,
    AddressOverflow,
    CapacityFull,
    IdentifierExhausted,
    CorruptRegistry,
    ConflictingOwners,
}

impl MemoryReservationError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyRange => "memory reservation range is empty",
            Self::AddressOverflow => {
                "memory reservation range overflows the physical address space"
            }
            Self::CapacityFull => "memory reservation registry is full",
            Self::IdentifierExhausted => "memory reservation identifier space is exhausted",
            Self::CorruptRegistry => {
                "memory reservation registry contains a gap in its occupied prefix"
            }
            Self::ConflictingOwners => "overlapping physical claims have different owners",
        }
    }
}

/// One caller-owned slot in a fixed-capacity reservation registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryReservationSlot {
    reservation: Option<MemoryReservation>,
}

impl MemoryReservationSlot {
    pub const EMPTY: Self = Self { reservation: None };
}

/// Read-only access to an ordered reservation collection.
///
/// Implementations must return stable, valid, non-empty ranges in nondecreasing
/// base-address order for the duration of the borrow. Byte overlap is permitted
/// only between claims with the same owner; consumers must operate on the union
/// when excluding memory from allocation and validate conflicts at frame size.
pub trait MemoryReservationSource {
    fn reservation_count(&self) -> usize;
    fn reservation_at(&self, index: usize) -> Option<MemoryReservation>;
}

/// Allocation-free registry backed by caller-owned fixed-capacity slots.
///
/// Records are kept in nondecreasing physical-base order. Same-owner overlap is
/// intentionally allowed so sub-object claims can carry more precise purpose
/// and lifetime metadata. Byte-overlapping claims by different owners are
/// rejected; the PMM additionally checks overlap after allocation-frame rounding.
pub struct MemoryReservationRegistry<'a> {
    slots: &'a mut [MemoryReservationSlot],
    len: usize,
    next_id: u64,
}

impl<'a> MemoryReservationRegistry<'a> {
    /// Initialize a registry over dedicated caller-owned storage.
    pub fn new(slots: &'a mut [MemoryReservationSlot]) -> Self {
        for slot in slots.iter_mut() {
            slot.reservation = None;
        }
        Self::from_initialized_slots(slots)
    }

    /// Initialize registry storage that is deliberately placed in BSS.
    /// Every slot is written before it is exposed as an initialized slice.
    pub fn new_uninit(slots: &'a mut [MaybeUninit<MemoryReservationSlot>]) -> Self {
        for slot in slots.iter_mut() {
            slot.write(MemoryReservationSlot::EMPTY);
        }
        let slot_count = slots.len();
        let slot_pointer = slots.as_mut_ptr();
        // SAFETY: every element was initialized immediately above, and the
        // exclusive slice borrow guarantees no aliases to the backing storage.
        let initialized_slots = unsafe {
            core::slice::from_raw_parts_mut(
                slot_pointer.cast::<MemoryReservationSlot>(),
                slot_count,
            )
        };
        Self::from_initialized_slots(initialized_slots)
    }

    fn from_initialized_slots(slots: &'a mut [MemoryReservationSlot]) -> Self {
        Self {
            slots,
            len: 0,
            next_id: 1,
        }
    }

    /// Add a physical byte-range claim. The range is retained exactly as
    /// supplied; the allocator rounds every touched frame outward when
    /// excluding it. Nested claims are accepted only for the same owner.
    pub fn reserve(
        &mut self,
        base: u64,
        length: u64,
        kind: MemoryReservationKind,
        owner: MemoryReservationOwner,
        lifetime: ReservationLifetime,
    ) -> Result<MemoryReservationId, MemoryReservationError> {
        if length == 0 {
            return Err(MemoryReservationError::EmptyRange);
        }
        base.checked_add(length)
            .ok_or(MemoryReservationError::AddressOverflow)?;
        for slot in self.slots[..self.len].iter() {
            let existing = slot
                .reservation
                .ok_or(MemoryReservationError::CorruptRegistry)?;
            if existing.overlaps(base, length) && existing.owner() != owner {
                return Err(MemoryReservationError::ConflictingOwners);
            }
        }
        if self.len >= self.slots.len() {
            return Err(MemoryReservationError::CapacityFull);
        }

        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or(MemoryReservationError::IdentifierExhausted)?;
        let id = MemoryReservationId(self.next_id);
        let reservation = MemoryReservation {
            id,
            base,
            length,
            kind,
            owner,
            lifetime,
        };

        let mut insertion_index = self.len;
        while insertion_index > 0 {
            let previous = self.slots[insertion_index - 1]
                .reservation
                .ok_or(MemoryReservationError::CorruptRegistry)?;
            if previous.base() <= base {
                break;
            }
            self.slots[insertion_index] = self.slots[insertion_index - 1];
            insertion_index -= 1;
        }
        self.slots[insertion_index].reservation = Some(reservation);
        self.len += 1;
        self.next_id = next_id;
        Ok(id)
    }

    pub fn get(&self, id: MemoryReservationId) -> Option<MemoryReservation> {
        self.slots[..self.len]
            .iter()
            .filter_map(|slot| slot.reservation)
            .find(|reservation| reservation.id() == id)
    }

    /// Return the owner of any existing claim covering `physical_address`.
    /// All overlapping claims are guaranteed to have the same owner.
    pub fn owner_at_address(&self, physical_address: u64) -> Option<MemoryReservationOwner> {
        self.slots[..self.len]
            .iter()
            .filter_map(|slot| slot.reservation)
            .find(|reservation| {
                reservation
                    .end_exclusive()
                    .map(|end| physical_address >= reservation.base() && physical_address < end)
                    .unwrap_or(false)
            })
            .map(|reservation| reservation.owner())
    }

    /// Return the owner of any claim intersecting a physical byte range.
    /// All overlapping claims are guaranteed to have the same owner.
    pub fn owner_for_overlapping_range(
        &self,
        base: u64,
        length: u64,
    ) -> Option<MemoryReservationOwner> {
        self.slots[..self.len]
            .iter()
            .filter_map(|slot| slot.reservation)
            .find(|reservation| reservation.overlaps(base, length))
            .map(|reservation| reservation.owner())
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl MemoryReservationSource for MemoryReservationRegistry<'_> {
    fn reservation_count(&self) -> usize {
        self.len
    }

    fn reservation_at(&self, index: usize) -> Option<MemoryReservation> {
        if index >= self.len {
            return None;
        }
        self.slots[index].reservation
    }
}
