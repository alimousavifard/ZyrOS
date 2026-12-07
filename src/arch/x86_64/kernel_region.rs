// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded management and transactional application of contiguous shared kernel regions.
//!
//! A region describes consecutive 4 KiB supervisor pages with one permission
//! policy. The registry reserves non-overlapping virtual intervals and rejects
//! physical aliases that would expose the same bytes with different permissions.
//! Applying a region maps every page into two detached address spaces. A failed
//! page operation rolls back earlier pages; failed rollback poisons the record
//! so it cannot be silently reused.

use crate::memory::{
    PageMapping, PagePermissions, PageSize, PhysicalAddress, PhysicalFrame, VirtualAddress,
};

use super::address_space::{RegisteredAddressSpace, RegisteredAddressSpaceError};
use super::kernel_mapping::{SharedKernelMapping, SharedKernelMappingError};
use super::paging_build::PageTableBuildError;

const PAGE_BYTES: u64 = 4096;

/// Monotonic identity for one reserved kernel virtual-memory region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KernelMappingRegionId(u64);

impl KernelMappingRegionId {
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// A contiguous kernel virtual region backed by contiguous physical frames.
///
/// One region has one effective permission policy. Different kernel segments
/// (for example RX text, RO/NX read-only data, and RW/NX data) should be
/// represented by separate regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelMappingRegion {
    virtual_start: VirtualAddress,
    physical_start: PhysicalAddress,
    page_count: usize,
    byte_length: u64,
    permissions: PagePermissions,
    levels: u8,
    guard_before: bool,
    guard_after: bool,
}

impl KernelMappingRegion {
    /// Validate a contiguous 4 KiB region in the canonical supervisor high half.
    pub fn new(
        virtual_start: VirtualAddress,
        physical_start: PhysicalAddress,
        page_count: usize,
        permissions: PagePermissions,
        levels: u8,
    ) -> Result<Self, KernelMappingRegionError> {
        let linear_address_bits = match levels {
            4 => 48,
            5 => 57,
            _ => return Err(KernelMappingRegionError::UnsupportedPagingLevels),
        };

        if page_count == 0 {
            return Err(KernelMappingRegionError::EmptyRegion);
        }
        if virtual_start.value() % PAGE_BYTES != 0 {
            return Err(KernelMappingRegionError::MisalignedVirtualAddress);
        }
        if physical_start.value() == 0 || physical_start.value() % PAGE_BYTES != 0 {
            return Err(KernelMappingRegionError::InvalidPhysicalAddress);
        }
        if !permissions.is_readable() {
            return Err(KernelMappingRegionError::ReadPermissionRequired);
        }

        let page_count_u64 = u64::try_from(page_count)
            .map_err(|_| KernelMappingRegionError::AddressRangeOverflow)?;
        let byte_length = page_count_u64
            .checked_mul(PAGE_BYTES)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        let virtual_end = virtual_start
            .checked_add(byte_length)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        let physical_end = physical_start
            .checked_add(byte_length)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        let last_virtual = virtual_end
            .value()
            .checked_sub(1)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;

        if !is_canonical(virtual_start.value(), linear_address_bits)
            || !is_canonical(last_virtual, linear_address_bits)
        {
            return Err(KernelMappingRegionError::NonCanonicalVirtualAddress);
        }

        let sign_bit = 1u64 << (linear_address_bits - 1);
        if virtual_start.value() & sign_bit == 0 || last_virtual & sign_bit == 0 {
            return Err(KernelMappingRegionError::NotKernelHalf);
        }

        // Force the exclusive physical end calculation to remain observable
        // and checked even though only the start is stored.
        let _ = physical_end;

        Ok(Self {
            virtual_start,
            physical_start,
            page_count,
            byte_length,
            permissions,
            levels,
            guard_before: false,
            guard_after: false,
        })
    }

    /// Return a copy configured with optional unmapped guard pages immediately
    /// before and/or after the mapped interval. Guard addresses are validated
    /// against the same canonical supervisor-half rules as the mapped region.
    pub fn with_guard_pages(
        mut self,
        guard_before: bool,
        guard_after: bool,
    ) -> Result<Self, KernelMappingRegionError> {
        let linear_address_bits = match self.levels {
            4 => 48,
            5 => 57,
            _ => return Err(KernelMappingRegionError::UnsupportedPagingLevels),
        };

        if guard_before {
            let guard_start = self
                .virtual_start
                .value()
                .checked_sub(PAGE_BYTES)
                .ok_or(KernelMappingRegionError::GuardAddressOverflow)?;
            let guard_last = self.virtual_start.value() - 1;
            if !is_kernel_canonical(guard_start, linear_address_bits)
                || !is_kernel_canonical(guard_last, linear_address_bits)
            {
                return Err(KernelMappingRegionError::GuardAddressNotCanonical);
            }
        }

        if guard_after {
            let guard_start = self.virtual_end_exclusive().value();
            let guard_last = guard_start
                .checked_add(PAGE_BYTES - 1)
                .ok_or(KernelMappingRegionError::GuardAddressOverflow)?;
            guard_start
                .checked_add(PAGE_BYTES)
                .ok_or(KernelMappingRegionError::GuardAddressOverflow)?;
            if !is_kernel_canonical(guard_start, linear_address_bits)
                || !is_kernel_canonical(guard_last, linear_address_bits)
            {
                return Err(KernelMappingRegionError::GuardAddressNotCanonical);
            }
        }

        self.guard_before = guard_before;
        self.guard_after = guard_after;
        Ok(self)
    }

    pub const fn has_leading_guard(self) -> bool {
        self.guard_before
    }

    pub const fn has_trailing_guard(self) -> bool {
        self.guard_after
    }

    pub fn leading_guard_address(self) -> Option<VirtualAddress> {
        if self.guard_before {
            Some(VirtualAddress::new(self.virtual_start.value() - PAGE_BYTES))
        } else {
            None
        }
    }

    pub fn trailing_guard_address(self) -> Option<VirtualAddress> {
        if self.guard_after {
            Some(self.virtual_end_exclusive())
        } else {
            None
        }
    }

    /// Start of the complete reserved interval, including a leading guard.
    pub fn reserved_virtual_start(self) -> VirtualAddress {
        self.leading_guard_address().unwrap_or(self.virtual_start)
    }

    /// Exclusive end of the complete reserved interval, including a trailing guard.
    pub fn reserved_virtual_end(self) -> VirtualAddress {
        match self.trailing_guard_address() {
            Some(address) => VirtualAddress::new(address.value() + PAGE_BYTES),
            None => self.virtual_end_exclusive(),
        }
    }

    pub const fn virtual_start(self) -> VirtualAddress {
        self.virtual_start
    }

    pub const fn physical_start(self) -> PhysicalAddress {
        self.physical_start
    }

    pub const fn page_count(self) -> usize {
        self.page_count
    }

    pub const fn byte_length(self) -> u64 {
        self.byte_length
    }

    pub const fn permissions(self) -> PagePermissions {
        self.permissions
    }

    pub const fn levels(self) -> u8 {
        self.levels
    }

    pub fn virtual_end_exclusive(self) -> VirtualAddress {
        VirtualAddress::new(self.virtual_start.value() + self.byte_length)
    }

    pub fn physical_end_exclusive(self) -> PhysicalAddress {
        PhysicalAddress::new(self.physical_start.value() + self.byte_length)
    }

    /// Build the one-page mapping description at `index`.
    pub fn mapping_at(self, index: usize) -> Result<PageMapping, KernelMappingRegionError> {
        if index >= self.page_count {
            return Err(KernelMappingRegionError::PageIndexOutOfRange);
        }
        let index_u64 =
            u64::try_from(index).map_err(|_| KernelMappingRegionError::AddressRangeOverflow)?;
        let offset = index_u64
            .checked_mul(PAGE_BYTES)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        let virtual_address = self
            .virtual_start
            .checked_add(offset)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        let physical_address = self
            .physical_start
            .checked_add(offset)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        let page_size = PageSize::new(PAGE_BYTES)
            .map_err(|_| KernelMappingRegionError::InvalidPageDescriptor)?;

        PageMapping::new(
            virtual_address,
            physical_address,
            page_size,
            self.permissions,
        )
        .map_err(|_| KernelMappingRegionError::InvalidPageDescriptor)
    }

    fn virtual_overlaps(self, other: Self) -> bool {
        self.reserved_virtual_start().value() < other.reserved_virtual_end().value()
            && other.reserved_virtual_start().value() < self.reserved_virtual_end().value()
    }

    fn physical_overlaps(self, other: Self) -> bool {
        self.physical_start.value() < other.physical_end_exclusive().value()
            && other.physical_start.value() < self.physical_end_exclusive().value()
    }
}

/// Lifecycle of one region reservation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelMappingRegionState {
    Reserved,
    Mapped,
    /// A rollback could not restore a consistent pair of roots. The record is
    /// retained as a fail-closed reservation and cannot be released or reused.
    Inconsistent,
}

/// Read-only snapshot of one region registry record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelMappingRegionInfo {
    id: KernelMappingRegionId,
    region: KernelMappingRegion,
    state: KernelMappingRegionState,
}

impl KernelMappingRegionInfo {
    pub const fn id(self) -> KernelMappingRegionId {
        self.id
    }

    pub const fn region(self) -> KernelMappingRegion {
        self.region
    }

    pub const fn state(self) -> KernelMappingRegionState {
        self.state
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KernelMappingRegionRecord {
    id: KernelMappingRegionId,
    region: KernelMappingRegion,
    state: KernelMappingRegionState,
}

/// One caller-owned slot in a bounded kernel-region registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelMappingRegionSlot {
    record: Option<KernelMappingRegionRecord>,
}

impl KernelMappingRegionSlot {
    pub const EMPTY: Self = Self { record: None };
}

/// Errors returned by kernel-region validation and transactional operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelMappingRegionError {
    UnsupportedPagingLevels,
    EmptyRegion,
    MisalignedVirtualAddress,
    InvalidPhysicalAddress,
    ReadPermissionRequired,
    AddressRangeOverflow,
    NonCanonicalVirtualAddress,
    NotKernelHalf,
    InvalidPageDescriptor,
    PageIndexOutOfRange,
    WorkspaceFull,
    IdentifierExhausted,
    UnknownRegion,
    VirtualOverlap,
    PhysicalAliasPermissionConflict,
    GuardAddressOverflow,
    GuardAddressNotCanonical,
    GuardFirstAddressSpace(RegisteredAddressSpaceError),
    GuardSecondAddressSpace(RegisteredAddressSpaceError),
    GuardReleaseFirstAddressSpace(RegisteredAddressSpaceError),
    GuardReleaseSecondAddressSpace(RegisteredAddressSpaceError),
    GuardMismatch,
    GuardRollbackFailed,
    RegionAlreadyMapped,
    RegionNotMapped,
    RegionStillMapped,
    RegionInconsistent,
    BackingFrameCountMismatch,
    BackingFramesNotContiguous,
    MappingMismatch,
    SharedMapping(SharedKernelMappingError),
    MappingFailed(SharedKernelMappingError),
    UnmappingFailed(SharedKernelMappingError),
    RollbackFailed,
}

impl KernelMappingRegionError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPagingLevels => {
                "kernel regions require four-level or five-level paging"
            }
            Self::EmptyRegion => "kernel mapping region must contain at least one page",
            Self::MisalignedVirtualAddress => "kernel region virtual base is not 4 KiB aligned",
            Self::InvalidPhysicalAddress => {
                "kernel region physical base is zero or not 4 KiB aligned"
            }
            Self::ReadPermissionRequired => "kernel regions must be readable",
            Self::AddressRangeOverflow => "kernel mapping region address range overflows",
            Self::NonCanonicalVirtualAddress => {
                "kernel mapping region contains a non-canonical virtual address"
            }
            Self::NotKernelHalf => "kernel mapping region must remain in the supervisor high half",
            Self::InvalidPageDescriptor => {
                "kernel region could not produce a valid 4 KiB page descriptor"
            }
            Self::PageIndexOutOfRange => "kernel region page index is out of range",
            Self::WorkspaceFull => "kernel mapping region registry is full",
            Self::IdentifierExhausted => "kernel mapping region identifier space is exhausted",
            Self::UnknownRegion => "kernel mapping region identifier is not registered",
            Self::VirtualOverlap => {
                "kernel mapping region overlaps an existing virtual reservation"
            }
            Self::PhysicalAliasPermissionConflict => {
                "physical memory is aliased with conflicting kernel permissions"
            }
            Self::GuardAddressOverflow => "guard-page address range overflows",
            Self::GuardAddressNotCanonical => {
                "guard-page address is not canonical in the supervisor high half"
            }
            Self::GuardFirstAddressSpace(error) => error.as_str(),
            Self::GuardSecondAddressSpace(error) => error.as_str(),
            Self::GuardReleaseFirstAddressSpace(error) => error.as_str(),
            Self::GuardReleaseSecondAddressSpace(error) => error.as_str(),
            Self::GuardMismatch => {
                "guard-page markers differ between the participating address spaces"
            }
            Self::GuardRollbackFailed => {
                "guard-page transaction could not restore both address spaces"
            }
            Self::RegionAlreadyMapped => "kernel mapping region is already mapped",
            Self::RegionNotMapped => "kernel mapping region is not mapped",
            Self::RegionStillMapped => "mapped kernel region cannot be released",
            Self::RegionInconsistent => {
                "kernel mapping region is inconsistent and cannot be reused"
            }
            Self::BackingFrameCountMismatch => {
                "backing-frame count does not match kernel region page count"
            }
            Self::BackingFramesNotContiguous => {
                "backing frames do not match the region's contiguous physical range"
            }
            Self::MappingMismatch => {
                "kernel region translations differ from the registered region descriptor"
            }
            Self::SharedMapping(error) => error.as_str(),
            Self::MappingFailed(error) => error.as_str(),
            Self::UnmappingFailed(error) => error.as_str(),
            Self::RollbackFailed => {
                "kernel region transaction rollback failed; reservation was poisoned"
            }
        }
    }
}

/// Fixed-capacity registry for reserved shared-kernel virtual regions.
///
/// The registry is metadata only until `map_into_two` is called. It owns no
/// physical frames and never activates a page-table root.
pub struct KernelMappingRegionRegistry<'slots> {
    slots: &'slots mut [KernelMappingRegionSlot],
    next_id: u64,
}

impl<'slots> KernelMappingRegionRegistry<'slots> {
    pub fn new(slots: &'slots mut [KernelMappingRegionSlot]) -> Self {
        for slot in slots.iter_mut() {
            slot.record = None;
        }
        Self { slots, next_id: 1 }
    }

    /// Reserve a non-overlapping virtual interval and a consistent physical alias policy.
    pub fn reserve(
        &mut self,
        region: KernelMappingRegion,
    ) -> Result<KernelMappingRegionId, KernelMappingRegionError> {
        for slot in self.slots.iter() {
            if let Some(record) = slot.record {
                if region.virtual_overlaps(record.region) {
                    return Err(KernelMappingRegionError::VirtualOverlap);
                }
                if region.physical_overlaps(record.region)
                    && region.permissions != record.region.permissions
                {
                    return Err(KernelMappingRegionError::PhysicalAliasPermissionConflict);
                }
            }
        }

        let slot_index = self
            .slots
            .iter()
            .position(|slot| slot.record.is_none())
            .ok_or(KernelMappingRegionError::WorkspaceFull)?;
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or(KernelMappingRegionError::IdentifierExhausted)?;
        let id = KernelMappingRegionId(self.next_id);

        self.slots[slot_index].record = Some(KernelMappingRegionRecord {
            id,
            region,
            state: KernelMappingRegionState::Reserved,
        });
        self.next_id = next_id;
        Ok(id)
    }

    pub fn info(
        &self,
        id: KernelMappingRegionId,
    ) -> Result<KernelMappingRegionInfo, KernelMappingRegionError> {
        let index = self
            .find_slot(id)
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        let record = self.slots[index]
            .record
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        Ok(KernelMappingRegionInfo {
            id: record.id,
            region: record.region,
            state: record.state,
        })
    }

    /// Release a reservation only after it has returned to the Reserved state.
    pub fn release(&mut self, id: KernelMappingRegionId) -> Result<(), KernelMappingRegionError> {
        let index = self
            .find_slot(id)
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        let record = self.slots[index]
            .record
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        match record.state {
            KernelMappingRegionState::Reserved => {
                self.slots[index].record = None;
                Ok(())
            }
            KernelMappingRegionState::Mapped => Err(KernelMappingRegionError::RegionStillMapped),
            KernelMappingRegionState::Inconsistent => {
                Err(KernelMappingRegionError::RegionInconsistent)
            }
        }
    }

    pub const fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn region_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.record.is_some())
            .count()
    }

    /// Map every page in the region into two distinct detached address spaces.
    ///
    /// Backing frames are borrowed in virtual-page order and must be physically
    /// contiguous. A failure rolls back all pages already installed. If rollback
    /// itself fails, the registry record becomes Inconsistent and is retained.
    pub fn map_into_two<
        'record_a,
        'view_a,
        'table_slots_a,
        'record_b,
        'view_b,
        'table_slots_b,
        'allocator,
    >(
        &mut self,
        id: KernelMappingRegionId,
        first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'table_slots_a, 'allocator>,
        second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'table_slots_b, 'allocator>,
        backing_frames: &[&PhysicalFrame<'allocator>],
    ) -> Result<(), KernelMappingRegionError> {
        let slot_index = self
            .find_slot(id)
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        let record = self.slots[slot_index]
            .record
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        match record.state {
            KernelMappingRegionState::Reserved => {}
            KernelMappingRegionState::Mapped => {
                return Err(KernelMappingRegionError::RegionAlreadyMapped)
            }
            KernelMappingRegionState::Inconsistent => {
                return Err(KernelMappingRegionError::RegionInconsistent)
            }
        }
        validate_backing_frames(record.region, backing_frames)?;
        // Validate every page descriptor before reserving guard markers so no
        // descriptor-construction error can strand a partially prepared guard.
        for index in 0..record.region.page_count {
            let mapping = record.region.mapping_at(index)?;
            SharedKernelMapping::new(mapping, record.region.levels)
                .map_err(KernelMappingRegionError::SharedMapping)?;
        }

        if let Err(error) = reserve_guards_in_both(record.region, first, second) {
            if matches!(error, KernelMappingRegionError::GuardRollbackFailed) {
                self.set_state(slot_index, KernelMappingRegionState::Inconsistent);
            }
            return Err(error);
        }

        for index in 0..record.region.page_count {
            let mapping = record.region.mapping_at(index)?;
            let shared = SharedKernelMapping::new(mapping, record.region.levels)
                .map_err(KernelMappingRegionError::SharedMapping)?;
            if let Err(error) = shared.map_into_two(first, second, backing_frames[index]) {
                if matches!(error, SharedKernelMappingError::RollbackFailed) {
                    self.set_state(slot_index, KernelMappingRegionState::Inconsistent);
                    return Err(KernelMappingRegionError::RollbackFailed);
                }
                for rollback_index in (0..index).rev() {
                    let rollback_mapping = record.region.mapping_at(rollback_index)?;
                    let rollback_shared =
                        SharedKernelMapping::new(rollback_mapping, record.region.levels)
                            .map_err(KernelMappingRegionError::SharedMapping)?;
                    if rollback_shared
                        .unmap_from_two(first, second, backing_frames[rollback_index])
                        .is_err()
                    {
                        self.set_state(slot_index, KernelMappingRegionState::Inconsistent);
                        return Err(KernelMappingRegionError::RollbackFailed);
                    }
                }
                if release_guards_in_both(record.region, first, second).is_err() {
                    self.set_state(slot_index, KernelMappingRegionState::Inconsistent);
                    return Err(KernelMappingRegionError::GuardRollbackFailed);
                }
                return Err(KernelMappingRegionError::MappingFailed(error));
            }
        }

        self.set_state(slot_index, KernelMappingRegionState::Mapped);
        Ok(())
    }

    /// Preflight and remove every page in a mapped region from both roots.
    ///
    /// The backing frames remain owned by the caller. A later-page failure
    /// restores pages already removed; failed restoration poisons the record.
    pub fn unmap_from_two<
        'record_a,
        'view_a,
        'table_slots_a,
        'record_b,
        'view_b,
        'table_slots_b,
        'allocator,
    >(
        &mut self,
        id: KernelMappingRegionId,
        first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'table_slots_a, 'allocator>,
        second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'table_slots_b, 'allocator>,
        backing_frames: &[&PhysicalFrame<'allocator>],
    ) -> Result<(), KernelMappingRegionError> {
        let slot_index = self
            .find_slot(id)
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        let record = self.slots[slot_index]
            .record
            .ok_or(KernelMappingRegionError::UnknownRegion)?;
        match record.state {
            KernelMappingRegionState::Mapped => {}
            KernelMappingRegionState::Reserved => {
                return Err(KernelMappingRegionError::RegionNotMapped)
            }
            KernelMappingRegionState::Inconsistent => {
                return Err(KernelMappingRegionError::RegionInconsistent)
            }
        }
        validate_backing_frames(record.region, backing_frames)?;
        verify_guards_in_both(record.region, first, second)?;

        // Verify every page in both roots before changing either hierarchy.
        for index in 0..record.region.page_count {
            let mapping = record.region.mapping_at(index)?;
            let expected = mapping.physical_start().value();
            let first_translation = first
                .translate(mapping.virtual_start())
                .map_err(|error| {
                    KernelMappingRegionError::MappingFailed(
                        SharedKernelMappingError::FirstAddressSpace(error),
                    )
                })?
                .ok_or(KernelMappingRegionError::MappingMismatch)?;
            let second_translation = second
                .translate(mapping.virtual_start())
                .map_err(|error| {
                    KernelMappingRegionError::MappingFailed(
                        SharedKernelMappingError::SecondAddressSpace(error),
                    )
                })?
                .ok_or(KernelMappingRegionError::MappingMismatch)?;
            if !translation_matches(first_translation, expected, record.region.permissions)
                || !translation_matches(second_translation, expected, record.region.permissions)
            {
                return Err(KernelMappingRegionError::MappingMismatch);
            }
        }

        for index in 0..record.region.page_count {
            let mapping = record.region.mapping_at(index)?;
            let shared = SharedKernelMapping::new(mapping, record.region.levels)
                .map_err(KernelMappingRegionError::SharedMapping)?;
            if let Err(error) = shared.unmap_from_two(first, second, backing_frames[index]) {
                if matches!(error, SharedKernelMappingError::RollbackFailed) {
                    self.set_state(slot_index, KernelMappingRegionState::Inconsistent);
                    return Err(KernelMappingRegionError::RollbackFailed);
                }
                for rollback_index in (0..index).rev() {
                    let rollback_mapping = record.region.mapping_at(rollback_index)?;
                    let rollback_shared =
                        SharedKernelMapping::new(rollback_mapping, record.region.levels)
                            .map_err(KernelMappingRegionError::SharedMapping)?;
                    if rollback_shared
                        .map_into_two(first, second, backing_frames[rollback_index])
                        .is_err()
                    {
                        self.set_state(slot_index, KernelMappingRegionState::Inconsistent);
                        return Err(KernelMappingRegionError::RollbackFailed);
                    }
                }
                return Err(KernelMappingRegionError::UnmappingFailed(error));
            }
        }

        if let Err(error) = release_guards_in_both(record.region, first, second) {
            self.set_state(slot_index, KernelMappingRegionState::Inconsistent);
            return Err(error);
        }

        self.set_state(slot_index, KernelMappingRegionState::Reserved);
        Ok(())
    }

    fn find_slot(&self, id: KernelMappingRegionId) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.record.map(|record| record.id == id).unwrap_or(false))
    }

    fn set_state(&mut self, index: usize, state: KernelMappingRegionState) {
        if let Some(record) = self
            .slots
            .get_mut(index)
            .and_then(|slot| slot.record.as_mut())
        {
            record.state = state;
        }
    }
}

fn guard_addresses(region: KernelMappingRegion) -> [Option<VirtualAddress>; 2] {
    [
        region.leading_guard_address(),
        region.trailing_guard_address(),
    ]
}

fn reserve_guards_in_both<
    'record_a,
    'view_a,
    'table_slots_a,
    'record_b,
    'view_b,
    'table_slots_b,
    'allocator,
>(
    region: KernelMappingRegion,
    first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'table_slots_a, 'allocator>,
    second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'table_slots_b, 'allocator>,
) -> Result<(), KernelMappingRegionError> {
    let guards = guard_addresses(region);
    let mut completed = [VirtualAddress::new(0); 2];
    let mut completed_count = 0usize;

    for guard in guards.into_iter().flatten() {
        if let Err(error) = first.reserve_guard_4k(guard) {
            if !rollback_guard_pairs(&completed[..completed_count], first, second) {
                return Err(KernelMappingRegionError::GuardRollbackFailed);
            }
            return Err(KernelMappingRegionError::GuardFirstAddressSpace(error));
        }

        if let Err(error) = second.reserve_guard_4k(guard) {
            let current_first_released = matches!(first.release_guard_4k(guard), Ok(true));
            if !current_first_released
                || !rollback_guard_pairs(&completed[..completed_count], first, second)
            {
                return Err(KernelMappingRegionError::GuardRollbackFailed);
            }
            return Err(KernelMappingRegionError::GuardSecondAddressSpace(error));
        }

        completed[completed_count] = guard;
        completed_count += 1;
    }

    Ok(())
}

fn rollback_guard_pairs<
    'record_a,
    'view_a,
    'table_slots_a,
    'record_b,
    'view_b,
    'table_slots_b,
    'allocator,
>(
    guards: &[VirtualAddress],
    first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'table_slots_a, 'allocator>,
    second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'table_slots_b, 'allocator>,
) -> bool {
    let mut restored = true;
    for guard in guards.iter().rev().copied() {
        let first_result = first.release_guard_4k(guard);
        let second_result = second.release_guard_4k(guard);
        restored &= matches!(first_result, Ok(true));
        restored &= matches!(second_result, Ok(true));
    }
    restored
}

fn guard_is_reserved<'record, 'view, 'table_slots, 'allocator>(
    space: &mut RegisteredAddressSpace<'record, 'view, 'table_slots, 'allocator>,
    address: VirtualAddress,
) -> Result<bool, RegisteredAddressSpaceError> {
    match space.translate(address) {
        Err(RegisteredAddressSpaceError::PageTable(PageTableBuildError::GuardPageEncountered)) => {
            Ok(true)
        }
        Ok(None) | Ok(Some(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

fn verify_guards_in_both<
    'record_a,
    'view_a,
    'table_slots_a,
    'record_b,
    'view_b,
    'table_slots_b,
    'allocator,
>(
    region: KernelMappingRegion,
    first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'table_slots_a, 'allocator>,
    second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'table_slots_b, 'allocator>,
) -> Result<(), KernelMappingRegionError> {
    for guard in guard_addresses(region).into_iter().flatten() {
        let first_reserved = guard_is_reserved(first, guard)
            .map_err(KernelMappingRegionError::GuardFirstAddressSpace)?;
        let second_reserved = guard_is_reserved(second, guard)
            .map_err(KernelMappingRegionError::GuardSecondAddressSpace)?;
        if !first_reserved || !second_reserved {
            return Err(KernelMappingRegionError::GuardMismatch);
        }
    }
    Ok(())
}

fn release_guards_in_both<
    'record_a,
    'view_a,
    'table_slots_a,
    'record_b,
    'view_b,
    'table_slots_b,
    'allocator,
>(
    region: KernelMappingRegion,
    first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'table_slots_a, 'allocator>,
    second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'table_slots_b, 'allocator>,
) -> Result<(), KernelMappingRegionError> {
    let guards = guard_addresses(region);
    for index in (0..guards.len()).rev() {
        let guard = match guards[index] {
            Some(address) => address,
            None => continue,
        };
        let first_result = first.release_guard_4k(guard);
        let second_result = second.release_guard_4k(guard);

        match first_result {
            Ok(true) => {}
            Ok(false) => return Err(KernelMappingRegionError::GuardMismatch),
            Err(error) => {
                return Err(KernelMappingRegionError::GuardReleaseFirstAddressSpace(
                    error,
                ));
            }
        }
        match second_result {
            Ok(true) => {}
            Ok(false) => return Err(KernelMappingRegionError::GuardMismatch),
            Err(error) => {
                return Err(KernelMappingRegionError::GuardReleaseSecondAddressSpace(
                    error,
                ));
            }
        }
    }
    Ok(())
}

fn is_kernel_canonical(address: u64, linear_address_bits: u8) -> bool {
    if !is_canonical(address, linear_address_bits) {
        return false;
    }
    let sign_bit = 1u64 << (linear_address_bits - 1);
    address & sign_bit != 0
}

fn validate_backing_frames<'allocator>(
    region: KernelMappingRegion,
    backing_frames: &[&PhysicalFrame<'allocator>],
) -> Result<(), KernelMappingRegionError> {
    if backing_frames.len() != region.page_count {
        return Err(KernelMappingRegionError::BackingFrameCountMismatch);
    }
    for (index, frame) in backing_frames.iter().enumerate() {
        let index_u64 =
            u64::try_from(index).map_err(|_| KernelMappingRegionError::AddressRangeOverflow)?;
        let offset = index_u64
            .checked_mul(PAGE_BYTES)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        let expected = region
            .physical_start
            .checked_add(offset)
            .ok_or(KernelMappingRegionError::AddressRangeOverflow)?;
        if frame.start_address() != expected.value() {
            return Err(KernelMappingRegionError::BackingFramesNotContiguous);
        }
    }
    Ok(())
}

fn translation_matches(
    translation: super::paging_build::DetachedPageTranslation,
    expected_physical: u64,
    permissions: PagePermissions,
) -> bool {
    translation.physical_address().value() == expected_physical
        && translation.page_size_bytes() == PAGE_BYTES
        && translation.is_writable() == permissions.is_writable()
        && translation.is_executable() == permissions.is_executable()
        && !translation.is_user_accessible()
}

fn is_canonical(address: u64, linear_address_bits: u8) -> bool {
    let lower_mask = (1u64 << linear_address_bits) - 1;
    let upper_mask = !lower_mask;
    let sign_bit = 1u64 << (linear_address_bits - 1);
    let expected_upper = if address & sign_bit == 0 {
        0
    } else {
        upper_mask
    };
    address & upper_mask == expected_upper
}
