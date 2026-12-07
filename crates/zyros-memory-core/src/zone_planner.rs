// SPDX-License-Identifier: MIT OR Apache-2.0
//! Allocation-free planning of buddy zones from normalized physical memory maps.
//!
//! This module converts allocatable memory-map ranges into naturally aligned,
//! power-of-two-sized zone descriptors. It excludes every frame touched by an
//! active reservation, rounding reservation byte ranges outward to the supplied
//! minimum frame size.
//!
//! Planning does not claim physical ownership, allocate metadata workspaces,
//! construct `BuddyAllocator` values, map memory, or access physical addresses.
//! The platform adapter must retain exclusive ownership and provide separate
//! caller-owned metadata before invoking the unsafe buddy constructor.

use core::sync::atomic::AtomicUsize;

use super::buddy::{
    BuddyAllocator, BuddyAllocatorError, BuddyFreeBlockSlot, BuddyZone, BuddyZoneClass,
};
use super::frame::FrameSize;
use super::map::{MemoryRegionKind, MemoryRegionSource};
use super::reservation::{MemoryReservationOwner, MemoryReservationSource};

/// Caller-selected classes assigned to the two memory kinds admitted by the
/// portable allocator contract.
///
/// The portable memory core does not interpret these identifiers. A platform
/// adapter may map them to DMA-capable, ordinary, reclaimable, or other classes
/// only when it has trustworthy platform metadata to justify that mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryZoneClassPolicy {
    usable: BuddyZoneClass,
    reclaimed_bootloader: BuddyZoneClass,
}

impl MemoryZoneClassPolicy {
    pub const fn new(
        usable: BuddyZoneClass,
        reclaimed_bootloader: BuddyZoneClass,
    ) -> Self {
        Self {
            usable,
            reclaimed_bootloader,
        }
    }

    pub const fn usable(self) -> BuddyZoneClass {
        self.usable
    }

    pub const fn reclaimed_bootloader(self) -> BuddyZoneClass {
        self.reclaimed_bootloader
    }

    const fn class_for(self, kind: MemoryRegionKind) -> Option<BuddyZoneClass> {
        match kind {
            MemoryRegionKind::Usable => Some(self.usable),
            MemoryRegionKind::ReclaimedBootloader => Some(self.reclaimed_bootloader),
            _ => None,
        }
    }
}


/// Caller-defined classes for three disjoint physical-address reachability bands.
///
/// The limits are exclusive: `[0, low_limit)`, `[low_limit, mid_limit)`, and
/// `[mid_limit, u64::MAX)`. All limits must be aligned to the planner's frame
/// size. The policy assigns opaque classes; it does not itself prove that a
/// device can DMA to a range or establish cache-coherency attributes.
///
/// A platform may use the first band for memory reachable by devices with a
/// narrow address mask (for example, 24-bit), the second for a wider mask
/// (for example, 32-bit), and the final band for unrestricted physical memory.
/// A device with a wider mask can use all lower-address bands by requesting an
/// allocation below its exclusive address limit from `BuddyZoneManager`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryZoneAddressClassPolicy {
    low_address_limit_exclusive: u64,
    mid_address_limit_exclusive: u64,
    usable_classes: [BuddyZoneClass; 3],
    reclaimed_bootloader_classes: [BuddyZoneClass; 3],
}

impl MemoryZoneAddressClassPolicy {
    pub const fn new(
        low_address_limit_exclusive: u64,
        mid_address_limit_exclusive: u64,
        usable_classes: [BuddyZoneClass; 3],
        reclaimed_bootloader_classes: [BuddyZoneClass; 3],
    ) -> Self {
        Self {
            low_address_limit_exclusive,
            mid_address_limit_exclusive,
            usable_classes,
            reclaimed_bootloader_classes,
        }
    }

    pub const fn low_address_limit_exclusive(self) -> u64 {
        self.low_address_limit_exclusive
    }

    pub const fn mid_address_limit_exclusive(self) -> u64 {
        self.mid_address_limit_exclusive
    }

    pub const fn usable_classes(self) -> [BuddyZoneClass; 3] {
        self.usable_classes
    }

    pub const fn reclaimed_bootloader_classes(self) -> [BuddyZoneClass; 3] {
        self.reclaimed_bootloader_classes
    }

    fn validate(self, frame_size_bytes: u64) -> Result<(), MemoryZonePlanError> {
        if self.low_address_limit_exclusive == 0
            || self.low_address_limit_exclusive >= self.mid_address_limit_exclusive
        {
            return Err(MemoryZonePlanError::InvalidAddressClassPolicy);
        }
        if self.low_address_limit_exclusive % frame_size_bytes != 0
            || self.mid_address_limit_exclusive % frame_size_bytes != 0
        {
            return Err(MemoryZonePlanError::AddressLimitNotFrameAligned);
        }
        Ok(())
    }

    const fn class_for(
        self,
        kind: MemoryRegionKind,
        address: u64,
    ) -> Option<BuddyZoneClass> {
        let index = if address < self.low_address_limit_exclusive {
            0
        } else if address < self.mid_address_limit_exclusive {
            1
        } else {
            2
        };

        match kind {
            MemoryRegionKind::Usable => Some(self.usable_classes[index]),
            MemoryRegionKind::ReclaimedBootloader => {
                Some(self.reclaimed_bootloader_classes[index])
            }
            _ => None,
        }
    }

    const fn next_boundary_after(self, address: u64) -> Option<u64> {
        if address < self.low_address_limit_exclusive {
            Some(self.low_address_limit_exclusive)
        } else if address < self.mid_address_limit_exclusive {
            Some(self.mid_address_limit_exclusive)
        } else {
            None
        }
    }
}

/// One naturally aligned power-of-two physical range suitable for a buddy zone.
///
/// A plan is descriptive only. It is not an ownership token and must not be
/// used to construct a buddy allocator until the platform has independently
/// established exclusive ownership of the complete range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryZonePlan {
    base_address: u64,
    frame_count: u64,
    frame_size_bytes: u64,
    order: u8,
    class: BuddyZoneClass,
}

/// Aggregate result of planning all allocatable zones without storing the
/// individual descriptors. This is useful for boot-time parity audits where
/// allocating a large plan workspace would be undesirable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryZonePlanSummary {
    zone_count: usize,
    frame_count: u64,
    largest_zone_frames: u64,
    max_order: Option<u8>,
    frame_size_bytes: u64,
    required_bitmap_words: usize,
    full_capacity_free_block_slots: usize,
}

impl MemoryZonePlanSummary {
    pub const fn zone_count(self) -> usize {
        self.zone_count
    }

    pub const fn frame_count(self) -> u64 {
        self.frame_count
    }

    pub const fn largest_zone_frames(self) -> u64 {
        self.largest_zone_frames
    }

    pub const fn max_order(self) -> Option<u8> {
        self.max_order
    }

    pub const fn frame_size_bytes(self) -> u64 {
        self.frame_size_bytes
    }

    /// Total allocation-bitmap words required across all planned zones.
    ///
    /// Each zone owns a separate bitmap, so this is the sum of each zone's
    /// rounded-up word count rather than a single rounding of `frame_count`.
    pub const fn required_bitmap_words(self) -> usize {
        self.required_bitmap_words
    }

    /// Full-capacity free-block slots required to guarantee one return slot
    /// for every minimum-size frame across all planned zones.
    ///
    /// This conservative bound equals the total frame count when that count
    /// fits the target's `usize` type.
    pub const fn full_capacity_free_block_slots(self) -> usize {
        self.full_capacity_free_block_slots
    }

    /// Number of atomic words needed for the single-use per-zone claim bitmap.
    pub const fn required_claim_words(self) -> Option<usize> {
        let bits_per_word = usize::BITS as usize;
        if self.zone_count == 0 {
            return Some(0);
        }
        match self.zone_count.checked_add(bits_per_word - 1) {
            Some(rounded) => Some(rounded / bits_per_word),
            None => None,
        }
    }

    /// Raw byte total for plan descriptors, full-capacity free-block slots,
    /// allocation bitmaps, and the claim bitmap.
    ///
    /// Excludes inter-array alignment padding and runtime wrapper objects.
    pub fn full_capacity_metadata_bytes(self) -> Option<usize> {
        let plan_bytes = self
            .zone_count
            .checked_mul(core::mem::size_of::<MemoryZonePlan>())?;
        let free_block_bytes = self
            .full_capacity_free_block_slots
            .checked_mul(core::mem::size_of::<BuddyFreeBlockSlot>())?;
        let bitmap_bytes = self
            .required_bitmap_words
            .checked_mul(core::mem::size_of::<u64>())?;
        let claim_bytes = self
            .required_claim_words()?
            .checked_mul(core::mem::size_of::<AtomicUsize>())?;

        plan_bytes
            .checked_add(free_block_bytes)?
            .checked_add(bitmap_bytes)?
            .checked_add(claim_bytes)
    }
}

impl MemoryZonePlan {
    /// Empty sentinel suitable for initializing caller-owned output storage.
    pub const EMPTY: Self = Self {
        base_address: 0,
        frame_count: 0,
        frame_size_bytes: 0,
        order: 0,
        class: BuddyZoneClass::new(0),
    };

    pub const fn base_address(self) -> u64 {
        self.base_address
    }

    pub const fn frame_count(self) -> u64 {
        self.frame_count
    }

    /// Exact minimum allocation-unit size used when this plan was produced.
    pub const fn frame_size_bytes(self) -> u64 {
        self.frame_size_bytes
    }

    pub const fn order(self) -> u8 {
        self.order
    }

    pub const fn class(self) -> BuddyZoneClass {
        self.class
    }

    pub fn byte_length(self, frame_size: FrameSize) -> Option<u64> {
        if frame_size.bytes() != self.frame_size_bytes {
            return None;
        }
        frame_size.bytes().checked_mul(self.frame_count)
    }

    pub fn end_address_exclusive(self, frame_size: FrameSize) -> Option<u64> {
        self.base_address.checked_add(self.byte_length(frame_size)?)
    }

    /// Number of 64-bit bitmap words needed to track every minimum-size frame.
    ///
    /// Returns `None` for an empty/invalid plan or if the result cannot fit
    /// the host's `usize` type.
    pub fn required_bitmap_words(self) -> Option<usize> {
        if !self.is_well_formed() {
            return None;
        }
        let words = self.frame_count.checked_add(63)? / 64;
        usize::try_from(words).ok()
    }

    /// A conservative free-block metadata capacity that can represent every
    /// legal partition of this zone and reserve a return slot for every live
    /// allocation token.
    ///
    /// This is a full-capacity bound, not the minimum required to construct an
    /// allocator. It equals the number of minimum-size frames in the zone.
    pub fn full_capacity_free_block_slots(self) -> Option<usize> {
        if !self.is_well_formed() {
            return None;
        }
        usize::try_from(self.frame_count).ok()
    }

    fn is_well_formed(self) -> bool {
        self.frame_count != 0
            && self.frame_size_bytes != 0
            && self.frame_size_bytes.is_power_of_two()
            && self.order <= 63
            && 1u64.checked_shl(self.order as u32) == Some(self.frame_count)
    }

    /// Construct a buddy allocator directly from this planned zone.
    ///
    /// # Safety
    /// A `MemoryZonePlan` is descriptive only; it does not claim or own the
    /// physical range. The caller must independently guarantee exclusive
    /// ownership of the complete range for the allocator's entire lifetime.
    /// It must not overlap a live physical-frame allocator, another buddy
    /// allocator, device memory, kernel/boot metadata, or any other owner.
    /// The supplied metadata workspaces must be dedicated to this allocator.
    /// Because `MemoryZonePlan` is copyable descriptive metadata, the caller
    /// must also ensure this plan is not used to construct a second allocator.
    pub unsafe fn into_buddy_allocator<'a>(
        self,
        frame_size: FrameSize,
        free_blocks: &'a mut [BuddyFreeBlockSlot],
        allocation_bitmap: &'a mut [u64],
    ) -> Result<BuddyAllocator<'a>, BuddyAllocatorError> {
        if !self.is_well_formed() {
            return Err(BuddyAllocatorError::InvalidFrameCount);
        }
        if frame_size.bytes() != self.frame_size_bytes {
            return Err(BuddyAllocatorError::FrameSizeMismatch);
        }

        // SAFETY: this method forwards the caller's explicit exclusive-range
        // ownership guarantee to the underlying buddy allocator constructor.
        unsafe {
            BuddyAllocator::new(
                self.base_address,
                frame_size,
                self.frame_count,
                free_blocks,
                allocation_bitmap,
            )
        }
    }

    /// Construct a buddy zone while preserving the class assigned by the planner.
    ///
    /// # Safety
    /// The caller must guarantee exclusive ownership of the complete physical
    /// range for the returned zone's lifetime. The range must not overlap any
    /// live PMM, buddy allocator, device range, or other physical-memory owner.
    pub unsafe fn into_buddy_zone<'a>(
        self,
        frame_size: FrameSize,
        free_blocks: &'a mut [BuddyFreeBlockSlot],
        allocation_bitmap: &'a mut [u64],
    ) -> Result<BuddyZone<'a>, BuddyAllocatorError> {
        let class = self.class;
        // SAFETY: this method forwards the caller's exclusive-range guarantee
        // to `into_buddy_allocator`; the resulting allocator owns this zone.
        let allocator = unsafe {
            self.into_buddy_allocator(frame_size, free_blocks, allocation_bitmap)?
        };
        Ok(BuddyZone::new(class, allocator))
    }
}

/// Errors found while validating or planning memory-map-backed buddy zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryZonePlanError {
    InvalidMaxOrder,
    InvalidMemoryMap,
    InvalidReservationSource,
    InvalidAddressClassPolicy,
    AddressLimitNotFrameAligned,
    AddressOverflow,
    PlanCountOverflow,
    FrameCountOverflow,
    MetadataCapacityOverflow,
    CapacityFull { required: usize, capacity: usize },
    PlanMismatch { index: usize },
    PlanCountMismatch { generated: usize, supplied: usize },
    AccountingFrameCountMismatch { planned: u64, accounted: u64 },
}

impl MemoryZonePlanError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidMaxOrder => "maximum buddy order must be between 0 and 63",
            Self::InvalidMemoryMap => {
                "memory map must contain non-empty, ordered, non-overlapping ranges"
            }
            Self::InvalidReservationSource => {
                "reservation source is invalid or has frame-level owner conflicts"
            }
            Self::InvalidAddressClassPolicy => {
                "address-class limits must be non-zero and strictly increasing"
            }
            Self::AddressLimitNotFrameAligned => {
                "address-class limits must be aligned to the planner frame size"
            }
            Self::AddressOverflow => "memory-zone planning address arithmetic overflowed",
            Self::PlanCountOverflow => "memory-zone plan count exceeds usize capacity",
            Self::FrameCountOverflow => "memory-zone frame count exceeds u64 capacity",
            Self::MetadataCapacityOverflow => {
                "memory-zone metadata workspace requirements exceed usize capacity"
            }
            Self::CapacityFull { .. } => {
                "caller-provided memory-zone plan storage is too small"
            }
            Self::PlanMismatch { .. } => {
                "supplied memory-zone plan differs from the source-derived plan"
            }
            Self::PlanCountMismatch { .. } => {
                "supplied memory-zone plan count differs from the source-derived count"
            }
            Self::AccountingFrameCountMismatch { .. } => {
                "planned frame inventory differs from the transferred PMM accounting"
            }
        }
    }

    pub const fn required_capacity(self) -> Option<usize> {
        match self {
            Self::CapacityFull { required, .. } => Some(required),
            _ => None,
        }
    }
}

/// Converts validated memory-map ranges into fixed-capacity buddy-zone plans.
pub struct MemoryMapZonePlanner;

impl MemoryMapZonePlanner {
    /// Summarize all allocatable zones without materializing their descriptors.
    ///
    /// This performs the same source, reservation, alignment, and address-range
    /// validation as [`Self::plan`]. It is intended for integration audits: a
    /// platform can compare the planner's total frame inventory with its active
    /// PMM without constructing a second allocator or reserving a large output
    /// array. The result is descriptive only and does not claim physical memory.
    pub fn summarize(
        memory_map: &dyn MemoryRegionSource,
        reservations: Option<&dyn MemoryReservationSource>,
        frame_size: FrameSize,
        max_order: u8,
        classes: MemoryZoneClassPolicy,
    ) -> Result<MemoryZonePlanSummary, MemoryZonePlanError> {
        let mut frame_count = 0u64;
        let mut largest_zone_frames = 0u64;
        let mut max_planned_order: Option<u8> = None;
        let mut required_bitmap_words = 0usize;
        let mut full_capacity_free_block_slots = 0usize;
        let mut frame_count_overflow = false;
        let mut metadata_capacity_overflow = false;

        let zone_count = walk_plans(
            memory_map,
            reservations,
            frame_size,
            max_order,
            classes,
            None,
            &mut |plan| {
                match frame_count.checked_add(plan.frame_count()) {
                    Some(total) => frame_count = total,
                    None => frame_count_overflow = true,
                }
                largest_zone_frames = largest_zone_frames.max(plan.frame_count());
                max_planned_order = Some(match max_planned_order {
                    Some(current) => current.max(plan.order()),
                    None => plan.order(),
                });
                match plan.required_bitmap_words() {
                    Some(words) => match required_bitmap_words.checked_add(words) {
                        Some(total) => required_bitmap_words = total,
                        None => metadata_capacity_overflow = true,
                    },
                    None => metadata_capacity_overflow = true,
                }
                match plan.full_capacity_free_block_slots() {
                    Some(slots) => match full_capacity_free_block_slots.checked_add(slots) {
                        Some(total) => full_capacity_free_block_slots = total,
                        None => metadata_capacity_overflow = true,
                    },
                    None => metadata_capacity_overflow = true,
                }
            },
        )?;

        if frame_count_overflow {
            return Err(MemoryZonePlanError::FrameCountOverflow);
        }
        if metadata_capacity_overflow {
            return Err(MemoryZonePlanError::MetadataCapacityOverflow);
        }

        Ok(MemoryZonePlanSummary {
            zone_count,
            frame_count,
            largest_zone_frames,
            max_order: max_planned_order,
            frame_size_bytes: frame_size.bytes(),
            required_bitmap_words,
            full_capacity_free_block_slots,
        })
    }

    /// Validate that `plans` is the exact ordered plan set generated from the
    /// supplied memory map, reservation source, frame size, order limit, and
    /// class policy. This is an allocation-free audit: it neither claims
    /// physical ranges nor constructs Buddy allocators.
    ///
    /// A count mismatch is reported separately from a descriptor mismatch.
    /// When counts agree, the first differing descriptor index is returned.
    pub fn validate_plans(
        memory_map: &dyn MemoryRegionSource,
        reservations: Option<&dyn MemoryReservationSource>,
        frame_size: FrameSize,
        max_order: u8,
        classes: MemoryZoneClassPolicy,
        plans: &[MemoryZonePlan],
    ) -> Result<MemoryZonePlanSummary, MemoryZonePlanError> {
        let mut supplied_index = 0usize;
        let mut mismatch_index = None;
        let mut frame_count = 0u64;
        let mut frame_count_overflow = false;
        let mut largest_zone_frames = 0u64;
        let mut max_planned_order: Option<u8> = None;
        let mut required_bitmap_words = 0usize;
        let mut full_capacity_free_block_slots = 0usize;
        let mut metadata_capacity_overflow = false;

        let zone_count = walk_plans(
            memory_map,
            reservations,
            frame_size,
            max_order,
            classes,
            None,
            &mut |generated| {
                if supplied_index < plans.len()
                    && plans[supplied_index] != generated
                    && mismatch_index.is_none()
                {
                    mismatch_index = Some(supplied_index);
                }
                supplied_index = supplied_index.saturating_add(1);

                match frame_count.checked_add(generated.frame_count()) {
                    Some(total) => frame_count = total,
                    None => frame_count_overflow = true,
                }
                largest_zone_frames = largest_zone_frames.max(generated.frame_count());
                max_planned_order = Some(match max_planned_order {
                    Some(current) => current.max(generated.order()),
                    None => generated.order(),
                });
                match generated.required_bitmap_words() {
                    Some(words) => match required_bitmap_words.checked_add(words) {
                        Some(total) => required_bitmap_words = total,
                        None => metadata_capacity_overflow = true,
                    },
                    None => metadata_capacity_overflow = true,
                }
                match generated.full_capacity_free_block_slots() {
                    Some(slots) => match full_capacity_free_block_slots.checked_add(slots) {
                        Some(total) => full_capacity_free_block_slots = total,
                        None => metadata_capacity_overflow = true,
                    },
                    None => metadata_capacity_overflow = true,
                }
            },
        )?;

        if zone_count != plans.len() {
            return Err(MemoryZonePlanError::PlanCountMismatch {
                generated: zone_count,
                supplied: plans.len(),
            });
        }
        if let Some(index) = mismatch_index {
            return Err(MemoryZonePlanError::PlanMismatch { index });
        }
        if frame_count_overflow {
            return Err(MemoryZonePlanError::FrameCountOverflow);
        }
        if metadata_capacity_overflow {
            return Err(MemoryZonePlanError::MetadataCapacityOverflow);
        }

        Ok(MemoryZonePlanSummary {
            zone_count,
            frame_count,
            largest_zone_frames,
            max_order: max_planned_order,
            frame_size_bytes: frame_size.bytes(),
            required_bitmap_words,
            full_capacity_free_block_slots,
        })
    }

    /// Fill `output` with naturally aligned buddy-zone descriptors.
    ///
    /// Only `Usable` and `ReclaimedBootloader` regions are considered. Physical
    /// frame zero is always excluded. Region boundaries are rounded inward to
    /// complete frames; reservation boundaries are rounded outward so every
    /// touched frame is excluded.
    ///
    /// Zones are decomposed greedily into the largest naturally aligned
    /// power-of-two frame counts not exceeding `max_order`. `max_order` must
    /// be at most 63. Adjacent source regions are planned independently.
    ///
    /// The operation is transactional with respect to `output`: if validation
    /// fails or capacity is insufficient, no output element is modified.
    /// Sources must remain stable for the duration of this call, as required
    /// by their respective traits.
    pub fn plan(
        memory_map: &dyn MemoryRegionSource,
        reservations: Option<&dyn MemoryReservationSource>,
        frame_size: FrameSize,
        max_order: u8,
        classes: MemoryZoneClassPolicy,
        output: &mut [MemoryZonePlan],
    ) -> Result<usize, MemoryZonePlanError> {
        Self::plan_internal(
            memory_map,
            reservations,
            frame_size,
            max_order,
            classes,
            None,
            output,
        )
    }

    /// Plan zones while splitting every allocatable range at two exclusive
    /// physical-address limits and assigning a caller-defined class to each
    /// resulting address band.
    ///
    /// The limits must be strictly increasing, non-zero, and aligned to
    /// `frame_size`. The policy has separate class triplets for ordinary usable
    /// memory and verified reclaimed-bootloader memory. All other region kinds
    /// remain excluded.
    ///
    /// This is useful for preparing disjoint zones that can later serve devices
    /// with different physical-address masks. It only classifies address
    /// reachability; it does not establish DMA suitability, cache coherency,
    /// IOMMU mappings, pinning, or device ownership.
    pub fn plan_with_address_classes(
        memory_map: &dyn MemoryRegionSource,
        reservations: Option<&dyn MemoryReservationSource>,
        frame_size: FrameSize,
        max_order: u8,
        address_classes: MemoryZoneAddressClassPolicy,
        output: &mut [MemoryZonePlan],
    ) -> Result<usize, MemoryZonePlanError> {
        Self::plan_internal(
            memory_map,
            reservations,
            frame_size,
            max_order,
            MemoryZoneClassPolicy::new(BuddyZoneClass::new(0), BuddyZoneClass::new(0)),
            Some(address_classes),
            output,
        )
    }

    fn plan_internal(
        memory_map: &dyn MemoryRegionSource,
        reservations: Option<&dyn MemoryReservationSource>,
        frame_size: FrameSize,
        max_order: u8,
        classes: MemoryZoneClassPolicy,
        address_classes: Option<MemoryZoneAddressClassPolicy>,
        output: &mut [MemoryZonePlan],
    ) -> Result<usize, MemoryZonePlanError> {
        let mut discard = |_| {};
        let required = walk_plans(
            memory_map,
            reservations,
            frame_size,
            max_order,
            classes,
            address_classes,
            &mut discard,
        )?;

        if required > output.len() {
            return Err(MemoryZonePlanError::CapacityFull {
                required,
                capacity: output.len(),
            });
        }

        let mut written = 0usize;
        let mut store = |plan| {
            output[written] = plan;
            written += 1;
        };
        let actual = walk_plans(
            memory_map,
            reservations,
            frame_size,
            max_order,
            classes,
            address_classes,
            &mut store,
        )?;
        debug_assert_eq!(actual, required);
        debug_assert_eq!(written, required);
        Ok(written)
    }
}

fn walk_plans<F>(
    memory_map: &dyn MemoryRegionSource,
    reservations: Option<&dyn MemoryReservationSource>,
    frame_size: FrameSize,
    max_order: u8,
    classes: MemoryZoneClassPolicy,
    address_classes: Option<MemoryZoneAddressClassPolicy>,
    visitor: &mut F,
) -> Result<usize, MemoryZonePlanError>
where
    F: FnMut(MemoryZonePlan),
{
    if max_order > 63 {
        return Err(MemoryZonePlanError::InvalidMaxOrder);
    }

    let frame_bytes = frame_size.bytes();
    if let Some(policy) = address_classes {
        policy.validate(frame_bytes)?;
    }
    validate_memory_map(memory_map)?;
    validate_reservations(reservations, frame_bytes)?;

    let mut plan_count = 0usize;
    for region_index in 0..memory_map.region_count() {
        let region = memory_map
            .region_at(region_index)
            .ok_or(MemoryZonePlanError::InvalidMemoryMap)?;
        let region_end = region
            .base
            .checked_add(region.length)
            .ok_or(MemoryZonePlanError::AddressOverflow)?;

        let Some(class) = classes.class_for(region.kind) else {
            continue;
        };

        // Match the PMM policy: never issue physical frame zero, and admit
        // only complete frames wholly contained in the source region.
        let region_start = align_up(region.base.max(frame_bytes), frame_bytes)
            .ok_or(MemoryZonePlanError::AddressOverflow)?;
        let allocatable_end = align_down(region_end, frame_bytes);
        if region_start >= allocatable_end {
            continue;
        }

        let mut cursor = region_start;
        if let Some(source) = reservations {
            for reservation_index in 0..source.reservation_count() {
                let reservation = source
                    .reservation_at(reservation_index)
                    .ok_or(MemoryZonePlanError::InvalidReservationSource)?;
                let reservation_end = reservation
                    .base()
                    .checked_add(reservation.length())
                    .ok_or(MemoryZonePlanError::InvalidReservationSource)?;
                let reserved_start = align_down(reservation.base(), frame_bytes);
                let reserved_end = align_up(reservation_end, frame_bytes)
                    .ok_or(MemoryZonePlanError::AddressOverflow)?;

                // Reservations are ordered by byte base. Rounded ranges may
                // overlap; advancing `cursor` computes their union exactly
                // once and prevents duplicate exclusion or accidental reuse.
                if reserved_end <= cursor {
                    continue;
                }
                if reserved_start >= allocatable_end {
                    break;
                }

                let free_end = reserved_start.min(allocatable_end);
                if cursor < free_end {
                    let emitted = emit_region_segment(
                        cursor,
                        free_end,
                        frame_bytes,
                        max_order,
                        region.kind,
                        class,
                        address_classes,
                        visitor,
                    )?;
                    plan_count = plan_count
                        .checked_add(emitted)
                        .ok_or(MemoryZonePlanError::PlanCountOverflow)?;
                }

                cursor = cursor.max(reserved_end.min(allocatable_end));
                if cursor >= allocatable_end {
                    break;
                }
            }
        }

        if cursor < allocatable_end {
            let emitted = emit_region_segment(
                cursor,
                allocatable_end,
                frame_bytes,
                max_order,
                region.kind,
                class,
                address_classes,
                visitor,
            )?;
            plan_count = plan_count
                .checked_add(emitted)
                .ok_or(MemoryZonePlanError::PlanCountOverflow)?;
        }
    }

    Ok(plan_count)
}

fn validate_memory_map(
    memory_map: &dyn MemoryRegionSource,
) -> Result<(), MemoryZonePlanError> {
    let mut previous_end = 0u64;
    for index in 0..memory_map.region_count() {
        let region = memory_map
            .region_at(index)
            .ok_or(MemoryZonePlanError::InvalidMemoryMap)?;
        if region.length == 0 {
            return Err(MemoryZonePlanError::InvalidMemoryMap);
        }
        let end = region
            .base
            .checked_add(region.length)
            .ok_or(MemoryZonePlanError::AddressOverflow)?;
        if index > 0 && region.base < previous_end {
            return Err(MemoryZonePlanError::InvalidMemoryMap);
        }
        previous_end = end;
    }
    Ok(())
}

fn validate_reservations(
    reservations: Option<&dyn MemoryReservationSource>,
    frame_bytes: u64,
) -> Result<(), MemoryZonePlanError> {
    let Some(source) = reservations else {
        return Ok(());
    };

    let mut previous_base = 0u64;
    for index in 0..source.reservation_count() {
        let reservation = source
            .reservation_at(index)
            .ok_or(MemoryZonePlanError::InvalidReservationSource)?;
        if reservation.length() == 0
            || (index > 0 && reservation.base() < previous_base)
        {
            return Err(MemoryZonePlanError::InvalidReservationSource);
        }
        let end = reservation
            .base()
            .checked_add(reservation.length())
            .ok_or(MemoryZonePlanError::InvalidReservationSource)?;
        let rounded_start = align_down(reservation.base(), frame_bytes);
        let rounded_end = align_up(end, frame_bytes)
            .ok_or(MemoryZonePlanError::AddressOverflow)?;

        // The reservation registry rejects byte-overlap between different
        // owners. The allocator's stronger contract is frame-granular: two
        // byte-disjoint claims touching the same allocation frame conflict.
        for previous_index in 0..index {
            let previous = source
                .reservation_at(previous_index)
                .ok_or(MemoryZonePlanError::InvalidReservationSource)?;
            let previous_end = previous
                .base()
                .checked_add(previous.length())
                .ok_or(MemoryZonePlanError::InvalidReservationSource)?;
            let previous_start_frame = align_down(previous.base(), frame_bytes);
            let previous_end_frame = align_up(previous_end, frame_bytes)
                .ok_or(MemoryZonePlanError::AddressOverflow)?;
            if ranges_overlap(
                rounded_start,
                rounded_end,
                previous_start_frame,
                previous_end_frame,
            ) && reservation.owner() != previous.owner()
            {
                return Err(MemoryZonePlanError::InvalidReservationSource);
            }
        }
        previous_base = reservation.base();
    }

    Ok(())
}

fn emit_region_segment<F>(
    mut cursor: u64,
    end: u64,
    frame_bytes: u64,
    max_order: u8,
    kind: MemoryRegionKind,
    default_class: BuddyZoneClass,
    address_classes: Option<MemoryZoneAddressClassPolicy>,
    visitor: &mut F,
) -> Result<usize, MemoryZonePlanError>
where
    F: FnMut(MemoryZonePlan),
{
    let Some(policy) = address_classes else {
        return emit_segment(
            cursor,
            end,
            frame_bytes,
            max_order,
            default_class,
            visitor,
        );
    };

    let mut total = 0usize;
    while cursor < end {
        let class = policy
            .class_for(kind, cursor)
            .ok_or(MemoryZonePlanError::InvalidAddressClassPolicy)?;
        let segment_end = policy
            .next_boundary_after(cursor)
            .map_or(end, |boundary| boundary.min(end));
        if segment_end <= cursor || (segment_end - cursor) % frame_bytes != 0 {
            return Err(MemoryZonePlanError::InvalidAddressClassPolicy);
        }

        let emitted = emit_segment(
            cursor,
            segment_end,
            frame_bytes,
            max_order,
            class,
            visitor,
        )?;
        total = total
            .checked_add(emitted)
            .ok_or(MemoryZonePlanError::PlanCountOverflow)?;
        cursor = segment_end;
    }

    Ok(total)
}

fn emit_segment<F>(
    mut cursor: u64,
    end: u64,
    frame_bytes: u64,
    max_order: u8,
    class: BuddyZoneClass,
    visitor: &mut F,
) -> Result<usize, MemoryZonePlanError>
where
    F: FnMut(MemoryZonePlan),
{
    if cursor > end || (end - cursor) % frame_bytes != 0 {
        return Err(MemoryZonePlanError::InvalidMemoryMap);
    }

    let mut emitted = 0usize;
    while cursor < end {
        let remaining_frames = (end - cursor) / frame_bytes;
        let frame_index = cursor / frame_bytes;
        if remaining_frames == 0 || frame_index == 0 {
            return Err(MemoryZonePlanError::InvalidMemoryMap);
        }

        let alignment_order = frame_index.trailing_zeros() as u8;
        let remaining_order = (63 - remaining_frames.leading_zeros()) as u8;
        let order = max_order.min(alignment_order).min(remaining_order);
        let frame_count = 1u64 << order;
        let zone_bytes = frame_count
            .checked_mul(frame_bytes)
            .ok_or(MemoryZonePlanError::AddressOverflow)?;
        let next = cursor
            .checked_add(zone_bytes)
            .ok_or(MemoryZonePlanError::AddressOverflow)?;
        if next > end {
            return Err(MemoryZonePlanError::InvalidMemoryMap);
        }

        visitor(MemoryZonePlan {
            base_address: cursor,
            frame_count,
            frame_size_bytes: frame_bytes,
            order,
            class,
        });
        emitted = emitted
            .checked_add(1)
            .ok_or(MemoryZonePlanError::PlanCountOverflow)?;
        cursor = next;
    }

    Ok(emitted)
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    value
        .checked_add(alignment - 1)
        .map(|rounded| rounded & !(alignment - 1))
}

fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

fn ranges_overlap(a_start: u64, a_end: u64, b_start: u64, b_end: u64) -> bool {
    a_start < b_end && b_start < a_end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::MemoryRegion;
    use crate::reservation::{
        MemoryReservationKind, MemoryReservationRegistry, MemoryReservationSlot,
        ReservationLifetime,
    };

    struct SliceMap<'a>(&'a [MemoryRegion]);

    impl MemoryRegionSource for SliceMap<'_> {
        fn region_count(&self) -> usize {
            self.0.len()
        }

        fn region_at(&self, index: usize) -> Option<MemoryRegion> {
            self.0.get(index).copied()
        }
    }

    fn frame_size() -> FrameSize {
        FrameSize::new(4096).unwrap()
    }

    fn classes() -> MemoryZoneClassPolicy {
        MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2))
    }

    fn region(base: u64, length: u64, kind: MemoryRegionKind) -> MemoryRegion {
        MemoryRegion { base, length, kind }
    }

    #[test]
    fn decomposes_aligned_region_into_maximum_order_zones() {
        let map = SliceMap(&[region(0x1_0000, 0x1_0000, MemoryRegionKind::Usable)]);
        let mut output = [MemoryZonePlan::EMPTY; 8];
        let count = MemoryMapZonePlanner::plan(
            &map, None, frame_size(), 2, classes(), &mut output,
        )
        .unwrap();

        assert_eq!(count, 4);
        for (index, expected_base) in [0x1_0000, 0x1_4000, 0x1_8000, 0x1_c000]
            .iter()
            .enumerate()
        {
            assert_eq!(output[index].base_address(), *expected_base);
            assert_eq!(output[index].frame_count(), 4);
            assert_eq!(output[index].order(), 2);
            assert_eq!(output[index].class(), BuddyZoneClass::new(1));
            assert_eq!(output[index].base_address() % 0x4000, 0);
        }
    }

    #[test]
    fn rounds_reservations_outward_and_never_plans_touched_frames() {
        let map = SliceMap(&[region(0x1_0000, 0x1_0000, MemoryRegionKind::Usable)]);
        let mut reservation_slots = [MemoryReservationSlot::EMPTY; 2];
        let mut reservations = MemoryReservationRegistry::new(&mut reservation_slots);
        reservations
            .reserve(
                0x1_3001,
                1,
                MemoryReservationKind::Device,
                MemoryReservationOwner::Device,
                ReservationLifetime::Permanent,
            )
            .unwrap();

        let mut output = [MemoryZonePlan::EMPTY; 8];
        let count = MemoryMapZonePlanner::plan(
            &map,
            Some(&reservations),
            frame_size(),
            6,
            classes(),
            &mut output,
        )
        .unwrap();

        assert_eq!(count, 4);
        let expected = [
            (0x1_0000, 2, 1),
            (0x1_2000, 1, 0),
            (0x1_4000, 4, 2),
            (0x1_8000, 8, 3),
        ];
        let mut total_frames = 0u64;
        for (index, (base, frames, order)) in expected.iter().enumerate() {
            assert_eq!(output[index].base_address(), *base);
            assert_eq!(output[index].frame_count(), *frames);
            assert_eq!(output[index].order(), *order);
            let end = output[index].end_address_exclusive(frame_size()).unwrap();
            assert!(end <= 0x1_3000 || output[index].base_address() >= 0x1_4000);
            total_frames += *frames;
        }
        assert_eq!(total_frames, 15);
    }

    #[test]
    fn same_owner_reservations_sharing_a_frame_are_unioned_once() {
        let map = SliceMap(&[region(0x1_0000, 0x4000, MemoryRegionKind::Usable)]);
        let mut slots = [MemoryReservationSlot::EMPTY; 2];
        let mut reservations = MemoryReservationRegistry::new(&mut slots);
        reservations
            .reserve(
                0x1_0001,
                1,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Kernel,
                ReservationLifetime::Permanent,
            )
            .unwrap();
        reservations
            .reserve(
                0x1_0fff,
                1,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Kernel,
                ReservationLifetime::Permanent,
            )
            .unwrap();

        let mut output = [MemoryZonePlan::EMPTY; 8];
        let count = MemoryMapZonePlanner::plan(
            &map,
            Some(&reservations),
            frame_size(),
            4,
            classes(),
            &mut output,
        )
        .unwrap();

        assert_eq!(count, 2);
        assert_eq!(
            output[..count]
                .iter()
                .map(|plan| plan.frame_count())
                .sum::<u64>(),
            3
        );
        assert!(output[..count]
            .iter()
            .all(|plan| plan.base_address() >= 0x1_1000));
    }

    #[test]
    fn different_owners_claiming_different_bytes_of_one_frame_are_rejected() {
        let map = SliceMap(&[region(0x1_0000, 0x4000, MemoryRegionKind::Usable)]);
        let mut slots = [MemoryReservationSlot::EMPTY; 2];
        let mut reservations = MemoryReservationRegistry::new(&mut slots);
        reservations
            .reserve(
                0x1_0001,
                1,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Kernel,
                ReservationLifetime::Permanent,
            )
            .unwrap();
        reservations
            .reserve(
                0x1_0fff,
                1,
                MemoryReservationKind::Device,
                MemoryReservationOwner::Device,
                ReservationLifetime::Permanent,
            )
            .unwrap();

        let mut output = [MemoryZonePlan::EMPTY; 8];
        assert_eq!(
            MemoryMapZonePlanner::plan(
                &map,
                Some(&reservations),
                frame_size(),
                4,
                classes(),
                &mut output,
            ),
            Err(MemoryZonePlanError::InvalidReservationSource)
        );
    }

    #[test]
    fn capacity_failure_does_not_modify_output() {
        let map = SliceMap(&[region(0x1000, 0x5000, MemoryRegionKind::Usable)]);
        let mut output = [MemoryZonePlan::EMPTY; 1];

        assert_eq!(
            MemoryMapZonePlanner::plan(&map, None, frame_size(), 0, classes(), &mut output),
            Err(MemoryZonePlanError::CapacityFull {
                required: 5,
                capacity: 1,
            })
        );
        assert_eq!(output, [MemoryZonePlan::EMPTY; 1]);
    }

    #[test]
    fn skips_frame_zero_and_non_allocatable_memory_kinds() {
        let map = SliceMap(&[
            region(0, 0x2000, MemoryRegionKind::Usable),
            region(0x4000, 0x4000, MemoryRegionKind::Reserved),
            region(0x8000, 0x4000, MemoryRegionKind::Unknown(99)),
        ]);
        let mut output = [MemoryZonePlan::EMPTY; 8];
        let count = MemoryMapZonePlanner::plan(
            &map, None, frame_size(), 4, classes(), &mut output,
        )
        .unwrap();

        assert_eq!(count, 1);
        assert_eq!(output[0].base_address(), 0x1000);
        assert_eq!(output[0].frame_count(), 1);
    }

    #[test]
    fn assigns_reclaimed_bootloader_memory_its_configured_class() {
        let map = SliceMap(&[region(
            0x1_0000,
            0x4000,
            MemoryRegionKind::ReclaimedBootloader,
        )]);
        let mut output = [MemoryZonePlan::EMPTY; 4];
        let count = MemoryMapZonePlanner::plan(
            &map, None, frame_size(), 2, classes(), &mut output,
        )
        .unwrap();

        assert_eq!(count, 1);
        assert_eq!(output[0].class(), BuddyZoneClass::new(2));
    }

    #[test]
    fn rejects_overlapping_memory_map_regions() {
        let map = SliceMap(&[
            region(0x1000, 0x3000, MemoryRegionKind::Usable),
            region(0x3000, 0x2000, MemoryRegionKind::Usable),
        ]);
        let mut output = [MemoryZonePlan::EMPTY; 8];

        assert_eq!(
            MemoryMapZonePlanner::plan(&map, None, frame_size(), 4, classes(), &mut output),
            Err(MemoryZonePlanError::InvalidMemoryMap)
        );
        assert_eq!(output, [MemoryZonePlan::EMPTY; 8]);
    }

    #[test]
    fn rejects_invalid_maximum_order() {
        let map = SliceMap(&[region(0x1000, 0x1000, MemoryRegionKind::Usable)]);
        let mut output = [MemoryZonePlan::EMPTY; 2];
        assert_eq!(
            MemoryMapZonePlanner::plan(&map, None, frame_size(), 64, classes(), &mut output),
            Err(MemoryZonePlanError::InvalidMaxOrder)
        );
    }

    #[test]
    fn rejects_zero_length_memory_map_regions() {
        let map = SliceMap(&[region(0x1000, 0, MemoryRegionKind::Usable)]);
        let mut output = [MemoryZonePlan::EMPTY; 2];
        assert_eq!(
            MemoryMapZonePlanner::plan(&map, None, frame_size(), 4, classes(), &mut output),
            Err(MemoryZonePlanError::InvalidMemoryMap)
        );
    }

    #[test]
    fn validate_plans_requires_the_exact_ordered_source_derived_set() {
        let map = SliceMap(&[
            region(0x1_0000, 0x8000, MemoryRegionKind::Usable),
            region(0x3_0000, 0x4000, MemoryRegionKind::ReclaimedBootloader),
        ]);
        let mut output = [MemoryZonePlan::EMPTY; 8];
        let count = MemoryMapZonePlanner::plan(
            &map,
            None,
            frame_size(),
            3,
            classes(),
            &mut output,
        )
        .unwrap();

        let summary = MemoryMapZonePlanner::validate_plans(
            &map,
            None,
            frame_size(),
            3,
            classes(),
            &output[..count],
        )
        .unwrap();
        assert_eq!(summary.zone_count(), count);
        assert_eq!(
            summary.frame_count(),
            output[..count]
                .iter()
                .map(|plan| plan.frame_count())
                .sum::<u64>()
        );

        assert_eq!(
            MemoryMapZonePlanner::validate_plans(
                &map,
                None,
                frame_size(),
                3,
                MemoryZoneClassPolicy::new(
                    BuddyZoneClass::new(7),
                    BuddyZoneClass::new(8),
                ),
                &output[..count],
            ),
            Err(MemoryZonePlanError::PlanMismatch { index: 0 })
        );

        let mut reordered = [MemoryZonePlan::EMPTY; 8];
        reordered[..count].copy_from_slice(&output[..count]);
        reordered.swap(0, 1);
        assert_eq!(
            MemoryMapZonePlanner::validate_plans(
                &map,
                None,
                frame_size(),
                3,
                classes(),
                &reordered[..count],
            ),
            Err(MemoryZonePlanError::PlanMismatch { index: 0 })
        );

        assert_eq!(
            MemoryMapZonePlanner::validate_plans(
                &map,
                None,
                frame_size(),
                3,
                classes(),
                &output[..count - 1],
            ),
            Err(MemoryZonePlanError::PlanCountMismatch {
                generated: count,
                supplied: count - 1,
            })
        );
    }

    #[test]
    fn summary_reports_complete_multi_zone_metadata_requirements() {
        let map = SliceMap(&[
            region(0x1_0000, 0x8000, MemoryRegionKind::Usable),
            region(0x2_0000, 0x1000, MemoryRegionKind::Usable),
        ]);
        let mut plans = [MemoryZonePlan::EMPTY; 4];
        let count = MemoryMapZonePlanner::plan(
            &map,
            None,
            frame_size(),
            3,
            classes(),
            &mut plans,
        )
        .unwrap();

        assert_eq!(count, 2);
        assert_eq!(plans[0].frame_count(), 8);
        assert_eq!(plans[1].frame_count(), 1);

        let summary = MemoryMapZonePlanner::summarize(
            &map,
            None,
            frame_size(),
            3,
            classes(),
        )
        .unwrap();
        let validated = MemoryMapZonePlanner::validate_plans(
            &map,
            None,
            frame_size(),
            3,
            classes(),
            &plans[..count],
        )
        .unwrap();

        assert_eq!(summary, validated);
        assert_eq!(summary.zone_count(), 2);
        assert_eq!(summary.frame_count(), 9);
        // The two zones need separate bitmap words even though their combined
        // inventory would fit in one rounded-up bitmap word.
        assert_eq!(summary.required_bitmap_words(), 2);
        assert_eq!(summary.full_capacity_free_block_slots(), 9);
        assert_eq!(summary.required_claim_words(), Some(1));

        let expected_bytes = 2 * core::mem::size_of::<MemoryZonePlan>()
            + 9 * core::mem::size_of::<BuddyFreeBlockSlot>()
            + 2 * core::mem::size_of::<u64>()
            + core::mem::size_of::<AtomicUsize>();
        assert_eq!(summary.full_capacity_metadata_bytes(), Some(expected_bytes));
    }

    #[test]
    fn claim_workspace_requirement_rounds_up_at_atomic_word_boundary() {
        let map = SliceMap(&[region(
            0x1_0000,
            65 * 0x1000,
            MemoryRegionKind::Usable,
        )]);
        let summary = MemoryMapZonePlanner::summarize(
            &map,
            None,
            frame_size(),
            0,
            classes(),
        )
        .unwrap();

        assert_eq!(summary.zone_count(), 65);
        assert_eq!(summary.required_claim_words(), Some(2));
        assert_eq!(summary.required_bitmap_words(), 65);
        assert_eq!(summary.full_capacity_free_block_slots(), 65);
    }

    #[test]
    fn plan_reports_bounded_metadata_requirements() {
        let map = SliceMap(&[region(0x1_0000, 0x8000, MemoryRegionKind::Usable)]);
        let mut output = [MemoryZonePlan::EMPTY; 2];
        let count = MemoryMapZonePlanner::plan(
            &map,
            None,
            frame_size(),
            3,
            classes(),
            &mut output,
        )
        .unwrap();

        assert_eq!(count, 1);
        assert_eq!(output[0].frame_count(), 8);
        assert_eq!(output[0].required_bitmap_words(), Some(1));
        assert_eq!(output[0].full_capacity_free_block_slots(), Some(8));
        assert_eq!(MemoryZonePlan::EMPTY.required_bitmap_words(), None);
        assert_eq!(MemoryZonePlan::EMPTY.full_capacity_free_block_slots(), None);
    }

    #[test]
    fn empty_plan_cannot_construct_a_buddy_allocator() {
        let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; 1];
        let mut bitmap = [0u64; 1];
        // SAFETY: the empty sentinel is deliberately invalid; the constructor
        // must reject it before claiming or touching any physical range.
        let result = unsafe {
            MemoryZonePlan::EMPTY.into_buddy_allocator(
                frame_size(),
                &mut free_blocks,
                &mut bitmap,
            )
        };
        assert!(matches!(
            result,
            Err(BuddyAllocatorError::InvalidFrameCount)
        ));
    }

    #[test]
    fn plan_binds_exact_frame_size_and_rejects_mismatched_buddy_geometry() {
        // The base is deliberately aligned to both 4 KiB and 8 KiB, so the
        // previous API could accept the wrong size and silently double the
        // physical range represented by the Buddy allocator.
        let map = SliceMap(&[region(0x20_0000, 0x4000, MemoryRegionKind::Usable)]);
        let planned_frame_size = frame_size();
        let mut output = [MemoryZonePlan::EMPTY; 2];
        let count = MemoryMapZonePlanner::plan(
            &map,
            None,
            planned_frame_size,
            2,
            classes(),
            &mut output,
        )
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(output[0].frame_size_bytes(), 4096);
        assert_eq!(output[0].byte_length(planned_frame_size), Some(0x4000));
        assert_eq!(
            output[0].byte_length(FrameSize::new(8192).unwrap()),
            None
        );
        assert_eq!(
            output[0].end_address_exclusive(FrameSize::new(8192).unwrap()),
            None
        );

        let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        // SAFETY: this test uses a synthetic range, but deliberately supplies
        // a mismatched frame size. The bridge must reject it before the unsafe
        // Buddy constructor can claim or initialize metadata for the range.
        let result = unsafe {
            output[0].into_buddy_allocator(
                FrameSize::new(8192).unwrap(),
                &mut free_blocks,
                &mut bitmap,
            )
        };
        assert!(matches!(
            result,
            Err(BuddyAllocatorError::FrameSizeMismatch)
        ));
        assert_eq!(free_blocks, [BuddyFreeBlockSlot::EMPTY; 4]);
        assert_eq!(bitmap, [0u64; 1]);
    }

    #[test]
    fn plan_to_buddy_zone_preserves_class_and_exact_geometry() {
        let map = SliceMap(&[region(0x1_0000, 0x4000, MemoryRegionKind::ReclaimedBootloader)]);
        let mut output = [MemoryZonePlan::EMPTY; 2];
        let count = MemoryMapZonePlanner::plan(
            &map,
            None,
            frame_size(),
            2,
            classes(),
            &mut output,
        )
        .unwrap();
        assert_eq!(count, 1);

        let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        // SAFETY: the test's synthetic range is disjoint and exclusively
        // assigned to this one Buddy zone; metadata is dedicated to it.
        let zone = unsafe {
            output[0]
                .into_buddy_zone(frame_size(), &mut free_blocks, &mut bitmap)
                .unwrap()
        };

        assert_eq!(zone.class(), BuddyZoneClass::new(2));
        assert_eq!(zone.base_address(), 0x1_0000);
        assert_eq!(zone.total_frames(), 4);
        assert_eq!(zone.free_frames(), 4);
    }

    fn address_classes() -> MemoryZoneAddressClassPolicy {
        MemoryZoneAddressClassPolicy::new(
            0x1_0000,
            0x2_0000,
            [
                BuddyZoneClass::new(10),
                BuddyZoneClass::new(11),
                BuddyZoneClass::new(12),
            ],
            [
                BuddyZoneClass::new(20),
                BuddyZoneClass::new(21),
                BuddyZoneClass::new(22),
            ],
        )
    }

    #[test]
    fn address_class_planner_splits_zones_at_exclusive_reachability_limits() {
        let map = SliceMap(&[region(0xe000, 0x18000, MemoryRegionKind::Usable)]);
        let mut output = [MemoryZonePlan::EMPTY; 8];
        let count = MemoryMapZonePlanner::plan_with_address_classes(
            &map,
            None,
            frame_size(),
            4,
            address_classes(),
            &mut output,
        )
        .unwrap();

        assert_eq!(count, 4);
        let expected = [
            (0xe000, 2, 1, 10),
            (0x1_0000, 16, 4, 11),
            (0x2_0000, 4, 2, 12),
            (0x2_4000, 2, 1, 12),
        ];
        for (index, (base, frames, order, class)) in expected.iter().enumerate() {
            assert_eq!(output[index].base_address(), *base);
            assert_eq!(output[index].frame_count(), *frames);
            assert_eq!(output[index].order(), *order);
            assert_eq!(output[index].class(), BuddyZoneClass::new(*class));
            let end = output[index]
                .end_address_exclusive(frame_size())
                .unwrap();
            match *class {
                10 => assert!(end <= 0x1_0000),
                11 => {
                    assert!(output[index].base_address() >= 0x1_0000);
                    assert!(end <= 0x2_0000);
                }
                12 => assert!(output[index].base_address() >= 0x2_0000),
                _ => panic!("unexpected zone class"),
            }
        }
    }

    #[test]
    fn reservations_crossing_an_address_limit_are_excluded_before_classification() {
        let map = SliceMap(&[region(0xe000, 0x18000, MemoryRegionKind::Usable)]);
        let mut reservation_slots = [MemoryReservationSlot::EMPTY; 1];
        let mut reservations = MemoryReservationRegistry::new(&mut reservation_slots);
        reservations
            .reserve(
                0xff80,
                0x100,
                MemoryReservationKind::Device,
                MemoryReservationOwner::Device,
                ReservationLifetime::Permanent,
            )
            .unwrap();

        let mut output = [MemoryZonePlan::EMPTY; 12];
        let count = MemoryMapZonePlanner::plan_with_address_classes(
            &map,
            Some(&reservations),
            frame_size(),
            4,
            address_classes(),
            &mut output,
        )
        .unwrap();

        assert_eq!(count, 7);
        for plan in output[..count].iter().copied() {
            let end = plan.end_address_exclusive(frame_size()).unwrap();
            // The reservation [0xff80, 0x10080) touches complete frames
            // [0xf000, 0x11000) after outward rounding.
            assert!(end <= 0xf000 || plan.base_address() >= 0x11000);
        }
        assert!(output[..count]
            .iter()
            .any(|plan| plan.class() == BuddyZoneClass::new(10)));
        assert!(output[..count]
            .iter()
            .any(|plan| plan.class() == BuddyZoneClass::new(11)));
        assert!(output[..count]
            .iter()
            .any(|plan| plan.class() == BuddyZoneClass::new(12)));
    }

    #[test]
    fn address_class_planner_preserves_reclaimed_memory_classes() {
        let map = SliceMap(&[region(
            0xe000,
            0x18000,
            MemoryRegionKind::ReclaimedBootloader,
        )]);
        let mut output = [MemoryZonePlan::EMPTY; 8];
        let count = MemoryMapZonePlanner::plan_with_address_classes(
            &map,
            None,
            frame_size(),
            4,
            address_classes(),
            &mut output,
        )
        .unwrap();

        assert_eq!(count, 4);
        assert_eq!(output[0].class(), BuddyZoneClass::new(20));
        assert_eq!(output[1].class(), BuddyZoneClass::new(21));
        assert_eq!(output[2].class(), BuddyZoneClass::new(22));
        assert_eq!(output[3].class(), BuddyZoneClass::new(22));
    }

    #[test]
    fn address_class_planner_rejects_unaligned_limits_transactionally() {
        let map = SliceMap(&[region(0x1000, 0x10000, MemoryRegionKind::Usable)]);
        let invalid = MemoryZoneAddressClassPolicy::new(
            0x1_0001,
            0x2_0000,
            [BuddyZoneClass::new(1); 3],
            [BuddyZoneClass::new(2); 3],
        );
        let mut output = [MemoryZonePlan::EMPTY; 8];

        assert_eq!(
            MemoryMapZonePlanner::plan_with_address_classes(
                &map,
                None,
                frame_size(),
                4,
                invalid,
                &mut output,
            ),
            Err(MemoryZonePlanError::AddressLimitNotFrameAligned)
        );
        assert_eq!(output, [MemoryZonePlan::EMPTY; 8]);
    }

    #[test]
    fn address_class_planner_rejects_non_increasing_limits() {
        let map = SliceMap(&[region(0x1000, 0x10000, MemoryRegionKind::Usable)]);
        let invalid = MemoryZoneAddressClassPolicy::new(
            0x2_0000,
            0x1_0000,
            [BuddyZoneClass::new(1); 3],
            [BuddyZoneClass::new(2); 3],
        );
        let mut output = [MemoryZonePlan::EMPTY; 8];

        assert_eq!(
            MemoryMapZonePlanner::plan_with_address_classes(
                &map,
                None,
                frame_size(),
                4,
                invalid,
                &mut output,
            ),
            Err(MemoryZonePlanError::InvalidAddressClassPolicy)
        );
        assert_eq!(output, [MemoryZonePlan::EMPTY; 8]);
    }

    #[test]
    fn empty_or_non_allocatable_map_produces_no_plans() {
        let map = SliceMap(&[region(0x1000, 0x8000, MemoryRegionKind::AcpiReclaimable)]);
        let mut output = [MemoryZonePlan::EMPTY; 2];
        assert_eq!(
            MemoryMapZonePlanner::plan(&map, None, frame_size(), 4, classes(), &mut output),
            Ok(0)
        );
        assert_eq!(output, [MemoryZonePlan::EMPTY; 2]);
    }

    #[test]
    fn summary_reports_zero_zones_without_allocating_a_workspace() {
        let map = SliceMap(&[region(0x1000, 0x8000, MemoryRegionKind::AcpiReclaimable)]);
        let summary = MemoryMapZonePlanner::summarize(
            &map,
            None,
            frame_size(),
            4,
            classes(),
        )
        .unwrap();

        assert_eq!(summary.zone_count(), 0);
        assert_eq!(summary.frame_count(), 0);
        assert_eq!(summary.largest_zone_frames(), 0);
        assert_eq!(summary.max_order(), None);
        assert_eq!(summary.frame_size_bytes(), frame_size().bytes());
    }
}
