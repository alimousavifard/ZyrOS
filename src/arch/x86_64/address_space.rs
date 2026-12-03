//! x86-64 address spaces backed by detached native page tables.
//!
//! This adapter composes the platform-neutral address-space registry with the
//! current x86-64 detached page-table builder. Mapping counts are committed to
//! the registry only after the page-table operation succeeds. The hierarchy
//! remains detached: this module never writes CR3 or invalidates TLB entries.

use crate::memory::{
    AddressSpaceError, AddressSpaceId, AddressSpaceInfo, AddressSpaceRecordHandle,
    AddressSpaceRegistry, AddressSpaceState, FrameAllocatorError, MemoryRegionSource,
    PageMapping, PagePermissions, PhysicalFrame, PhysicalFrameAllocator, VirtualAddress,
};

use super::paging_build::{
    DetachedPageTable, DetachedPageTranslation, PageTableBuildError,
    ReclaimedPageTableFrames,
};

/// Errors returned by a registry-backed detached x86-64 address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisteredAddressSpaceError {
    Registry(AddressSpaceError),
    PageTable(PageTableBuildError),
    InitialStateMustBeBuilding,
    MappingCountMismatch,
    GuardCountMismatch,
    PageTableBranchCountMismatch,
    AddressSpaceRetired,
    GuardPagesRemain,
    RegistryCommitFailed,
    FrameAllocator(FrameAllocatorError),
}

impl RegisteredAddressSpaceError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registry(error) => error.as_str(),
            Self::PageTable(error) => error.as_str(),
            Self::InitialStateMustBeBuilding => {
                "a new detached page table can only attach to a Building address space"
            }
            Self::MappingCountMismatch => {
                "portable address-space mapping count differs from the native page table"
            }
            Self::GuardCountMismatch => {
                "portable address-space guard count differs from the native page table"
            }
            Self::PageTableBranchCountMismatch => {
                "portable address-space page-table branch count differs from the native hierarchy"
            }
            Self::AddressSpaceRetired => "the address space has already been retired",
            Self::GuardPagesRemain => "guard pages must be released before the address space can be retired",
            Self::RegistryCommitFailed => {
                "address-space registry commit failed after a native page-table operation"
            }
            Self::FrameAllocator(error) => error.as_str(),
        }
    }
}

/// A detached x86-64 page-table hierarchy whose mapping and guard counts,
/// lifecycle, and identity are synchronized with one portable registry handle.
///
/// The adapter exclusively borrows only its own registry slot. Other distinct
/// address-space records may remain attached through separate handles.
///
/// Dropping this adapter does not free page-table frames. The caller retains
/// those ownership tokens in the frame workspace and may return them to the
/// physical allocator after the adapter and page-table borrow have ended.
pub struct RegisteredAddressSpace<
    'record,
    'view,
    'table_slots,
    'allocator,
> {
    record: AddressSpaceRecordHandle<'record>,
    page_table: DetachedPageTable<'view, 'table_slots, 'allocator>,
}

/// Reclamation transaction for a retired registered address space.
///
/// The registry record remains occupied until every page-table frame token has
/// been returned to the physical allocator. If a release fails, the remaining
/// tokens stay owned by this handle and `release_all` may be retried.
#[must_use = "call release_all to return page-table frames and destroy the registry record"]
pub struct ReclaimedRegisteredAddressSpace<
    'record,
    'table_slots,
    'allocator,
    S: MemoryRegionSource,
> {
    id: AddressSpaceId,
    record: Option<AddressSpaceRecordHandle<'record>>,
    frames: ReclaimedPageTableFrames<'table_slots, 'allocator, S>,
}

impl<'record, 'table_slots, 'allocator, S: MemoryRegionSource>
    ReclaimedRegisteredAddressSpace<'record, 'table_slots, 'allocator, S>
{
    pub const fn id(&self) -> AddressSpaceId {
        self.id
    }

    pub fn remaining_frames(&self) -> usize {
        self.frames.remaining_frames()
    }

    pub const fn is_destroyed(&self) -> bool {
        self.record.is_none()
    }

    /// Release remaining page-table frames and clear the retired registry slot.
    ///
    /// On allocator failure, the failing token remains owned and a later call
    /// can retry. If all frames have been returned but registry destruction
    /// fails, a subsequent call retries the registry step without double-free.
    pub fn release_all(&mut self) -> Result<usize, RegisteredAddressSpaceError> {
        let released = self
            .frames
            .release_all()
            .map_err(RegisteredAddressSpaceError::FrameAllocator)?;

        if self.frames.remaining_frames() == 0 {
            let destroy_result = match self.record.as_mut() {
                Some(record) => record.destroy_retired(),
                None => Ok(()),
            };
            destroy_result.map_err(RegisteredAddressSpaceError::Registry)?;
            self.record = None;
        }

        Ok(released)
    }
}

impl<'record, 'view, 'table_slots, 'allocator>
    RegisteredAddressSpace<'record, 'view, 'table_slots, 'allocator>
{
    /// Attach a native detached page table to one registry record.
    ///
    /// This convenience constructor borrows the registry for the adapter's
    /// lifetime. Use `attach_record` with `AddressSpaceRegistry::lease_two_mut`
    /// when two or more distinct spaces must remain attached simultaneously.
    pub fn attach<'slots>(
        registry: &'record mut AddressSpaceRegistry<'slots>,
        id: AddressSpaceId,
        page_table: DetachedPageTable<'view, 'table_slots, 'allocator>,
    ) -> Result<Self, RegisteredAddressSpaceError> {
        let record = registry
            .lease_mut(id)
            .map_err(RegisteredAddressSpaceError::Registry)?;
        Self::attach_record(record, page_table)
    }

    /// Attach using an exclusive handle to one specific registry slot.
    pub fn attach_record(
        record: AddressSpaceRecordHandle<'record>,
        page_table: DetachedPageTable<'view, 'table_slots, 'allocator>,
    ) -> Result<Self, RegisteredAddressSpaceError> {
        let info = record
            .info()
            .map_err(RegisteredAddressSpaceError::Registry)?;

        if info.state() != AddressSpaceState::Building {
            return Err(RegisteredAddressSpaceError::InitialStateMustBeBuilding);
        }

        if info.mapping_count() != page_table.mapping_count() {
            return Err(RegisteredAddressSpaceError::MappingCountMismatch);
        }
        if info.guard_count() != page_table.guard_count() {
            return Err(RegisteredAddressSpaceError::GuardCountMismatch);
        }
        let native_branch_count = page_table
            .used_table_frames()
            .checked_sub(1)
            .ok_or(RegisteredAddressSpaceError::PageTableBranchCountMismatch)?;
        if info.page_table_branch_count() != native_branch_count {
            return Err(RegisteredAddressSpaceError::PageTableBranchCountMismatch);
        }

        Ok(Self {
            record,
            page_table,
        })
    }

    /// Install a native 4 KiB mapping and then commit its count to the record.
    ///
    /// If the record unexpectedly rejects the commit, the newly installed
    /// leaf is rolled back before the error is returned.
    pub fn map_4k(
        &mut self,
        mapping: PageMapping,
        backing_frame: &PhysicalFrame<'allocator>,
    ) -> Result<(), RegisteredAddressSpaceError> {
        let info = self.checked_info()?;
        if info.state() == AddressSpaceState::Retired {
            return Err(RegisteredAddressSpaceError::AddressSpaceRetired);
        }
        if info.mapping_count() == usize::MAX {
            return Err(RegisteredAddressSpaceError::Registry(
                AddressSpaceError::MappingCountOverflow,
            ));
        }

        let previous_branch_count = info.page_table_branch_count();
        self.page_table
            .map_4k(mapping, backing_frame)
            .map_err(RegisteredAddressSpaceError::PageTable)?;

        if let Err(error) = self.record.record_mapping_added() {
            return match self.page_table.unmap_4k(mapping.virtual_start()) {
                Ok(Some(_)) => Err(RegisteredAddressSpaceError::Registry(error)),
                _ => Err(RegisteredAddressSpaceError::RegistryCommitFailed),
            };
        }

        if let Err(error) = self.sync_page_table_branches(previous_branch_count) {
            let rollback = self.page_table.unmap_4k(mapping.virtual_start());
            let mapping_rollback = self.record.record_mapping_removed();
            return match (rollback, mapping_rollback) {
                (Ok(Some(_)), Ok(())) => Err(error),
                _ => Err(RegisteredAddressSpaceError::RegistryCommitFailed),
            };
        }

        Ok(())
    }

    /// Update permissions on an existing 4 KiB leaf in this detached space.
    /// Mapping accounting is unchanged because the virtual-to-physical mapping
    /// remains installed. No TLB invalidation is performed while the root is
    /// detached.
    pub fn protect_4k(
        &mut self,
        virtual_address: VirtualAddress,
        permissions: PagePermissions,
    ) -> Result<Option<DetachedPageTranslation>, RegisteredAddressSpaceError> {
        let info = self.checked_info()?;
        if info.state() == AddressSpaceState::Retired {
            return Err(RegisteredAddressSpaceError::AddressSpaceRetired);
        }

        self.page_table
            .protect_4k(virtual_address, permissions)
            .map_err(RegisteredAddressSpaceError::PageTable)
    }

    /// Reserve one non-present 4 KiB guard page in this detached address space.
    ///
    /// Guard pages are tracked separately from present mappings and therefore
    /// do not change the registry mapping count.
    pub fn reserve_guard_4k(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<(), RegisteredAddressSpaceError> {
        let info = self.checked_info()?;
        if info.state() == AddressSpaceState::Retired {
            return Err(RegisteredAddressSpaceError::AddressSpaceRetired);
        }

        if info.guard_count() == usize::MAX {
            return Err(RegisteredAddressSpaceError::Registry(
                AddressSpaceError::GuardCountOverflow,
            ));
        }

        let previous_branch_count = info.page_table_branch_count();
        self.page_table
            .reserve_guard_4k(virtual_address)
            .map_err(RegisteredAddressSpaceError::PageTable)?;

        if let Err(error) = self.record.record_guard_added() {
            return match self.page_table.release_guard_4k(virtual_address) {
                Ok(true) => Err(RegisteredAddressSpaceError::Registry(error)),
                _ => Err(RegisteredAddressSpaceError::RegistryCommitFailed),
            };
        }

        if let Err(error) = self.sync_page_table_branches(previous_branch_count) {
            let rollback = self.page_table.release_guard_4k(virtual_address);
            let guard_rollback = self.record.record_guard_removed();
            return match (rollback, guard_rollback) {
                (Ok(true), Ok(())) => Err(error),
                _ => Err(RegisteredAddressSpaceError::RegistryCommitFailed),
            };
        }

        Ok(())
    }

    /// Release a guard page. Returns `false` if the address has no page-table
    /// path or no leaf at that location.
    pub fn release_guard_4k(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<bool, RegisteredAddressSpaceError> {
        let info = self.checked_info()?;
        if info.state() == AddressSpaceState::Retired {
            return Err(RegisteredAddressSpaceError::AddressSpaceRetired);
        }

        let previous_branch_count = info.page_table_branch_count();
        let released = self
            .page_table
            .release_guard_4k(virtual_address)
            .map_err(RegisteredAddressSpaceError::PageTable)?;

        if released {
            if let Err(error) = self.record.record_guard_removed() {
                return match self.page_table.reserve_guard_4k(virtual_address) {
                    Ok(()) => Err(RegisteredAddressSpaceError::Registry(error)),
                    Err(_) => Err(RegisteredAddressSpaceError::RegistryCommitFailed),
                };
            }

            if let Err(error) = self.sync_page_table_branches(previous_branch_count) {
                let rollback = self.page_table.reserve_guard_4k(virtual_address);
                let guard_rollback = self.record.record_guard_added();
                return match (rollback, guard_rollback) {
                    (Ok(()), Ok(())) => Err(error),
                    _ => Err(RegisteredAddressSpaceError::RegistryCommitFailed),
                };
            }
        }

        Ok(released)
    }

    /// Remove a native 4 KiB mapping and update the record only when present.
    ///
    /// The returned translation does not transfer or release ownership of the
    /// backing physical frame. A missing page returns `Ok(None)` and leaves
    /// the record count unchanged.
    pub fn unmap_4k(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<Option<DetachedPageTranslation>, RegisteredAddressSpaceError> {
        let info = self.checked_info()?;
        if info.state() == AddressSpaceState::Retired {
            return Err(RegisteredAddressSpaceError::AddressSpaceRetired);
        }

        let previous_branch_count = info.page_table_branch_count();
        let removed = self
            .page_table
            .unmap_4k(virtual_address)
            .map_err(RegisteredAddressSpaceError::PageTable)?;

        if removed.is_some() {
            self.record
                .record_mapping_removed()
                .map_err(|_| RegisteredAddressSpaceError::RegistryCommitFailed)?;
            self.sync_page_table_branches(previous_branch_count)?;
        }

        Ok(removed)
    }

    /// Translate an address through this detached native hierarchy.
    pub fn translate(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<Option<DetachedPageTranslation>, RegisteredAddressSpaceError> {
        self.checked_info()?;
        self.page_table
            .translate(virtual_address)
            .map_err(RegisteredAddressSpaceError::PageTable)
    }

    /// Verify a mapping against the native walker and its owned backing token.
    pub fn verify_mapping(
        &mut self,
        mapping: PageMapping,
        backing_frame: &PhysicalFrame<'allocator>,
    ) -> Result<(), RegisteredAddressSpaceError> {
        self.checked_info()?;
        self.page_table
            .verify_mapping(mapping, backing_frame)
            .map_err(RegisteredAddressSpaceError::PageTable)
    }

    /// Transition this logical address space from Building to Ready.
    pub fn mark_ready(&mut self) -> Result<(), RegisteredAddressSpaceError> {
        self.checked_info()?;
        self.record
            .mark_ready()
            .map_err(RegisteredAddressSpaceError::Registry)
    }

    /// Retire this address space. Retirement is rejected while mappings or
    /// non-present guard reservations remain.
    ///
    /// Retirement does not free page-table frames or backing frames. The
    /// caller must drop this adapter, then explicitly return owned frame tokens.
    pub fn retire(&mut self) -> Result<(), RegisteredAddressSpaceError> {
        let info = self.checked_info()?;
        if info.guard_count() != 0 {
            return Err(RegisteredAddressSpaceError::GuardPagesRemain);
        }
        self.record
            .retire()
            .map_err(RegisteredAddressSpaceError::Registry)
    }

    /// Begin destruction of a fully detached address space.
    ///
    /// The method first audits the registry counts and performs a read-only
    /// page-table reclamation preflight. It then retires the registry record
    /// and transfers the page-table frame tokens into a retryable reclamation
    /// handle. The registry slot is destroyed only after `release_all` returns
    /// every table frame to the allocator.
    ///
    /// Mapped data frames are not owned or released by this operation; callers
    /// must unmap their leaves and reclaim backing frames separately.
    ///
    /// # Safety
    /// The caller must guarantee that this address-space root has never been
    /// loaded into CR3 on any CPU and that no CPU or external code retains a
    /// reference to the root or any intermediate page-table frame.
    pub unsafe fn begin_destruction<S: MemoryRegionSource>(
        mut self,
        allocator: &'table_slots mut PhysicalFrameAllocator<'allocator, S>,
    ) -> Result<
        ReclaimedRegisteredAddressSpace<'record, 'table_slots, 'allocator, S>,
        (RegisteredAddressSpaceError, Self),
    > {
        let info = match self.checked_info() {
            Ok(info) => info,
            Err(error) => return Err((error, self)),
        };

        if info.state() == AddressSpaceState::Retired {
            return Err((RegisteredAddressSpaceError::AddressSpaceRetired, self));
        }
        if info.mapping_count() != 0 {
            return Err((
                RegisteredAddressSpaceError::Registry(AddressSpaceError::MappingsRemain),
                self,
            ));
        }
        if info.guard_count() != 0 {
            return Err((RegisteredAddressSpaceError::GuardPagesRemain, self));
        }
        if info.page_table_branch_count() != 0 {
            return Err((
                RegisteredAddressSpaceError::Registry(AddressSpaceError::PageTableBranchesRemain),
                self,
            ));
        }

        if let Err(error) = self.page_table.validate_reclaimable(allocator) {
            return Err((RegisteredAddressSpaceError::PageTable(error), self));
        }

        let RegisteredAddressSpace { mut record, page_table } = self;
        if let Err(error) = record.retire() {
            return Err((
                RegisteredAddressSpaceError::Registry(error),
                RegisteredAddressSpace { record, page_table },
            ));
        }

        match unsafe { page_table.into_reclaimable_frames(allocator) } {
            Ok(frames) => Ok(ReclaimedRegisteredAddressSpace {
                id: info.id(),
                record: Some(record),
                frames,
            }),
            Err((error, page_table)) => {
                record.restore_state_after_failed_destruction(info.state());
                let restored_state = record.info().map(|restored| restored.state());
                if restored_state != Ok(info.state()) {
                    return Err((
                        RegisteredAddressSpaceError::RegistryCommitFailed,
                        RegisteredAddressSpace { record, page_table },
                    ));
                }
                Err((
                    RegisteredAddressSpaceError::PageTable(error),
                    RegisteredAddressSpace { record, page_table },
                ))
            }
        }
    }

    pub fn id(&self) -> AddressSpaceId {
        self.record.id()
    }

    pub fn info(&self) -> Result<AddressSpaceInfo, RegisteredAddressSpaceError> {
        self.checked_info()
    }

    pub const fn mapping_count(&self) -> usize {
        self.page_table.mapping_count()
    }

    pub const fn guard_count(&self) -> usize {
        self.page_table.guard_count()
    }

    /// Number of active intermediate page-table frames below the root.
    pub const fn page_table_branch_count(&self) -> usize {
        self.page_table.used_table_frames() - 1
    }

    pub fn root_physical_address(&self) -> u64 {
        self.page_table.root_physical_address()
    }

    pub const fn levels(&self) -> u8 {
        self.page_table.levels()
    }

    pub const fn physical_address_bits(&self) -> u8 {
        self.page_table.physical_address_bits()
    }

    fn checked_info(&self) -> Result<AddressSpaceInfo, RegisteredAddressSpaceError> {
        let info = self
            .record
            .info()
            .map_err(RegisteredAddressSpaceError::Registry)?;

        if info.mapping_count() != self.page_table.mapping_count() {
            return Err(RegisteredAddressSpaceError::MappingCountMismatch);
        }
        if info.guard_count() != self.page_table.guard_count() {
            return Err(RegisteredAddressSpaceError::GuardCountMismatch);
        }
        let native_branch_count = self
            .page_table
            .used_table_frames()
            .checked_sub(1)
            .ok_or(RegisteredAddressSpaceError::PageTableBranchCountMismatch)?;
        if info.page_table_branch_count() != native_branch_count {
            return Err(RegisteredAddressSpaceError::PageTableBranchCountMismatch);
        }

        Ok(info)
    }

    fn sync_page_table_branches(
        &mut self,
        previous_count: usize,
    ) -> Result<(), RegisteredAddressSpaceError> {
        let current_count = self
            .page_table
            .used_table_frames()
            .checked_sub(1)
            .ok_or(RegisteredAddressSpaceError::PageTableBranchCountMismatch)?;

        if current_count > previous_count {
            self.record
                .record_page_table_branches_added(current_count - previous_count)
                .map_err(RegisteredAddressSpaceError::Registry)?;
        } else if current_count < previous_count {
            self.record
                .record_page_table_branches_removed(previous_count - current_count)
                .map_err(RegisteredAddressSpaceError::Registry)?;
        }

        Ok(())
    }
}
