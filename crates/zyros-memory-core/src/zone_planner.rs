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
    AddressOverflow,
    PlanCountOverflow,
    CapacityFull { required: usize, capacity: usize },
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
            Self::AddressOverflow => "memory-zone planning address arithmetic overflowed",
            Self::PlanCountOverflow => "memory-zone plan count exceeds usize capacity",
            Self::CapacityFull { .. } => {
                "caller-provided memory-zone plan storage is too small"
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
        let mut discard = |_| {};
        let required = walk_plans(
            memory_map,
            reservations,
            frame_size,
            max_order,
            classes,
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
    visitor: &mut F,
) -> Result<usize, MemoryZonePlanError>
where
    F: FnMut(MemoryZonePlan),
{
    if max_order > 63 {
        return Err(MemoryZonePlanError::InvalidMaxOrder);
    }

    let frame_bytes = frame_size.bytes();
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
                    let emitted = emit_segment(
                        cursor,
                        free_end,
                        frame_bytes,
                        max_order,
                        class,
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
            let emitted = emit_segment(
                cursor,
                allocatable_end,
                frame_bytes,
                max_order,
                class,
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
    fn plan_reports_bounded_metadata_requirements() {
        let map = SliceMap(&[region(0x1_0000, 0x8000, MemoryRegionKind::Usable)]);
        let mut output = [MemoryZonePlan::EMPTY; 2];
        let count = MemoryMapZonePlanner::plan(
            &map, None, frame_size(), 3, classes(), &mut output,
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
}
