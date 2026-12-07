// SPDX-License-Identifier: MIT OR Apache-2.0
//! x86-64 address spaces backed by detached native page tables.
//!
//! This adapter composes the platform-neutral address-space registry with the
//! current x86-64 detached page-table builder. Mapping counts are committed to
//! the registry only after the page-table operation succeeds. The hierarchy
//! remains detached: this module never writes CR3 or invalidates TLB entries.

use crate::memory::{
    AddressSpaceError, AddressSpaceId, AddressSpaceInfo, AddressSpaceRecordHandle,
    AddressSpaceRegistry, AddressSpaceState, FrameAllocatorError, MemoryRegionSource, PageMapping,
    PagePermissions, PhysicalFrame, PhysicalFrameAllocator, PhysicalFrameBackend,
    PhysicalFrameReleaseFailure, PhysicalFrameToken, SharedPhysicalFrameError,
    SharedPhysicalFrameRef, SharedPhysicalFrameRegistry, VirtualAddress,
};

use super::frame_provider::KernelFrameProvider;
use super::paging_build::{
    DetachedPageTable, DetachedPageTranslation, PageTableBuildError, ReclaimedPageTableFrames,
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
            Self::GuardPagesRemain => {
                "guard pages must be released before the address space can be retired"
            }
            Self::RegistryCommitFailed => {
                "address-space registry commit failed after a native page-table operation"
            }
            Self::FrameAllocator(error) => error.as_str(),
        }
    }
}

/// The original failure when installing a shared-frame mapping.
///
/// A failed map releases its temporary reference only after proving that the
/// attempted leaf is absent. If the leaf may remain, or reference rollback
/// fails, [`SharedFrameMapError::into_reference`] returns the still-live token
/// so the caller can complete the matching cleanup safely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedFrameMapCause {
    Registry(SharedPhysicalFrameError),
    AddressSpace(RegisteredAddressSpaceError),
}

/// Recoverable failure from installing a mapping backed by a registered frame.
#[must_use = "inspect the cause and recover any retained reference"]
#[derive(Debug)]
pub struct SharedFrameMapError {
    cause: SharedFrameMapCause,
    rollback_error: Option<SharedPhysicalFrameError>,
    mapping_may_be_installed: bool,
    reference: Option<SharedPhysicalFrameRef>,
}

impl SharedFrameMapError {
    pub const fn cause(&self) -> SharedFrameMapCause {
        self.cause
    }

    /// Present only when releasing a temporary reference after a failed map failed.
    pub const fn rollback_error(&self) -> Option<SharedPhysicalFrameError> {
        self.rollback_error
    }

    /// True when a failed page-table operation may have left the leaf installed.
    /// In that case the returned reference must be preserved until the caller
    /// confirms whether the leaf needs to be unmapped.
    pub const fn mapping_may_be_installed(&self) -> bool {
        self.mapping_may_be_installed
    }

    /// Recover the mapping reference if rollback failed or the leaf may remain.
    pub fn into_reference(self) -> Option<SharedPhysicalFrameRef> {
        self.reference
    }

    pub const fn as_str(&self) -> &'static str {
        match self.cause {
            SharedFrameMapCause::Registry(error) => error.as_str(),
            SharedFrameMapCause::AddressSpace(error) => error.as_str(),
        }
    }
}

/// Why a shared-frame mapping could not be removed and released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedFrameUnmapCause {
    Registry(SharedPhysicalFrameError),
    AddressSpace(RegisteredAddressSpaceError),
    MappingNotFound,
    UnsupportedPageSize,
    PhysicalFrameMismatch,
    Release(SharedPhysicalFrameError),
}

/// Recoverable failure from removing a mapping and releasing its reference.
///
/// `mapping_removed` distinguishes failure before leaf removal (the caller may
/// retry the complete operation with the returned token) from failure after the
/// leaf has been removed, including an ancestor-pruning or PMM-release failure
/// (the caller must retry `SharedPhysicalFrameRegistry::release` directly).
#[must_use = "recover the reference and follow the mapping_removed state"]
#[derive(Debug)]
pub struct SharedFrameUnmapError {
    cause: SharedFrameUnmapCause,
    mapping_removed: bool,
    reference: SharedPhysicalFrameRef,
}

impl SharedFrameUnmapError {
    pub const fn cause(&self) -> SharedFrameUnmapCause {
        self.cause
    }

    pub const fn mapping_removed(&self) -> bool {
        self.mapping_removed
    }

    pub fn into_reference(self) -> SharedPhysicalFrameRef {
        self.reference
    }

    pub const fn as_str(&self) -> &'static str {
        match self.cause {
            SharedFrameUnmapCause::Registry(error) | SharedFrameUnmapCause::Release(error) => {
                error.as_str()
            }
            SharedFrameUnmapCause::AddressSpace(error) => error.as_str(),
            SharedFrameUnmapCause::MappingNotFound => {
                "no 4 KiB mapping exists at the requested virtual address"
            }
            SharedFrameUnmapCause::UnsupportedPageSize => {
                "shared-frame unmapping supports 4 KiB leaves only"
            }
            SharedFrameUnmapCause::PhysicalFrameMismatch => {
                "the mapping does not refer to the supplied shared physical frame"
            }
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
    T = PhysicalFrame<'allocator>,
> where
    T: PhysicalFrameToken,
{
    record: AddressSpaceRecordHandle<'record>,
    page_table: DetachedPageTable<'view, 'table_slots, 'allocator, T>,
}

/// Reclamation transaction for a retired registered address space.
///
/// The registry record remains occupied until every page-table frame token has
/// been returned to the physical allocator. If a release fails, the remaining
/// tokens stay owned by this handle and `release_all` may be retried.
#[must_use = "call release_all to return page-table frames and destroy the registry record"]
pub struct ReclaimedRegisteredAddressSpace<'record, 'table_slots, 'allocator, S: MemoryRegionSource>
{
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

/// Failure while preparing a backend-neutral registered-address-space teardown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendAddressSpaceDestructionError {
    Registry(AddressSpaceError),
    PageTable(PageTableBuildError),
    AddressSpaceRetired,
    MappingsRemain,
    GuardPagesRemain,
    PageTableBranchesRemain,
    BackendAuditFailed,
    BackendFrameSizeMismatch,
    BackendAccountingMismatch,
    BackendReleaseCapacityInsufficient,
    RegistryCommitFailed,
}

impl BackendAddressSpaceDestructionError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registry(error) => error.as_str(),
            Self::PageTable(error) => error.as_str(),
            Self::AddressSpaceRetired => "the address space has already been retired",
            Self::MappingsRemain => {
                "mapped leaves must be removed before address-space destruction"
            }
            Self::GuardPagesRemain => {
                "guard reservations must be removed before address-space destruction"
            }
            Self::PageTableBranchesRemain => {
                "intermediate page-table branches remain during destruction"
            }
            Self::BackendAuditFailed => "physical-frame backend audit failed before destruction",
            Self::BackendFrameSizeMismatch => {
                "page-table and physical-frame backend granularities differ"
            }
            Self::BackendAccountingMismatch => {
                "backend accounting cannot cover the page-table frame workspace"
            }
            Self::BackendReleaseCapacityInsufficient => {
                "backend release metadata cannot accept the complete page-table workspace"
            }
            Self::RegistryCommitFailed => {
                "address-space registry state could not be restored after failed destruction"
            }
        }
    }
}

/// Failure while releasing a generic backend's retired page-table workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendAddressSpaceReleaseError {
    BackendRelease { index: usize, reason: &'static str },
    Registry(AddressSpaceError),
}

impl BackendAddressSpaceReleaseError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BackendRelease { reason, .. } => reason,
            Self::Registry(error) => error.as_str(),
        }
    }

    pub const fn failed_slot(self) -> Option<usize> {
        match self {
            Self::BackendRelease { index, .. } => Some(index),
            Self::Registry(_) => None,
        }
    }
}

/// Retryable teardown transaction for an address space backed by any
/// `PhysicalFrameBackend`. The registry slot remains occupied until every
/// page-table token has been returned to the exact backend that issued it.
#[must_use = "call release_all to return page-table tokens and destroy the registry record"]
pub struct BackendReclaimedRegisteredAddressSpace<
    'record,
    'table_slots,
    'backend,
    B: PhysicalFrameBackend,
> {
    id: AddressSpaceId,
    record: Option<AddressSpaceRecordHandle<'record>>,
    backend: &'backend mut B,
    frames: &'table_slots mut [Option<B::FrameToken>],
}

impl<'record, 'table_slots, 'backend, B: PhysicalFrameBackend>
    BackendReclaimedRegisteredAddressSpace<'record, 'table_slots, 'backend, B>
{
    pub const fn id(&self) -> AddressSpaceId {
        self.id
    }

    pub fn remaining_frames(&self) -> usize {
        self.frames.iter().filter(|slot| slot.is_some()).count()
    }

    pub const fn is_destroyed(&self) -> bool {
        self.record.is_none()
    }

    /// Release remaining page-table tokens. A rejected token is restored to
    /// its original workspace slot so this transaction can be retried.
    pub fn release_all(&mut self) -> Result<usize, BackendAddressSpaceReleaseError> {
        let release_result = {
            let mut provider = KernelFrameProvider::new(self.backend);
            provider.free_frame_workspace(self.frames)
        };

        let released = match release_result {
            Ok(count) => count,
            Err(failure) => {
                let (index, rejected) = failure.into_parts();
                self.frames[index] = Some(rejected.into_frame());
                return Err(BackendAddressSpaceReleaseError::BackendRelease {
                    index,
                    reason: "physical-frame backend rejected a page-table token",
                });
            }
        };

        if self.remaining_frames() == 0 {
            if let Some(record) = self.record.as_mut() {
                record
                    .destroy_retired()
                    .map_err(BackendAddressSpaceReleaseError::Registry)?;
            }
            self.record = None;
        }

        Ok(released)
    }
}

impl<'record, 'view, 'table_slots, 'allocator, T: PhysicalFrameToken>
    RegisteredAddressSpace<'record, 'view, 'table_slots, 'allocator, T>
{
    /// Attach a native detached page table to one registry record.
    ///
    /// This convenience constructor borrows the registry for the adapter's
    /// lifetime. Use `attach_record` with `AddressSpaceRegistry::lease_two_mut`
    /// when two or more distinct spaces must remain attached simultaneously.
    pub fn attach<'slots>(
        registry: &'record mut AddressSpaceRegistry<'slots>,
        id: AddressSpaceId,
        page_table: DetachedPageTable<'view, 'table_slots, 'allocator, T>,
    ) -> Result<Self, RegisteredAddressSpaceError> {
        let record = registry
            .lease_mut(id)
            .map_err(RegisteredAddressSpaceError::Registry)?;
        Self::attach_record(record, page_table)
    }

    /// Attach using an exclusive handle to one specific registry slot.
    pub fn attach_record(
        record: AddressSpaceRecordHandle<'record>,
        page_table: DetachedPageTable<'view, 'table_slots, 'allocator, T>,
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

        Ok(Self { record, page_table })
    }

    /// Install a native 4 KiB mapping and then commit its count to the record.
    ///
    /// If the record unexpectedly rejects the commit, the newly installed
    /// leaf is rolled back before the error is returned.
    pub fn map_4k(
        &mut self,
        mapping: PageMapping,
        backing_frame: &impl PhysicalFrameToken,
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

    /// Map a 4 KiB leaf backed by a frame owned by a shared-frame registry.
    ///
    /// A new reference is retained before the page-table leaf is published.
    /// The returned non-copyable token represents this mapping and must be
    /// supplied to `unmap_shared_4k`. If a failed page-table operation proves
    /// the leaf absent, the temporary reference is rolled back. If the leaf may
    /// remain, the error returns the reference for safe caller recovery.
    pub fn map_shared_4k<S: MemoryRegionSource>(
        &mut self,
        mapping: PageMapping,
        registry: &mut SharedPhysicalFrameRegistry<'_, 'allocator>,
        source_reference: &SharedPhysicalFrameRef,
        allocator: &mut PhysicalFrameAllocator<'allocator, S>,
    ) -> Result<SharedPhysicalFrameRef, SharedFrameMapError> {
        match self.translate(mapping.virtual_start()) {
            Ok(None) => {}
            Ok(Some(_)) => {
                return Err(SharedFrameMapError {
                    cause: SharedFrameMapCause::AddressSpace(
                        RegisteredAddressSpaceError::PageTable(
                            PageTableBuildError::EntryAlreadyOccupied,
                        ),
                    ),
                    rollback_error: None,
                    mapping_may_be_installed: false,
                    reference: None,
                });
            }
            Err(error) => {
                return Err(SharedFrameMapError {
                    cause: SharedFrameMapCause::AddressSpace(error),
                    rollback_error: None,
                    mapping_may_be_installed: false,
                    reference: None,
                });
            }
        }

        let mapping_reference =
            registry
                .retain(source_reference)
                .map_err(|cause| SharedFrameMapError {
                    cause: SharedFrameMapCause::Registry(cause),
                    rollback_error: None,
                    mapping_may_be_installed: false,
                    reference: None,
                })?;

        let map_result = match registry.frame(&mapping_reference) {
            Ok(frame) => self
                .map_4k(mapping, frame)
                .map_err(SharedFrameMapCause::AddressSpace),
            Err(error) => Err(SharedFrameMapCause::Registry(error)),
        };

        match map_result {
            Ok(()) => Ok(mapping_reference),
            Err(cause) => {
                // If the native operation reports an error, prove that the
                // attempted leaf is absent before dropping its safety reference.
                // An unreadable or still-present leaf keeps the token alive.
                let mapping_may_be_installed = match self.translate(mapping.virtual_start()) {
                    Ok(None) => false,
                    Ok(Some(translation)) => {
                        (translation.physical_address().value() & !0xfff)
                            == mapping.physical_start().value()
                    }
                    Err(_) => true,
                };

                if mapping_may_be_installed {
                    return Err(SharedFrameMapError {
                        cause,
                        rollback_error: None,
                        mapping_may_be_installed: true,
                        reference: Some(mapping_reference),
                    });
                }

                match registry.release(mapping_reference, allocator) {
                    Ok(_) => Err(SharedFrameMapError {
                        cause,
                        rollback_error: None,
                        mapping_may_be_installed: false,
                        reference: None,
                    }),
                    Err(failure) => Err(SharedFrameMapError {
                        cause,
                        rollback_error: Some(failure.reason()),
                        mapping_may_be_installed: false,
                        reference: Some(failure.into_reference()),
                    }),
                }
            }
        }
    }

    /// Remove a 4 KiB shared-frame mapping and release its mapping reference.
    ///
    /// The physical frame is checked before the page-table leaf is removed.
    /// When the last reference is released, the registry returns the owned
    /// frame to the supplied physical allocator.
    ///
    /// If an error occurs after the leaf has been removed (including an
    /// ancestor-pruning or PMM-release failure), the returned error has
    /// `mapping_removed() == true`; recover its reference and retry
    /// `registry.release` directly rather than attempting another unmap.
    pub fn unmap_shared_4k<S: MemoryRegionSource>(
        &mut self,
        virtual_address: VirtualAddress,
        mapping_reference: SharedPhysicalFrameRef,
        registry: &mut SharedPhysicalFrameRegistry<'_, 'allocator>,
        allocator: &mut PhysicalFrameAllocator<'allocator, S>,
    ) -> Result<DetachedPageTranslation, SharedFrameUnmapError> {
        let address_info = match self.checked_info() {
            Ok(info) => info,
            Err(error) => {
                return Err(SharedFrameUnmapError {
                    cause: SharedFrameUnmapCause::AddressSpace(error),
                    mapping_removed: false,
                    reference: mapping_reference,
                });
            }
        };

        let info = match registry.info(&mapping_reference) {
            Ok(info) => info,
            Err(error) => {
                return Err(SharedFrameUnmapError {
                    cause: SharedFrameUnmapCause::Registry(error),
                    mapping_removed: false,
                    reference: mapping_reference,
                });
            }
        };

        let current_translation = match self.translate(virtual_address) {
            Ok(Some(translation)) => translation,
            Ok(None) => {
                return Err(SharedFrameUnmapError {
                    cause: SharedFrameUnmapCause::MappingNotFound,
                    mapping_removed: false,
                    reference: mapping_reference,
                });
            }
            Err(error) => {
                return Err(SharedFrameUnmapError {
                    cause: SharedFrameUnmapCause::AddressSpace(error),
                    mapping_removed: false,
                    reference: mapping_reference,
                });
            }
        };

        if current_translation.page_size_bytes() != 0x1000 {
            return Err(SharedFrameUnmapError {
                cause: SharedFrameUnmapCause::UnsupportedPageSize,
                mapping_removed: false,
                reference: mapping_reference,
            });
        }

        let translated_frame = current_translation.physical_address().value() & !0xfff;
        if translated_frame != info.physical_address() {
            return Err(SharedFrameUnmapError {
                cause: SharedFrameUnmapCause::PhysicalFrameMismatch,
                mapping_removed: false,
                reference: mapping_reference,
            });
        }

        let removed = match self.unmap_4k(virtual_address) {
            Ok(Some(translation)) => translation,
            Ok(None) => {
                return Err(SharedFrameUnmapError {
                    cause: SharedFrameUnmapCause::MappingNotFound,
                    mapping_removed: false,
                    reference: mapping_reference,
                });
            }
            Err(error) => {
                // `unmap_4k` can report an ancestor-pruning error after it has
                // cleared the leaf. Its adapter reconciles mapping counts before
                // returning, so compare the native count with the pre-call count
                // to tell the caller whether the data mapping is already gone.
                let mapping_removed = self.page_table.mapping_count().checked_add(1)
                    == Some(address_info.mapping_count());
                return Err(SharedFrameUnmapError {
                    cause: SharedFrameUnmapCause::AddressSpace(error),
                    mapping_removed,
                    reference: mapping_reference,
                });
            }
        };

        match registry.release(mapping_reference, allocator) {
            Ok(_) => Ok(removed),
            Err(failure) => Err(SharedFrameUnmapError {
                cause: SharedFrameUnmapCause::Release(failure.reason()),
                mapping_removed: true,
                reference: failure.into_reference(),
            }),
        }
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
        let removed = match self.page_table.unmap_4k(virtual_address) {
            Ok(removed) => removed,
            Err(error) => {
                // The native walker clears the leaf before pruning empty
                // ancestors. If pruning then fails, reconcile the portable
                // mapping/branch counts before returning the native error.
                let current_mapping_count = self.page_table.mapping_count();
                if current_mapping_count == info.mapping_count() {
                    return Err(RegisteredAddressSpaceError::PageTable(error));
                }
                if current_mapping_count.checked_add(1) == Some(info.mapping_count()) {
                    self.record
                        .record_mapping_removed()
                        .map_err(|_| RegisteredAddressSpaceError::RegistryCommitFailed)?;
                    self.sync_page_table_branches(previous_branch_count)?;
                    return Err(RegisteredAddressSpaceError::PageTable(error));
                }
                return Err(RegisteredAddressSpaceError::RegistryCommitFailed);
            }
        };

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
        backing_frame: &impl PhysicalFrameToken,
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

    /// Begin a backend-neutral destruction transaction for an empty detached
    /// address space. The backend borrow is retained by the returned handle so
    /// every page-table token is released through the exact issuing backend.
    ///
    /// # Safety
    /// The caller must guarantee that the root has never been loaded into CR3
    /// on any CPU and that no CPU or external code retains references to the
    /// root or any intermediate page-table frame. Every workspace token must
    /// have been issued by the exact `backend` instance supplied here, and the
    /// active direct map must remain valid until the detached table is consumed.
    pub unsafe fn begin_backend_destruction<'backend, B>(
        mut self,
        backend: &'backend mut B,
    ) -> Result<
        BackendReclaimedRegisteredAddressSpace<'record, 'table_slots, 'backend, B>,
        (BackendAddressSpaceDestructionError, Self),
    >
    where
        B: PhysicalFrameBackend<FrameToken = T>,
    {
        let info = match self.checked_info() {
            Ok(info) => info,
            Err(error) => {
                let mapped = match error {
                    RegisteredAddressSpaceError::Registry(value) => {
                        BackendAddressSpaceDestructionError::Registry(value)
                    }
                    RegisteredAddressSpaceError::PageTable(value) => {
                        BackendAddressSpaceDestructionError::PageTable(value)
                    }
                    _ => BackendAddressSpaceDestructionError::RegistryCommitFailed,
                };
                return Err((mapped, self));
            }
        };

        if info.state() == AddressSpaceState::Retired {
            return Err((
                BackendAddressSpaceDestructionError::AddressSpaceRetired,
                self,
            ));
        }
        if info.mapping_count() != 0 {
            return Err((BackendAddressSpaceDestructionError::MappingsRemain, self));
        }
        if info.guard_count() != 0 {
            return Err((BackendAddressSpaceDestructionError::GuardPagesRemain, self));
        }
        if info.page_table_branch_count() != 0 {
            return Err((
                BackendAddressSpaceDestructionError::PageTableBranchesRemain,
                self,
            ));
        }
        if let Err(error) = self.page_table.validate_empty_workspace() {
            return Err((BackendAddressSpaceDestructionError::PageTable(error), self));
        }

        let (backend_accounting, release_capacity) = {
            let provider = KernelFrameProvider::new(backend);
            let snapshot = match provider.audit() {
                Ok(snapshot) => snapshot,
                Err(_) => {
                    return Err((
                        BackendAddressSpaceDestructionError::BackendAuditFailed,
                        self,
                    ))
                }
            };
            let capacity = provider.has_release_capacity(self.page_table.frame_workspace());
            (snapshot, capacity)
        };
        if backend_accounting.frame_size() != self.page_table.frame_size() {
            return Err((
                BackendAddressSpaceDestructionError::BackendFrameSizeMismatch,
                self,
            ));
        }
        if backend_accounting.allocated_frames() < self.page_table.table_frame_capacity() as u64 {
            return Err((
                BackendAddressSpaceDestructionError::BackendAccountingMismatch,
                self,
            ));
        }
        if !release_capacity {
            return Err((
                BackendAddressSpaceDestructionError::BackendReleaseCapacityInsufficient,
                self,
            ));
        }

        let RegisteredAddressSpace {
            mut record,
            page_table,
        } = self;
        if let Err(error) = record.retire() {
            return Err((
                BackendAddressSpaceDestructionError::Registry(error),
                RegisteredAddressSpace { record, page_table },
            ));
        }

        match unsafe { page_table.into_empty_frame_workspace() } {
            Ok(frames) => Ok(BackendReclaimedRegisteredAddressSpace {
                id: info.id(),
                record: Some(record),
                backend,
                frames,
            }),
            Err((error, page_table)) => {
                record.restore_state_after_failed_destruction(info.state());
                let restored_state = record.info().map(|restored| restored.state());
                if restored_state != Ok(info.state()) {
                    return Err((
                        BackendAddressSpaceDestructionError::RegistryCommitFailed,
                        RegisteredAddressSpace { record, page_table },
                    ));
                }
                Err((
                    BackendAddressSpaceDestructionError::PageTable(error),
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

impl<'record, 'view, 'table_slots, 'allocator>
    RegisteredAddressSpace<'record, 'view, 'table_slots, 'allocator, PhysicalFrame<'allocator>>
{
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

        let RegisteredAddressSpace {
            mut record,
            page_table,
        } = self;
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
}
