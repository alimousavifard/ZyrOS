// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral address-space identity and lifecycle bookkeeping.
//!
//! This module deliberately does not create page tables, switch address
//! spaces, or own mapped physical frames. Architecture backends perform those
//! operations and report successful mapping changes to this small registry.
//! The registry uses caller-provided storage and never allocates from a heap.

/// Stable identity assigned to one address-space record during this boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AddressSpaceId(u64);

impl AddressSpaceId {
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Logical lifecycle state of an address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSpaceState {
    /// The address space is being assembled; mappings may be added or removed.
    Building,
    /// The address space is complete enough for a backend to consider using.
    /// This state does not mean that the address space is active on a CPU.
    Ready,
    /// No mappings, guards, or intermediate page-table branches remain.
    /// The detached root token is returned by the architecture owner after the
    /// adapter is dropped; it is not counted as a branch.
    Retired,
}

/// Read-only snapshot of one address-space record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressSpaceInfo {
    id: AddressSpaceId,
    state: AddressSpaceState,
    mapping_count: usize,
    guard_count: usize,
    page_table_branch_count: usize,
}

impl AddressSpaceInfo {
    pub const fn id(self) -> AddressSpaceId {
        self.id
    }

    pub const fn state(self) -> AddressSpaceState {
        self.state
    }

    /// Number of mappings the caller has successfully reported to the registry.
    pub const fn mapping_count(self) -> usize {
        self.mapping_count
    }

    /// Number of non-present guard reservations owned by this address space.
    pub const fn guard_count(self) -> usize {
        self.guard_count
    }

    /// Number of active intermediate page-table frames below the root.
    ///
    /// This is backend-reported lifecycle accounting. It excludes the root
    /// frame and does not count mapped data frames, which remain caller-owned.
    pub const fn page_table_branch_count(self) -> usize {
        self.page_table_branch_count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AddressSpaceRecord {
    id: AddressSpaceId,
    state: AddressSpaceState,
    mapping_count: usize,
    guard_count: usize,
    page_table_branch_count: usize,
}

/// One caller-owned registry slot. Initialize storage with `AddressSpaceSlot::EMPTY`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressSpaceSlot {
    record: Option<AddressSpaceRecord>,
}

impl AddressSpaceSlot {
    pub const EMPTY: Self = Self { record: None };
}

/// Errors returned by the bounded address-space registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSpaceError {
    WorkspaceFull,
    IdentifierExhausted,
    UnknownAddressSpace,
    InvalidStateTransition,
    MappingsRemain,
    MappingCountOverflow,
    MappingCountUnderflow,
    GuardCountOverflow,
    GuardCountUnderflow,
    GuardPagesRemain,
    PageTableBranchesRemain,
    PageTableBranchCountOverflow,
    PageTableBranchCountUnderflow,
    SameAddressSpace,
}

impl AddressSpaceError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WorkspaceFull => "address-space registry workspace is full",
            Self::IdentifierExhausted => "address-space identifier space is exhausted",
            Self::UnknownAddressSpace => "address-space identifier is not registered",
            Self::InvalidStateTransition => "address-space lifecycle transition is invalid",
            Self::MappingsRemain => "address space cannot be retired while mappings remain",
            Self::MappingCountOverflow => "address-space mapping count overflows",
            Self::MappingCountUnderflow => "address-space mapping count is inconsistent",
            Self::GuardCountOverflow => "address-space guard count overflows",
            Self::GuardCountUnderflow => "address-space guard count is inconsistent",
            Self::GuardPagesRemain => {
                "address space cannot be retired while guard reservations remain"
            }
            Self::PageTableBranchesRemain => {
                "address space cannot be retired while intermediate page-table frames remain"
            }
            Self::PageTableBranchCountOverflow => "address-space page-table branch count overflows",
            Self::PageTableBranchCountUnderflow => {
                "address-space page-table branch count is inconsistent"
            }
            Self::SameAddressSpace => {
                "two mutable address-space handles require distinct identifiers"
            }
        }
    }
}

/// Exclusive handle to one registry record.
///
/// Handles borrow individual slots rather than the whole registry. This lets a
/// caller safely hold mutable handles to two different address spaces at once,
/// while Rust's borrowing rules prevent aliasing the same slot.
pub struct AddressSpaceRecordHandle<'slot> {
    slot: &'slot mut AddressSpaceSlot,
    id: AddressSpaceId,
}

impl<'slot> AddressSpaceRecordHandle<'slot> {
    fn record(&self) -> Result<&AddressSpaceRecord, AddressSpaceError> {
        match self.slot.record.as_ref() {
            Some(record) if record.id == self.id => Ok(record),
            _ => Err(AddressSpaceError::UnknownAddressSpace),
        }
    }

    fn record_mut(&mut self) -> Result<&mut AddressSpaceRecord, AddressSpaceError> {
        match self.slot.record.as_mut() {
            Some(record) if record.id == self.id => Ok(record),
            _ => Err(AddressSpaceError::UnknownAddressSpace),
        }
    }

    pub const fn id(&self) -> AddressSpaceId {
        self.id
    }

    pub fn info(&self) -> Result<AddressSpaceInfo, AddressSpaceError> {
        let record = self.record()?;
        Ok(AddressSpaceInfo {
            id: record.id,
            state: record.state,
            mapping_count: record.mapping_count,
            guard_count: record.guard_count,
            page_table_branch_count: record.page_table_branch_count,
        })
    }

    /// Commit one successful backend mapping operation to this record.
    pub fn record_mapping_added(&mut self) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.mapping_count = record
            .mapping_count
            .checked_add(1)
            .ok_or(AddressSpaceError::MappingCountOverflow)?;
        Ok(())
    }

    /// Commit one successful backend unmapping operation to this record.
    pub fn record_mapping_removed(&mut self) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.mapping_count = record
            .mapping_count
            .checked_sub(1)
            .ok_or(AddressSpaceError::MappingCountUnderflow)?;
        Ok(())
    }

    /// Commit one guard reservation after the architecture backend installs it.
    pub fn record_guard_added(&mut self) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.guard_count = record
            .guard_count
            .checked_add(1)
            .ok_or(AddressSpaceError::GuardCountOverflow)?;
        Ok(())
    }

    /// Commit one guard release after the architecture backend removes it.
    pub fn record_guard_removed(&mut self) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.guard_count = record
            .guard_count
            .checked_sub(1)
            .ok_or(AddressSpaceError::GuardCountUnderflow)?;
        Ok(())
    }

    /// Commit intermediate page-table frames added by the attached backend.
    /// The root frame is excluded; mapped data frames are not owned here.
    pub fn record_page_table_branches_added(
        &mut self,
        count: usize,
    ) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        if count == 0 {
            return Ok(());
        }
        record.page_table_branch_count = record
            .page_table_branch_count
            .checked_add(count)
            .ok_or(AddressSpaceError::PageTableBranchCountOverflow)?;
        Ok(())
    }

    /// Commit intermediate page-table frames reclaimed by the attached backend.
    pub fn record_page_table_branches_removed(
        &mut self,
        count: usize,
    ) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        if count == 0 {
            return Ok(());
        }
        record.page_table_branch_count = record
            .page_table_branch_count
            .checked_sub(count)
            .ok_or(AddressSpaceError::PageTableBranchCountUnderflow)?;
        Ok(())
    }

    pub fn mark_ready(&mut self) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state != AddressSpaceState::Building {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.state = AddressSpaceState::Ready;
        Ok(())
    }

    pub fn retire(&mut self) -> Result<(), AddressSpaceError> {
        let record = self.record_mut()?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        if record.mapping_count != 0 {
            return Err(AddressSpaceError::MappingsRemain);
        }
        if record.guard_count != 0 {
            return Err(AddressSpaceError::GuardPagesRemain);
        }
        if record.page_table_branch_count != 0 {
            return Err(AddressSpaceError::PageTableBranchesRemain);
        }
        record.state = AddressSpaceState::Retired;
        Ok(())
    }

    /// Remove this retired record from its registry slot after backend-owned
    /// resources have been reclaimed successfully.
    pub(crate) fn destroy_retired(&mut self) -> Result<(), AddressSpaceError> {
        let record = self.record()?;
        if record.state != AddressSpaceState::Retired
            || record.mapping_count != 0
            || record.guard_count != 0
            || record.page_table_branch_count != 0
        {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        self.slot.record = None;
        Ok(())
    }

    /// Restore the pre-retirement state if a backend reclamation preflight
    /// unexpectedly fails after the record was retired. The exclusive handle
    /// prevents any other registry operation from observing the intermediate
    /// state.
    pub(crate) fn restore_state_after_failed_destruction(
        &mut self,
        previous_state: AddressSpaceState,
    ) {
        if previous_state == AddressSpaceState::Retired {
            return;
        }
        if let Some(record) = self.slot.record.as_mut() {
            if record.id == self.id
                && record.state == AddressSpaceState::Retired
                && record.mapping_count == 0
                && record.guard_count == 0
                && record.page_table_branch_count == 0
            {
                record.state = previous_state;
            }
        }
    }
}

/// Fixed-capacity registry for logical address-space lifecycles.
///
/// The caller owns the storage. IDs are monotonically increasing and are not
/// reused after a record is destroyed, preventing an old ID from accidentally
/// referring to a later address space in the same boot.
pub struct AddressSpaceRegistry<'slots> {
    slots: &'slots mut [AddressSpaceSlot],
    next_id: u64,
}

impl<'slots> AddressSpaceRegistry<'slots> {
    /// Initialize a registry over dedicated caller-owned storage.
    ///
    /// Existing entries in `slots` are cleared. The storage must not be shared
    /// with another live registry.
    pub fn new(slots: &'slots mut [AddressSpaceSlot]) -> Self {
        for slot in slots.iter_mut() {
            slot.record = None;
        }

        Self { slots, next_id: 1 }
    }

    /// Create a new logical address-space record in the `Building` state.
    pub fn create(&mut self) -> Result<AddressSpaceId, AddressSpaceError> {
        let slot_index = self
            .slots
            .iter()
            .position(|slot| slot.record.is_none())
            .ok_or(AddressSpaceError::WorkspaceFull)?;
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or(AddressSpaceError::IdentifierExhausted)?;
        let id = AddressSpaceId(self.next_id);

        self.slots[slot_index].record = Some(AddressSpaceRecord {
            id,
            state: AddressSpaceState::Building,
            mapping_count: 0,
            guard_count: 0,
            page_table_branch_count: 0,
        });
        self.next_id = next_id;
        Ok(id)
    }

    /// Exclusively borrow one existing record without borrowing the entire registry.
    pub fn lease_mut<'a>(
        &'a mut self,
        id: AddressSpaceId,
    ) -> Result<AddressSpaceRecordHandle<'a>, AddressSpaceError> {
        let slot_index = self
            .find_slot(id)
            .ok_or(AddressSpaceError::UnknownAddressSpace)?;
        Ok(AddressSpaceRecordHandle {
            slot: &mut self.slots[slot_index],
            id,
        })
    }

    /// Exclusively borrow two distinct records at the same time.
    ///
    /// The returned handles refer to disjoint registry slots. Requesting the
    /// same ID twice is rejected before either slot is borrowed.
    pub fn lease_two_mut<'a>(
        &'a mut self,
        first: AddressSpaceId,
        second: AddressSpaceId,
    ) -> Result<(AddressSpaceRecordHandle<'a>, AddressSpaceRecordHandle<'a>), AddressSpaceError>
    {
        if first == second {
            return Err(AddressSpaceError::SameAddressSpace);
        }

        let first_index = self
            .find_slot(first)
            .ok_or(AddressSpaceError::UnknownAddressSpace)?;
        let second_index = self
            .find_slot(second)
            .ok_or(AddressSpaceError::UnknownAddressSpace)?;

        let (first_slot, second_slot) = if first_index < second_index {
            let (before_second, from_second) = self.slots.split_at_mut(second_index);
            (&mut before_second[first_index], &mut from_second[0])
        } else {
            let (before_first, from_first) = self.slots.split_at_mut(first_index);
            (&mut from_first[0], &mut before_first[second_index])
        };

        Ok((
            AddressSpaceRecordHandle {
                slot: first_slot,
                id: first,
            },
            AddressSpaceRecordHandle {
                slot: second_slot,
                id: second,
            },
        ))
    }

    /// Mark a fully prepared address space as ready for a future backend.
    pub fn mark_ready(&mut self, id: AddressSpaceId) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state != AddressSpaceState::Building {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.state = AddressSpaceState::Ready;
        Ok(())
    }

    /// Record one mapping after the architecture backend successfully installs it.
    ///
    /// This updates lifecycle bookkeeping only; it does not modify a page table.
    pub fn record_mapping_added(&mut self, id: AddressSpaceId) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.mapping_count = record
            .mapping_count
            .checked_add(1)
            .ok_or(AddressSpaceError::MappingCountOverflow)?;
        Ok(())
    }

    /// Record one mapping after the architecture backend successfully removes it.
    ///
    /// This updates lifecycle bookkeeping only; it does not modify a page table
    /// or release the physical frame that was previously mapped.
    pub fn record_mapping_removed(&mut self, id: AddressSpaceId) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.mapping_count = record
            .mapping_count
            .checked_sub(1)
            .ok_or(AddressSpaceError::MappingCountUnderflow)?;
        Ok(())
    }

    /// Record one guard reservation after the architecture backend installs it.
    ///
    /// Guard reservations are non-present leaves and are tracked separately
    /// from present mappings so retirement cannot discard a live guard marker.
    pub fn record_guard_added(&mut self, id: AddressSpaceId) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.guard_count = record
            .guard_count
            .checked_add(1)
            .ok_or(AddressSpaceError::GuardCountOverflow)?;
        Ok(())
    }

    /// Record one guard release after the architecture backend removes it.
    pub fn record_guard_removed(&mut self, id: AddressSpaceId) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        record.guard_count = record
            .guard_count
            .checked_sub(1)
            .ok_or(AddressSpaceError::GuardCountUnderflow)?;
        Ok(())
    }

    /// Record intermediate page-table frames added by an architecture backend.
    pub fn record_page_table_branches_added(
        &mut self,
        id: AddressSpaceId,
        count: usize,
    ) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        if count == 0 {
            return Ok(());
        }
        record.page_table_branch_count = record
            .page_table_branch_count
            .checked_add(count)
            .ok_or(AddressSpaceError::PageTableBranchCountOverflow)?;
        Ok(())
    }

    /// Record intermediate page-table frames reclaimed by an architecture backend.
    pub fn record_page_table_branches_removed(
        &mut self,
        id: AddressSpaceId,
        count: usize,
    ) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        if count == 0 {
            return Ok(());
        }
        record.page_table_branch_count = record
            .page_table_branch_count
            .checked_sub(count)
            .ok_or(AddressSpaceError::PageTableBranchCountUnderflow)?;
        Ok(())
    }

    /// Retire an address space after all mappings and guard reservations are removed.
    pub fn retire(&mut self, id: AddressSpaceId) -> Result<(), AddressSpaceError> {
        let record = self.record_mut(id)?;
        if record.state == AddressSpaceState::Retired {
            return Err(AddressSpaceError::InvalidStateTransition);
        }
        if record.mapping_count != 0 {
            return Err(AddressSpaceError::MappingsRemain);
        }
        if record.guard_count != 0 {
            return Err(AddressSpaceError::GuardPagesRemain);
        }
        if record.page_table_branch_count != 0 {
            return Err(AddressSpaceError::PageTableBranchesRemain);
        }
        record.state = AddressSpaceState::Retired;
        Ok(())
    }

    /// Destroy a retired record and return its registry slot to the workspace.
    pub fn destroy(&mut self, id: AddressSpaceId) -> Result<(), AddressSpaceError> {
        let mut record = self.lease_mut(id)?;
        record.destroy_retired()
    }

    /// Return a snapshot of a registered address space.
    pub fn info(&self, id: AddressSpaceId) -> Result<AddressSpaceInfo, AddressSpaceError> {
        let record = self
            .find_record(id)
            .ok_or(AddressSpaceError::UnknownAddressSpace)?;
        Ok(AddressSpaceInfo {
            id: record.id,
            state: record.state,
            mapping_count: record.mapping_count,
            guard_count: record.guard_count,
            page_table_branch_count: record.page_table_branch_count,
        })
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn used(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.record.is_some())
            .count()
    }

    pub fn available(&self) -> usize {
        self.capacity() - self.used()
    }

    fn find_slot(&self, id: AddressSpaceId) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.record.as_ref().map(|record| record.id) == Some(id))
    }

    fn find_record(&self, id: AddressSpaceId) -> Option<AddressSpaceRecord> {
        self.find_slot(id)
            .and_then(|index| self.slots[index].record)
    }

    fn record_mut(
        &mut self,
        id: AddressSpaceId,
    ) -> Result<&mut AddressSpaceRecord, AddressSpaceError> {
        let slot_index = self
            .find_slot(id)
            .ok_or(AddressSpaceError::UnknownAddressSpace)?;
        self.slots[slot_index]
            .record
            .as_mut()
            .ok_or(AddressSpaceError::UnknownAddressSpace)
    }
}
