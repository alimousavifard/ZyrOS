//! x86-64 address spaces backed by detached native page tables.
//!
//! This adapter composes the platform-neutral address-space registry with the
//! current x86-64 detached page-table builder. Mapping counts are committed to
//! the registry only after the page-table operation succeeds. The hierarchy
//! remains detached: this module never writes CR3 or invalidates TLB entries.

use crate::memory::{
    AddressSpaceError, AddressSpaceId, AddressSpaceInfo, AddressSpaceRegistry,
    AddressSpaceState, PageMapping, PhysicalFrame, VirtualAddress,
};

use super::paging_build::{
    DetachedPageTable, DetachedPageTranslation, PageTableBuildError,
};

/// Errors returned by a registry-backed detached x86-64 address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisteredAddressSpaceError {
    Registry(AddressSpaceError),
    PageTable(PageTableBuildError),
    InitialStateMustBeBuilding,
    MappingCountMismatch,
    AddressSpaceRetired,
    RegistryCommitFailed,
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
            Self::AddressSpaceRetired => "the address space has already been retired",
            Self::RegistryCommitFailed => {
                "address-space registry commit failed after a native page-table operation"
            }
        }
    }
}

/// A detached x86-64 page-table hierarchy whose lifecycle and mapping count
/// are synchronized with a portable `AddressSpaceRegistry` record.
///
/// The registry is exclusively borrowed for the lifetime of this adapter.
/// Callers therefore cannot independently change the record while native
/// mapping operations are in progress.
///
/// Dropping this adapter does not free page-table frames. The caller retains
/// those ownership tokens in the frame workspace and may return them to the
/// physical allocator after the adapter and page-table borrow have ended.
pub struct RegisteredAddressSpace<
    'registry,
    'registry_slots,
    'view,
    'table_slots,
    'allocator,
> {
    registry: &'registry mut AddressSpaceRegistry<'registry_slots>,
    id: AddressSpaceId,
    page_table: DetachedPageTable<'view, 'table_slots, 'allocator>,
}

impl<'registry, 'registry_slots, 'view, 'table_slots, 'allocator>
    RegisteredAddressSpace<'registry, 'registry_slots, 'view, 'table_slots, 'allocator>
{
    /// Attach a newly constructed, empty native page table to a Building record.
    ///
    /// The registry and page table must begin with identical zero mapping
    /// counts. This constructor does not activate the page table.
    pub fn attach(
        registry: &'registry mut AddressSpaceRegistry<'registry_slots>,
        id: AddressSpaceId,
        page_table: DetachedPageTable<'view, 'table_slots, 'allocator>,
    ) -> Result<Self, RegisteredAddressSpaceError> {
        let info = registry
            .info(id)
            .map_err(RegisteredAddressSpaceError::Registry)?;

        if info.state() != AddressSpaceState::Building {
            return Err(RegisteredAddressSpaceError::InitialStateMustBeBuilding);
        }

        if info.mapping_count() != page_table.mapping_count() {
            return Err(RegisteredAddressSpaceError::MappingCountMismatch);
        }

        Ok(Self {
            registry,
            id,
            page_table,
        })
    }

    /// Install a native 4 KiB mapping and then commit its count to the registry.
    ///
    /// If the registry unexpectedly rejects the commit, the newly installed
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

        self.page_table
            .map_4k(mapping, backing_frame)
            .map_err(RegisteredAddressSpaceError::PageTable)?;

        if let Err(error) = self.registry.record_mapping_added(self.id) {
            return match self.page_table.unmap_4k(mapping.virtual_start()) {
                Ok(Some(_)) => Err(RegisteredAddressSpaceError::Registry(error)),
                _ => Err(RegisteredAddressSpaceError::RegistryCommitFailed),
            };
        }

        Ok(())
    }

    /// Remove a native 4 KiB mapping and update the registry only when present.
    ///
    /// The returned translation does not transfer or release ownership of the
    /// backing physical frame. A missing page returns `Ok(None)` and leaves
    /// the registry count unchanged.
    pub fn unmap_4k(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<Option<DetachedPageTranslation>, RegisteredAddressSpaceError> {
        let info = self.checked_info()?;
        if info.state() == AddressSpaceState::Retired {
            return Err(RegisteredAddressSpaceError::AddressSpaceRetired);
        }

        let removed = self
            .page_table
            .unmap_4k(virtual_address)
            .map_err(RegisteredAddressSpaceError::PageTable)?;

        if removed.is_some() {
            self.registry
                .record_mapping_removed(self.id)
                .map_err(|_| RegisteredAddressSpaceError::RegistryCommitFailed)?;
        }

        Ok(removed)
    }

    /// Translate an address through the detached native hierarchy.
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

    /// Transition the logical address space from Building to Ready.
    pub fn mark_ready(&mut self) -> Result<(), RegisteredAddressSpaceError> {
        self.checked_info()?;
        self.registry
            .mark_ready(self.id)
            .map_err(RegisteredAddressSpaceError::Registry)
    }

    /// Retire the address space. The registry rejects this while mappings remain.
    ///
    /// Retirement does not free page-table frames or backing frames. The
    /// caller must drop this adapter, then explicitly return owned frame tokens.
    pub fn retire(&mut self) -> Result<(), RegisteredAddressSpaceError> {
        self.checked_info()?;
        self.registry
            .retire(self.id)
            .map_err(RegisteredAddressSpaceError::Registry)
    }

    pub fn id(&self) -> AddressSpaceId {
        self.id
    }

    pub fn info(&self) -> Result<AddressSpaceInfo, RegisteredAddressSpaceError> {
        self.checked_info()
    }

    pub const fn mapping_count(&self) -> usize {
        self.page_table.mapping_count()
    }

    pub fn root_physical_address(&self) -> u64 {
        self.page_table.root_physical_address()
    }

    pub const fn levels(&self) -> u8 {
        self.page_table.levels()
    }

    fn checked_info(&self) -> Result<AddressSpaceInfo, RegisteredAddressSpaceError> {
        let info = self
            .registry
            .info(self.id)
            .map_err(RegisteredAddressSpaceError::Registry)?;

        if info.mapping_count() != self.page_table.mapping_count() {
            return Err(RegisteredAddressSpaceError::MappingCountMismatch);
        }

        Ok(info)
    }
}
