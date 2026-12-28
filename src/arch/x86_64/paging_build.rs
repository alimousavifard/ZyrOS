// SPDX-License-Identifier: MIT OR Apache-2.0
//! Construction, walking, and validation of a detached x86-64 page-table hierarchy.
//!
//! This module writes real x86-64 paging entries into allocator-owned frames.
//! Ordinary builder operations keep the candidate root detached. A dedicated,
//! test-only rollback probe may temporarily load a candidate root and must
//! restore the previous CR3 before returning to the normal boot path.

use core::arch::{asm, x86_64::__cpuid};
use core::marker::PhantomData;

use crate::memory::{
    FrameAllocatorError, MemoryRegionSource, PageMapping, PagePermissions, PhysicalAddress,
    PhysicalFrame, PhysicalFrameAllocator, PhysicalFrameToken, VirtualAddress,
};

use super::borrowed_frame::BorrowedPhysicalFrame;
use super::direct_map::{DirectMapError, DirectMapView};
use super::paging_inspect::HardwarePagePermissions;
use super::pat::{decode_leaf_pat_index, MmioAliasAudit};

const PAGE_BYTES: u64 = 4096;
const LARGE_PAGE_BYTES: u64 = 2 * 1024 * 1024;
const ENTRY_COUNT: usize = 512;
const ENTRY_BYTES: usize = core::mem::size_of::<u64>();

const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const USER_ACCESSIBLE: u64 = 1 << 2;
const ACCESSED: u64 = 1 << 5;
const NO_EXECUTE: u64 = 1 << 63;
const HUGE_PAGE: u64 = 1 << 7;
// Bit 9 is available for software use when PRESENT is clear. Guard entries
// remain architecturally non-present and are recognized only by this walker.
const GUARD_PAGE_MARKER: u64 = 1 << 9;

/// Which intermediate-entry shape a 4 KiB leaf install requires.
/// Supervisor and user installs are branch-consistent; a guard may
/// join either existing branch (its leaf is non-present either way)
/// and creates supervisor intermediates when it creates the branch.
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum LeafBranch {
    Supervisor,
    User,
    Guard,
}

/// Validate an intermediate page-table entry while accounting for the
/// architecturally mutable Accessed bit.
///
/// x86 hardware may set Accessed on every paging-structure entry traversed
/// while a detached candidate root is temporarily active. All other flags
/// remain constrained to the builder's supervisor, writable, present policy.
#[inline]
const fn is_valid_intermediate_entry(entry: u64, child_physical_address: u64) -> bool {
    (entry & !ACCESSED) == (child_physical_address | PRESENT | WRITABLE)
}

/// User-branch intermediate entry (UM-01, ADR-080): identical to the
/// supervisor shape plus U/S. Effective permission is the AND across
/// levels, so a U/S intermediate above supervisor leaves exposes
/// nothing; install paths additionally enforce branch consistency so
/// a user leaf can never sit under a supervisor intermediate (which
/// would silently make it unreachable) and a supervisor leaf can
/// never sit under a user intermediate.
#[inline]
const fn is_valid_user_intermediate_entry(entry: u64, child_physical_address: u64) -> bool {
    (entry & !ACCESSED) == (child_physical_address | PRESENT | WRITABLE | USER_ACCESSIBLE)
}

/// Either exact intermediate shape. Walkers that only observe or
/// remove (translate/unmap/release) accept both; install paths use
/// the branch-specific validators above.
#[inline]
const fn is_valid_any_intermediate_entry(entry: u64, child_physical_address: u64) -> bool {
    // Outside the user-mode profile no user branch can exist, so this
    // is exactly the supervisor validator (default ELF unchanged).
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    {
        is_valid_intermediate_entry(entry, child_physical_address)
            || is_valid_user_intermediate_entry(entry, child_physical_address)
    }
    #[cfg(not(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )))]
    {
        is_valid_intermediate_entry(entry, child_physical_address)
    }
}

/// Deterministic contract probe for the intermediate-entry flag policy.
pub(crate) fn test_intermediate_entry_accessed_bit_policy() -> bool {
    let child = 0x0000_0000_1234_5000u64;
    let expected = child | PRESENT | WRITABLE;

    is_valid_intermediate_entry(expected, child)
        && is_valid_intermediate_entry(expected | ACCESSED, child)
        && !is_valid_intermediate_entry(expected & !PRESENT, child)
        && !is_valid_intermediate_entry(expected & !WRITABLE, child)
        && !is_valid_intermediate_entry(expected | USER_ACCESSIBLE, child)
        && !is_valid_intermediate_entry(expected | NO_EXECUTE, child)
        && !is_valid_intermediate_entry(expected | HUGE_PAGE, child)
        && !is_valid_intermediate_entry(expected | (1 << 3), child)
        && !is_valid_intermediate_entry(expected | (1 << 4), child)
        && !is_valid_intermediate_entry(expected | (1 << 6), child)
        && !is_valid_intermediate_entry(expected | (1 << 8), child)
        && !is_valid_intermediate_entry(expected | (1 << 9), child)
        && !is_valid_intermediate_entry(expected | (1 << 10), child)
        && !is_valid_intermediate_entry(expected | (1 << 11), child)
        && user_intermediate_entry_policy_probe(expected, child)
}

/// UM-01 user-branch validator probe; constant true outside the
/// profile so the default boot contract is unchanged.
const fn user_intermediate_entry_policy_probe(expected: u64, child: u64) -> bool {
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    {
        is_valid_user_intermediate_entry(expected | USER_ACCESSIBLE, child)
            && is_valid_user_intermediate_entry(expected | USER_ACCESSIBLE | ACCESSED, child)
            && !is_valid_user_intermediate_entry(expected, child)
            && !is_valid_user_intermediate_entry(expected | USER_ACCESSIBLE | NO_EXECUTE, child)
            && is_valid_any_intermediate_entry(expected, child)
            && is_valid_any_intermediate_entry(expected | USER_ACCESSIBLE, child)
            && !is_valid_any_intermediate_entry(expected | (1 << 3), child)
    }
    #[cfg(not(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )))]
    {
        let _ = (expected, child);
        true
    }
}

/// Errors returned by the detached page-table builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTableBuildError {
    UnsupportedPagingLevels,
    UnsupportedPhysicalAddressWidth,
    InvalidWorkspaceLength,
    InvalidActivityWorkspaceLength,
    MissingTableFrame,
    InvalidTableFrame,
    DuplicateTableFrame,
    UnsupportedFrameSize,
    UnsupportedPageSize,
    LargePageMisaligned,
    NonCanonicalVirtualAddress,
    PhysicalAddressOutOfRange,
    PhysicalAddressOverflow,
    BackingFrameMismatch,
    BorrowedBackingFrameMismatch,
    BorrowedPermissionEscalation,
    MmioExecutableMapping,
    MmioAliasAuditMismatch,
    MmioPatSnapshotMismatch,
    ReadPermissionRequired,
    NoExecuteUnavailable,
    TableWorkspaceExhausted,
    MappingCountOverflow,
    MappingCountUnderflow,
    EntryAlreadyOccupied,
    LargePageProtectionUnsupported,
    ProtectionVerificationFailed,
    ProtectionRollbackFailed,
    GuardPageMisaligned,
    GuardPageAddressOverflow,
    GuardPageReserved,
    GuardPageAlreadyReserved,
    GuardPageNotReserved,
    GuardPageEncountered,
    GuardPageCountOverflow,
    GuardPageCountUnderflow,
    GuardPageConflictsWithLargeMapping,
    InvalidConstructedEntry,
    PageTableNotEmptyForReclaim,
    IncompleteFrameWorkspace,
    FrameReleaseWorkspaceInsufficient,
    FrameAllocator(FrameAllocatorError),
    DirectMap(DirectMapError),
}

impl PageTableBuildError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPagingLevels => "only four-level and five-level paging are supported",
            Self::UnsupportedPhysicalAddressWidth => "CPU physical-address width is unsupported",
            Self::InvalidWorkspaceLength => "table-frame workspace must contain at least one frame per paging level",
            Self::InvalidActivityWorkspaceLength => "table-frame activity workspace must match the frame workspace length",
            Self::MissingTableFrame => "page-table workspace contains a missing frame",
            Self::InvalidTableFrame => "page-table frame is zero, misaligned, or outside the physical-address width",
            Self::DuplicateTableFrame => "page-table workspace contains duplicate physical frames",
            Self::UnsupportedFrameSize => "x86-64 page-table pages require 4 KiB physical frames",
            Self::UnsupportedPageSize => "this x86-64 builder supports 4 KiB and 2 MiB mappings only",
            Self::LargePageMisaligned => "2 MiB mapping virtual or physical base is not 2 MiB aligned",
            Self::NonCanonicalVirtualAddress => "mapping virtual address is not canonical",
            Self::PhysicalAddressOutOfRange => "mapping physical address exceeds the CPU address width",
            Self::PhysicalAddressOverflow => "translated physical address overflows",
            Self::BackingFrameMismatch => "mapping physical address does not match its owned backing frame",
            Self::BorrowedBackingFrameMismatch => "mapping physical address does not match its borrowed backing page",
            Self::BorrowedPermissionEscalation => "mapping requests permissions not present on the active source page",
            Self::MmioExecutableMapping => "MMIO mappings must never be executable",
            Self::MmioAliasAuditMismatch => "MMIO alias audit does not cover the requested physical page",
            Self::MmioPatSnapshotMismatch => "MMIO alias audit was created from a different PAT snapshot",
            Self::ReadPermissionRequired => "x86-64 ordinary page mappings cannot express write-only or execute-only access",
            Self::NoExecuteUnavailable => "NX is not supported and enabled by the active processor state",
            Self::TableWorkspaceExhausted => "bounded page-table frame workspace is exhausted",
            Self::MappingCountOverflow => "detached page-table mapping count overflows",
            Self::MappingCountUnderflow => "detached page-table mapping count is inconsistent",
            Self::EntryAlreadyOccupied => "the requested virtual page is already mapped",
            Self::LargePageProtectionUnsupported => "permission updates currently support 4 KiB leaves only",
            Self::ProtectionVerificationFailed => "updated page permissions failed detached page-table verification",
            Self::ProtectionRollbackFailed => "permission update failed and the original leaf could not be restored",
            Self::GuardPageMisaligned => "guard-page virtual address must be 4 KiB aligned",
            Self::GuardPageAddressOverflow => "guard-page address range overflows",
            Self::GuardPageReserved => "mapping request targets a reserved guard page",
            Self::GuardPageAlreadyReserved => "the requested virtual page is already a guard page",
            Self::GuardPageNotReserved => "the requested virtual page is not a guard page",
            Self::GuardPageEncountered => "translation or mapping removal reached a reserved guard page",
            Self::GuardPageCountOverflow => "guard-page count overflows",
            Self::GuardPageCountUnderflow => "guard-page count is inconsistent",
            Self::GuardPageConflictsWithLargeMapping => "guard page overlaps an existing 2 MiB mapping",
            Self::InvalidConstructedEntry => "constructed page-table entry failed validation",
            Self::PageTableNotEmptyForReclaim => "page-table hierarchy must have no mappings, guards, or intermediate branches before frame reclamation",
            Self::IncompleteFrameWorkspace => "page-table frame workspace contains a missing ownership token",
            Self::FrameReleaseWorkspaceInsufficient => "physical-frame reuse workspace cannot accept every page-table frame",
            Self::FrameAllocator(error) => error.as_str(),
            Self::DirectMap(error) => error.as_str(),
        }
    }
}

/// Result of walking one address through the detached page-table hierarchy.
///
/// The address includes the offset within the mapped 4 KiB page. Permissions
/// are effective permissions after combining all levels of the walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetachedPageTranslation {
    physical_address: PhysicalAddress,
    page_size_bytes: u64,
    writable: bool,
    executable: bool,
    user_accessible: bool,
    pat_index: u8,
}

impl DetachedPageTranslation {
    pub const fn physical_address(self) -> PhysicalAddress {
        self.physical_address
    }

    pub const fn page_size_bytes(self) -> u64 {
        self.page_size_bytes
    }

    pub const fn is_writable(self) -> bool {
        self.writable
    }

    pub const fn is_executable(self) -> bool {
        self.executable
    }

    pub const fn is_user_accessible(self) -> bool {
        self.user_accessible
    }

    /// PAT selector index encoded by the leaf's PWT/PCD/PAT bits.
    pub const fn pat_index(self) -> u8 {
        self.pat_index
    }
}

/// Owns a bounded, detached hierarchy of x86-64 page-table frames.
///
/// The caller supplies backend-issued table-frame ownership tokens and a
/// parallel activity bitmap. The first frame is the root; remaining frames
/// form a bounded pool. Empty intermediate tables can be reclaimed and reused.
///
/// The hierarchy is not active: this type never writes CR3 or invalidates TLBs.
pub struct DetachedPageTable<'view, 'slots, 'allocator, T = PhysicalFrame<'allocator>>
where
    T: PhysicalFrameToken,
{
    direct_map: &'view DirectMapView,
    table_frames: &'slots mut [Option<T>],
    table_frame_active: &'slots mut [bool],
    levels: u8,
    linear_address_bits: u8,
    physical_address_bits: u8,
    physical_address_mask: u64,
    used_table_frames: usize,
    mapping_count: usize,
    guard_count: usize,
    _allocator_lifetime: PhantomData<&'allocator ()>,
}

impl<'view, 'slots, 'allocator, T: PhysicalFrameToken>
    DetachedPageTable<'view, 'slots, 'allocator, T>
{
    /// Prepare an empty hierarchy using a caller-provided pool of allocator-issued frames.
    ///
    /// At least one frame per paging level is required to create the first
    /// 4 KiB mapping. `table_frame_active` must have the same length as the
    /// frame workspace and is initialized by this constructor. All supplied
    /// frames are validated and cleared during setup.
    ///
    /// # Safety
    /// Every token in `table_frames` must come from the same live physical
    /// frame backend instance and validated physical-memory domain. Each token
    /// must represent exactly one 4 KiB frame, and the backend frame size must
    /// match `direct_map.frame_size()`. The complete frames must be mapped by
    /// that view's active HHDM for the duration of this object. The caller must
    /// retain exclusive ownership of the supplied tokens and must not release
    /// or alias their frames. `PhysicalFrameToken` exposes only an address, so
    /// these provenance and geometry requirements are caller-verified safety
    /// preconditions rather than facts inferred by this constructor.
    pub unsafe fn new(
        direct_map: &'view DirectMapView,
        table_frames: &'slots mut [Option<T>],
        table_frame_active: &'slots mut [bool],
        levels: u8,
        physical_address_bits: u8,
    ) -> Result<Self, PageTableBuildError> {
        if levels != 4 && levels != 5 {
            return Err(PageTableBuildError::UnsupportedPagingLevels);
        }
        if table_frames.len() < levels as usize {
            return Err(PageTableBuildError::InvalidWorkspaceLength);
        }
        if table_frame_active.len() != table_frames.len() {
            return Err(PageTableBuildError::InvalidActivityWorkspaceLength);
        }
        for active in table_frame_active.iter_mut() {
            *active = false;
        }
        if direct_map.frame_size().bytes() != PAGE_BYTES {
            return Err(PageTableBuildError::UnsupportedFrameSize);
        }
        if !(32..=52).contains(&physical_address_bits) {
            return Err(PageTableBuildError::UnsupportedPhysicalAddressWidth);
        }

        let physical_address_mask = ((1u64 << physical_address_bits) - 1) & !(PAGE_BYTES - 1);

        for index in 0..table_frames.len() {
            let address = table_frames[index]
                .as_ref()
                .ok_or(PageTableBuildError::MissingTableFrame)?
                .start_address();

            if address == 0 || address % PAGE_BYTES != 0 || address & !physical_address_mask != 0 {
                return Err(PageTableBuildError::InvalidTableFrame);
            }

            for previous in &table_frames[..index] {
                let previous_address = previous
                    .as_ref()
                    .ok_or(PageTableBuildError::MissingTableFrame)?
                    .start_address();
                if previous_address == address {
                    return Err(PageTableBuildError::DuplicateTableFrame);
                }
            }

            let frame = table_frames[index]
                .as_mut()
                .ok_or(PageTableBuildError::MissingTableFrame)?;
            let mut window =
                unsafe { direct_map.view_frame(frame) }.map_err(PageTableBuildError::DirectMap)?;

            if window.len() != PAGE_BYTES as usize || window.len() / ENTRY_BYTES != ENTRY_COUNT {
                return Err(PageTableBuildError::UnsupportedFrameSize);
            }

            for entry_index in 0..ENTRY_COUNT {
                window
                    .write_u64(entry_index * ENTRY_BYTES, 0)
                    .map_err(PageTableBuildError::DirectMap)?;
            }
        }

        table_frame_active[0] = true;

        Ok(Self {
            direct_map,
            table_frames,
            table_frame_active,
            levels,
            linear_address_bits: if levels == 5 { 57 } else { 48 },
            physical_address_bits,
            physical_address_mask,
            used_table_frames: 1,
            mapping_count: 0,
            guard_count: 0,
            _allocator_lifetime: PhantomData,
        })
    }

    /// Install one 4 KiB leaf mapping backed by an allocator-owned frame.
    ///
    /// The token remains owned by the caller. Existing intermediate tables are
    /// reused and missing branches consume the bounded table-frame workspace.
    pub fn map_4k<F: PhysicalFrameToken + ?Sized>(
        &mut self,
        mapping: PageMapping,
        backing_frame: &F,
    ) -> Result<(), PageTableBuildError> {
        if mapping.physical_start().value() != backing_frame.start_address() {
            return Err(PageTableBuildError::BackingFrameMismatch);
        }
        self.map_4k_at_physical(mapping)
    }

    /// Install one user-accessible 4 KiB leaf mapping (UM-01, ADR-080).
    ///
    /// Narrow API: ordinary RAM only, cache flags always zero (never
    /// MMIO), W^X still enforced by `PagePermissions` construction.
    /// Intermediates on the branch must be (or are created as) the
    /// exact user shape; a supervisor intermediate above the leaf is
    /// rejected at map time instead of silently making the leaf
    /// unreachable from CPL3. The token remains owned by the caller.
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    pub fn map_user_4k<F: PhysicalFrameToken + ?Sized>(
        &mut self,
        mapping: PageMapping,
        backing_frame: &F,
    ) -> Result<(), PageTableBuildError> {
        if mapping.physical_start().value() != backing_frame.start_address() {
            return Err(PageTableBuildError::BackingFrameMismatch);
        }
        self.map_4k_at_physical_with_leaf_flags::<true>(mapping, 0)
    }

    /// Install one 4 KiB leaf mapping backed by a borrowed active physical page.
    ///
    /// Requested writable or executable access may not exceed the effective
    /// permissions of the active source mapping.
    ///
    /// # Safety
    /// The caller must keep the source mapping and backing physical page valid
    /// and unreclaimed until this detached mapping has been removed. The caller
    /// must also ensure the source page is ordinary RAM with cache attributes
    /// compatible with this builder; this API does not preserve PAT/PCD/PWT
    /// attributes and must not be used for MMIO or device memory.
    pub unsafe fn map_borrowed_4k(
        &mut self,
        mapping: PageMapping,
        backing_frame: &BorrowedPhysicalFrame<'_>,
    ) -> Result<(), PageTableBuildError> {
        if mapping.physical_start() != backing_frame.physical_start() {
            return Err(PageTableBuildError::BorrowedBackingFrameMismatch);
        }

        let requested = mapping.permissions();
        let source = backing_frame.source_permissions();
        if (requested.is_writable() && !source.is_writable())
            || (requested.is_executable() && !source.is_executable())
        {
            return Err(PageTableBuildError::BorrowedPermissionEscalation);
        }

        self.map_4k_at_physical(mapping)
    }

    /// Install one supervisor-only, non-executable 4 KiB MMIO mapping in this
    /// detached page-table hierarchy using the audited exact-UC PAT selector.
    ///
    /// # Safety
    /// The caller must prove that the physical page is a device/MMIO resource
    /// reserved from ordinary RAM and that the virtual page is exclusively
    /// reserved for this mapping. `alias_audit` must have been created from a
    /// complete active-root physical-alias inventory for this exact physical
    /// page and the same raw PAT snapshot passed to this method. IA32_PAT must
    /// not be changed between snapshot capture, alias audit and mapping.
    /// The caller must retain device-resource ownership while this detached
    /// mapping exists. This method does not activate CR3, perform MMIO,
    /// invalidate TLBs, or authorize Production CR3 activation.
    pub unsafe fn map_mmio_4k(
        &mut self,
        mapping: PageMapping,
        pat_snapshot: &super::pat::PatSnapshot,
        alias_audit: &MmioAliasAudit,
    ) -> Result<(), PageTableBuildError> {
        if mapping.page_size().bytes() != PAGE_BYTES {
            return Err(PageTableBuildError::UnsupportedPageSize);
        }
        if !mapping.permissions().is_readable() {
            return Err(PageTableBuildError::ReadPermissionRequired);
        }
        if mapping.permissions().is_executable() {
            return Err(PageTableBuildError::MmioExecutableMapping);
        }
        if !alias_audit.matches(mapping.physical_start().value()) {
            return Err(PageTableBuildError::MmioAliasAuditMismatch);
        }
        if !alias_audit.matches_pat_snapshot(pat_snapshot.raw()) {
            return Err(PageTableBuildError::MmioPatSnapshotMismatch);
        }

        #[cfg(any(
            feature = "qemu-user-mode-test",
            feature = "qemu-user-process-test",
            feature = "qemu-user-preempt-test",
            not(any(
                feature = "qemu-buddy-page-table-test",
                feature = "qemu-irq-entry-test",
                feature = "qemu-pm-clock-test"
            ))
        ))]
        {
            self.map_4k_at_physical_with_leaf_flags::<false>(
                mapping,
                alias_audit.pat_index().leaf_flags_4k(),
            )
        }
        #[cfg(not(any(
            feature = "qemu-user-mode-test",
            feature = "qemu-user-process-test",
            feature = "qemu-user-preempt-test",
            not(any(
                feature = "qemu-buddy-page-table-test",
                feature = "qemu-irq-entry-test",
                feature = "qemu-pm-clock-test"
            ))
        )))]
        {
            self.map_4k_at_physical_with_leaf_flags(
                mapping,
                alias_audit.pat_index().leaf_flags_4k(),
            )
        }
    }

    /// Install one borrowed 2 MiB leaf mapping. The caller supplies the
    /// effective permissions observed for the source span after independently
    /// verifying that every 4 KiB sub-page is contiguous, supervisor-only,
    /// writable when requested, and ordinary RAM with compatible cache type.
    ///
    /// # Safety
    /// The complete 2 MiB source range must remain mapped and unreclaimed for
    /// the lifetime of this detached mapping. The caller must verify every
    /// source sub-page; checking only the first or last address is insufficient.
    /// This API must not be used for MMIO or device memory.
    pub unsafe fn map_borrowed_2m(
        &mut self,
        mapping: PageMapping,
        source_permissions: HardwarePagePermissions,
    ) -> Result<(), PageTableBuildError> {
        if mapping.page_size().bytes() != LARGE_PAGE_BYTES {
            return Err(PageTableBuildError::UnsupportedPageSize);
        }
        if !mapping
            .virtual_start()
            .value()
            .is_multiple_of(LARGE_PAGE_BYTES)
            || mapping.physical_start().value() == 0
            || !mapping
                .physical_start()
                .value()
                .is_multiple_of(LARGE_PAGE_BYTES)
        {
            return Err(PageTableBuildError::LargePageMisaligned);
        }

        let requested = mapping.permissions();
        if source_permissions.is_user_accessible()
            || (requested.is_writable() && !source_permissions.is_writable())
            || (requested.is_executable() && !source_permissions.is_executable())
        {
            return Err(PageTableBuildError::BorrowedPermissionEscalation);
        }

        self.map_2m_at_physical(mapping)
    }

    fn map_2m_at_physical(&mut self, mapping: PageMapping) -> Result<(), PageTableBuildError> {
        if self.mapping_count == usize::MAX {
            return Err(PageTableBuildError::MappingCountOverflow);
        }
        if mapping.page_size().bytes() != LARGE_PAGE_BYTES {
            return Err(PageTableBuildError::UnsupportedPageSize);
        }
        if !mapping.permissions().is_readable() {
            return Err(PageTableBuildError::ReadPermissionRequired);
        }

        let virtual_address = mapping.virtual_start().value();
        let physical_address = mapping.physical_start().value();
        if !virtual_address.is_multiple_of(LARGE_PAGE_BYTES)
            || physical_address == 0
            || !physical_address.is_multiple_of(LARGE_PAGE_BYTES)
        {
            return Err(PageTableBuildError::LargePageMisaligned);
        }
        let virtual_last = virtual_address
            .checked_add(LARGE_PAGE_BYTES - 1)
            .ok_or(PageTableBuildError::PhysicalAddressOverflow)?;
        if !is_canonical(virtual_address, self.linear_address_bits)
            || !is_canonical(virtual_last, self.linear_address_bits)
        {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }

        let physical_limit = 1u64 << self.physical_address_bits;
        let physical_end = physical_address
            .checked_add(LARGE_PAGE_BYTES)
            .ok_or(PageTableBuildError::PhysicalAddressOverflow)?;
        if physical_end > physical_limit || physical_address & !self.physical_address_mask != 0 {
            return Err(PageTableBuildError::PhysicalAddressOutOfRange);
        }

        let executable = mapping.permissions().is_executable();
        if !executable && !nx_is_enabled() {
            return Err(PageTableBuildError::NoExecuteUnavailable);
        }

        let mut indices = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(virtual_address, self.levels, depth);
        }

        // A 2 MiB leaf occupies a Page Directory entry (level 2).
        let leaf_depth = self.levels as usize - 2;
        let mut path_frames = [usize::MAX; 5];
        path_frames[0] = 0;
        let mut current_frame_index = 0usize;
        let mut missing_parent_depth = None;

        for depth in 0..leaf_depth {
            let entry = self.read_entry(current_frame_index, indices[depth])?;
            if entry == 0 {
                missing_parent_depth = Some(depth);
                break;
            }
            if entry & PRESENT == 0 || entry & HUGE_PAGE != 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if !is_valid_intermediate_entry(entry, child_physical_address) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            path_frames[depth + 1] = child_frame_index;
            current_frame_index = child_frame_index;
        }

        let additional_frames = missing_parent_depth
            .map(|depth| leaf_depth - depth)
            .unwrap_or(0);
        let mut new_frame_indices = [usize::MAX; 5];
        for selected in 0..additional_frames {
            let candidate = (0..self.table_frames.len()).find(|index| {
                !self.table_frame_active[*index]
                    && !new_frame_indices[..selected].contains(index)
                    && self.table_frames[*index].is_some()
            });
            new_frame_indices[selected] =
                candidate.ok_or(PageTableBuildError::TableWorkspaceExhausted)?;
        }

        let leaf_frame_index = if additional_frames > 0 {
            new_frame_indices[additional_frames - 1]
        } else {
            path_frames[leaf_depth]
        };
        let existing_leaf = self.read_entry(leaf_frame_index, indices[leaf_depth])?;
        if existing_leaf != 0 {
            return if existing_leaf & PRESENT != 0 {
                Err(PageTableBuildError::EntryAlreadyOccupied)
            } else {
                Err(PageTableBuildError::InvalidConstructedEntry)
            };
        }

        let new_used_count = self
            .used_table_frames
            .checked_add(additional_frames)
            .ok_or(PageTableBuildError::TableWorkspaceExhausted)?;
        if new_used_count > self.table_frames.len() {
            return Err(PageTableBuildError::TableWorkspaceExhausted);
        }
        for frame_index in &new_frame_indices[..additional_frames] {
            if !self.table_is_empty(*frame_index)? {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
        }

        for frame_index in &new_frame_indices[..additional_frames] {
            self.table_frame_active[*frame_index] = true;
        }
        self.used_table_frames = new_used_count;

        let leaf_flags = PRESENT
            | HUGE_PAGE
            | (if mapping.permissions().is_writable() {
                WRITABLE
            } else {
                0
            })
            | (if executable { 0 } else { NO_EXECUTE });

        let commit_result = (|| {
            self.write_entry(
                leaf_frame_index,
                indices[leaf_depth],
                physical_address | leaf_flags,
            )?;

            if let Some(depth) = missing_parent_depth {
                for child_offset in (1..additional_frames).rev() {
                    let parent_frame_index = new_frame_indices[child_offset - 1];
                    let child_frame_index = new_frame_indices[child_offset];
                    let parent_depth = depth + child_offset;
                    let child_address = self.table_frame_address(child_frame_index)?;
                    self.write_entry(
                        parent_frame_index,
                        indices[parent_depth],
                        child_address | PRESENT | WRITABLE,
                    )?;
                }
                let first_child_address = self.table_frame_address(new_frame_indices[0])?;
                self.write_entry(
                    path_frames[depth],
                    indices[depth],
                    first_child_address | PRESENT | WRITABLE,
                )?;
            }
            Ok(())
        })();

        if let Err(error) = commit_result {
            for frame_index in &new_frame_indices[..additional_frames] {
                if self.clear_table_frame(*frame_index).is_ok() {
                    self.table_frame_active[*frame_index] = false;
                    self.used_table_frames -= 1;
                }
            }
            return Err(error);
        }

        self.mapping_count += 1;
        Ok(())
    }

    #[cfg(not(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )))]
    fn map_4k_at_physical(&mut self, mapping: PageMapping) -> Result<(), PageTableBuildError> {
        self.map_4k_at_physical_with_leaf_flags(mapping, 0)
    }

    #[cfg(not(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )))]
    fn map_4k_at_physical_with_leaf_flags(
        &mut self,
        mapping: PageMapping,
        cache_flags: u64,
    ) -> Result<(), PageTableBuildError> {
        const ALLOWED_CACHE_FLAGS: u64 = (1 << 3) | (1 << 4) | (1 << 7);
        if cache_flags & !ALLOWED_CACHE_FLAGS != 0 {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }
        if mapping.page_size().bytes() != PAGE_BYTES {
            return Err(PageTableBuildError::UnsupportedPageSize);
        }
        if !mapping.permissions().is_readable() {
            return Err(PageTableBuildError::ReadPermissionRequired);
        }

        let virtual_address = mapping.virtual_start().value();
        if !is_canonical(virtual_address, self.linear_address_bits) {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }

        let physical_address = mapping.physical_start().value();
        if physical_address == 0 || physical_address % PAGE_BYTES != 0 {
            return Err(PageTableBuildError::BackingFrameMismatch);
        }
        if physical_address & !self.physical_address_mask != 0 {
            return Err(PageTableBuildError::PhysicalAddressOutOfRange);
        }

        let executable = mapping.permissions().is_executable();
        if !executable && !nx_is_enabled() {
            return Err(PageTableBuildError::NoExecuteUnavailable);
        }

        let leaf_flags = PRESENT
            | cache_flags
            | (if mapping.permissions().is_writable() {
                WRITABLE
            } else {
                0
            })
            | (if executable { 0 } else { NO_EXECUTE });

        self.install_4k_leaf(virtual_address, physical_address | leaf_flags, false)
    }

    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    fn map_4k_at_physical(&mut self, mapping: PageMapping) -> Result<(), PageTableBuildError> {
        self.map_4k_at_physical_with_leaf_flags::<false>(mapping, 0)
    }

    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    fn map_4k_at_physical_with_leaf_flags<const USER: bool>(
        &mut self,
        mapping: PageMapping,
        cache_flags: u64,
    ) -> Result<(), PageTableBuildError> {
        const ALLOWED_CACHE_FLAGS: u64 = (1 << 3) | (1 << 4) | (1 << 7);
        if cache_flags & !ALLOWED_CACHE_FLAGS != 0 {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }
        if mapping.page_size().bytes() != PAGE_BYTES {
            return Err(PageTableBuildError::UnsupportedPageSize);
        }
        if !mapping.permissions().is_readable() {
            return Err(PageTableBuildError::ReadPermissionRequired);
        }

        let virtual_address = mapping.virtual_start().value();
        if !is_canonical(virtual_address, self.linear_address_bits) {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }

        let physical_address = mapping.physical_start().value();
        if physical_address == 0 || !physical_address.is_multiple_of(PAGE_BYTES) {
            return Err(PageTableBuildError::BackingFrameMismatch);
        }
        if physical_address & !self.physical_address_mask != 0 {
            return Err(PageTableBuildError::PhysicalAddressOutOfRange);
        }

        let executable = mapping.permissions().is_executable();
        if !executable && !nx_is_enabled() {
            return Err(PageTableBuildError::NoExecuteUnavailable);
        }

        let leaf_flags = PRESENT
            | cache_flags
            | (if USER { USER_ACCESSIBLE } else { 0 })
            | (if mapping.permissions().is_writable() {
                WRITABLE
            } else {
                0
            })
            | (if executable { 0 } else { NO_EXECUTE });

        if USER {
            #[cfg(any(
                feature = "qemu-user-mode-test",
                feature = "qemu-user-process-test",
                feature = "qemu-user-preempt-test",
                not(any(
                    feature = "qemu-buddy-page-table-test",
                    feature = "qemu-irq-entry-test",
                    feature = "qemu-pm-clock-test"
                ))
            ))]
            {
                self.install_4k_leaf_branch(
                    virtual_address,
                    physical_address | leaf_flags,
                    LeafBranch::User,
                )
            }
            #[cfg(not(any(
                feature = "qemu-user-mode-test",
                feature = "qemu-user-process-test",
                feature = "qemu-user-preempt-test",
                not(any(
                    feature = "qemu-buddy-page-table-test",
                    feature = "qemu-irq-entry-test",
                    feature = "qemu-pm-clock-test"
                ))
            )))]
            {
                unreachable!()
            }
        } else {
            self.install_4k_leaf(virtual_address, physical_address | leaf_flags, false)
        }
    }

    /// Reserve one canonical, page-aligned 4 KiB virtual page as a guard.
    ///
    /// The leaf entry remains non-present. Bit 9 is used only as a software
    /// marker, so hardware page walks still fault on access. Guard pages are
    /// tracked separately from present mappings and never increase
    /// `mapping_count`. The hierarchy remains detached; this method does not
    /// activate CR3 or perform TLB operations.
    pub fn reserve_guard_4k(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<(), PageTableBuildError> {
        let address = virtual_address.value();
        if !address.is_multiple_of(PAGE_BYTES) {
            return Err(PageTableBuildError::GuardPageMisaligned);
        }
        let last_byte = address
            .checked_add(PAGE_BYTES - 1)
            .ok_or(PageTableBuildError::GuardPageAddressOverflow)?;
        if !is_canonical(address, self.linear_address_bits)
            || !is_canonical(last_byte, self.linear_address_bits)
        {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }

        self.install_4k_leaf(address, GUARD_PAGE_MARKER, true)
    }

    /// Supervisor/guard install entry. Outside the user-mode profile
    /// this is the original implementation verbatim (default ELF
    /// unchanged); inside it delegates to the branch-aware version.
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    fn install_4k_leaf(
        &mut self,
        virtual_address: u64,
        leaf_value: u64,
        is_guard: bool,
    ) -> Result<(), PageTableBuildError> {
        self.install_4k_leaf_branch(
            virtual_address,
            leaf_value,
            if is_guard {
                LeafBranch::Guard
            } else {
                LeafBranch::Supervisor
            },
        )
    }

    /// Install a present mapping or a non-present guard marker into a 4 KiB
    /// leaf. Missing intermediate tables are prepared privately and linked
    /// into the detached hierarchy only after the leaf is initialized.
    #[cfg(not(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )))]
    fn install_4k_leaf(
        &mut self,
        virtual_address: u64,
        leaf_value: u64,
        is_guard: bool,
    ) -> Result<(), PageTableBuildError> {
        if is_guard {
            if self.guard_count == usize::MAX {
                return Err(PageTableBuildError::GuardPageCountOverflow);
            }
        } else if self.mapping_count == usize::MAX {
            return Err(PageTableBuildError::MappingCountOverflow);
        }

        let mut indices = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(virtual_address, self.levels, depth);
        }

        let leaf_depth = self.levels as usize - 1;
        let mut path_frames = [usize::MAX; 5];
        path_frames[0] = 0;
        let mut current_frame_index = 0usize;
        let mut missing_parent_depth = None;

        // Inspect the existing branch before changing any entry.
        for depth in 0..leaf_depth {
            let entry = self.read_entry(current_frame_index, indices[depth])?;
            if entry == 0 {
                missing_parent_depth = Some(depth);
                break;
            }
            if entry & PRESENT == 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            if entry & HUGE_PAGE != 0 {
                return Err(if is_guard {
                    PageTableBuildError::GuardPageConflictsWithLargeMapping
                } else {
                    PageTableBuildError::InvalidConstructedEntry
                });
            }

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if !is_valid_intermediate_entry(entry, child_physical_address) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            path_frames[depth + 1] = child_frame_index;
            current_frame_index = child_frame_index;
        }

        let additional_frames = missing_parent_depth
            .map(|depth| leaf_depth - depth)
            .unwrap_or(0);
        let mut new_frame_indices = [usize::MAX; 5];

        // Preflight a distinct set of inactive frame slots. Do not mutate the
        // activity bitmap until the complete branch has been reserved.
        for selected in 0..additional_frames {
            let candidate = (0..self.table_frames.len()).find(|index| {
                !self.table_frame_active[*index]
                    && !new_frame_indices[..selected].contains(index)
                    && self.table_frames[*index].is_some()
            });
            new_frame_indices[selected] =
                candidate.ok_or(PageTableBuildError::TableWorkspaceExhausted)?;
        }

        let leaf_frame_index = if additional_frames > 0 {
            new_frame_indices[additional_frames - 1]
        } else {
            path_frames[leaf_depth]
        };

        let existing_leaf = self.read_entry(leaf_frame_index, indices[leaf_depth])?;
        if existing_leaf == GUARD_PAGE_MARKER {
            return Err(if is_guard {
                PageTableBuildError::GuardPageAlreadyReserved
            } else {
                PageTableBuildError::GuardPageReserved
            });
        }
        if existing_leaf != 0 {
            return if existing_leaf & PRESENT != 0 {
                Err(PageTableBuildError::EntryAlreadyOccupied)
            } else {
                Err(PageTableBuildError::InvalidConstructedEntry)
            };
        }

        let new_used_count = self
            .used_table_frames
            .checked_add(additional_frames)
            .ok_or(PageTableBuildError::TableWorkspaceExhausted)?;
        if new_used_count > self.table_frames.len() {
            return Err(PageTableBuildError::TableWorkspaceExhausted);
        }

        // An inactive table must be empty before it is reused. This also
        // validates the invariant established by unmap/release reclamation.
        for frame_index in &new_frame_indices[..additional_frames] {
            if !self.table_is_empty(*frame_index)? {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
        }

        // Reserve selected frames in metadata before publishing any parent
        // entry. All selected frames are owned by this hierarchy's workspace.
        for frame_index in &new_frame_indices[..additional_frames] {
            self.table_frame_active[*frame_index] = true;
        }
        self.used_table_frames = new_used_count;

        // Build from the leaf upward. The link into the existing hierarchy is
        // written last, so an incomplete new branch is never root-reachable.
        let commit_result = (|| {
            self.write_entry(leaf_frame_index, indices[leaf_depth], leaf_value)?;

            if let Some(depth) = missing_parent_depth {
                for child_offset in (1..additional_frames).rev() {
                    let parent_frame_index = new_frame_indices[child_offset - 1];
                    let child_frame_index = new_frame_indices[child_offset];
                    let parent_depth = depth + child_offset;
                    let child_address = self.table_frame_address(child_frame_index)?;
                    self.write_entry(
                        parent_frame_index,
                        indices[parent_depth],
                        child_address | PRESENT | WRITABLE,
                    )?;
                }

                let first_child_address = self.table_frame_address(new_frame_indices[0])?;
                self.write_entry(
                    path_frames[depth],
                    indices[depth],
                    first_child_address | PRESENT | WRITABLE,
                )?;
            }
            Ok(())
        })();

        if let Err(error) = commit_result {
            // The parent link is the final write. If it fails, the new branch
            // is still unreachable; retain any frame whose clearing fails.
            for frame_index in &new_frame_indices[..additional_frames] {
                if self.clear_table_frame(*frame_index).is_ok() {
                    self.table_frame_active[*frame_index] = false;
                    self.used_table_frames -= 1;
                }
            }
            return Err(error);
        }

        if is_guard {
            self.guard_count += 1;
        } else {
            self.mapping_count += 1;
        }
        Ok(())
    }

    /// Change the effective permissions of one existing 4 KiB leaf in this
    /// detached hierarchy. The physical backing and mapping count are unchanged.
    ///
    /// The operation changes only the leaf's writable and NX bits, preserving
    /// the physical address and all other leaf flags. Intermediate entries in
    /// hierarchies built by this type are supervisor, writable, and executable,
    /// so the leaf controls the effective W/X policy.
    ///
    /// Returns the previous translation, or `Ok(None)` when the page is absent.
    /// A 2 MiB leaf is rejected rather than partially changing its permissions.
    /// No TLB invalidation is performed: this API is for detached page tables
    /// that are not loaded in CR3.
    ///
    /// Install a present mapping or a non-present guard marker into a 4 KiB
    /// leaf. Missing intermediate tables are prepared privately and linked
    /// into the detached hierarchy only after the leaf is initialized.
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    fn install_4k_leaf_branch(
        &mut self,
        virtual_address: u64,
        leaf_value: u64,
        branch: LeafBranch,
    ) -> Result<(), PageTableBuildError> {
        let is_guard = branch == LeafBranch::Guard;
        if is_guard {
            if self.guard_count == usize::MAX {
                return Err(PageTableBuildError::GuardPageCountOverflow);
            }
        } else if self.mapping_count == usize::MAX {
            return Err(PageTableBuildError::MappingCountOverflow);
        }

        let mut indices = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(virtual_address, self.levels, depth);
        }

        let leaf_depth = self.levels as usize - 1;
        let mut path_frames = [usize::MAX; 5];
        path_frames[0] = 0;
        let mut current_frame_index = 0usize;
        let mut missing_parent_depth = None;

        // Inspect the existing branch before changing any entry.
        for depth in 0..leaf_depth {
            let entry = self.read_entry(current_frame_index, indices[depth])?;
            if entry == 0 {
                missing_parent_depth = Some(depth);
                break;
            }
            if entry & PRESENT == 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            if entry & HUGE_PAGE != 0 {
                return Err(if is_guard {
                    PageTableBuildError::GuardPageConflictsWithLargeMapping
                } else {
                    PageTableBuildError::InvalidConstructedEntry
                });
            }

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            let branch_valid = match branch {
                LeafBranch::Supervisor => {
                    is_valid_intermediate_entry(entry, child_physical_address)
                }
                #[cfg(any(
                    feature = "qemu-user-mode-test",
                    feature = "qemu-user-process-test",
                    feature = "qemu-user-preempt-test",
                    not(any(
                        feature = "qemu-buddy-page-table-test",
                        feature = "qemu-irq-entry-test",
                        feature = "qemu-pm-clock-test"
                    ))
                ))]
                LeafBranch::User => is_valid_user_intermediate_entry(entry, child_physical_address),
                LeafBranch::Guard => is_valid_any_intermediate_entry(entry, child_physical_address),
            };
            if !branch_valid {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            path_frames[depth + 1] = child_frame_index;
            current_frame_index = child_frame_index;
        }

        let additional_frames = missing_parent_depth
            .map(|depth| leaf_depth - depth)
            .unwrap_or(0);
        let mut new_frame_indices = [usize::MAX; 5];

        // Preflight a distinct set of inactive frame slots. Do not mutate the
        // activity bitmap until the complete branch has been reserved.
        for selected in 0..additional_frames {
            let candidate = (0..self.table_frames.len()).find(|index| {
                !self.table_frame_active[*index]
                    && !new_frame_indices[..selected].contains(index)
                    && self.table_frames[*index].is_some()
            });
            new_frame_indices[selected] =
                candidate.ok_or(PageTableBuildError::TableWorkspaceExhausted)?;
        }

        let leaf_frame_index = if additional_frames > 0 {
            new_frame_indices[additional_frames - 1]
        } else {
            path_frames[leaf_depth]
        };

        let existing_leaf = self.read_entry(leaf_frame_index, indices[leaf_depth])?;
        if existing_leaf == GUARD_PAGE_MARKER {
            return Err(if is_guard {
                PageTableBuildError::GuardPageAlreadyReserved
            } else {
                PageTableBuildError::GuardPageReserved
            });
        }
        if existing_leaf != 0 {
            return if existing_leaf & PRESENT != 0 {
                Err(PageTableBuildError::EntryAlreadyOccupied)
            } else {
                Err(PageTableBuildError::InvalidConstructedEntry)
            };
        }

        let new_used_count = self
            .used_table_frames
            .checked_add(additional_frames)
            .ok_or(PageTableBuildError::TableWorkspaceExhausted)?;
        if new_used_count > self.table_frames.len() {
            return Err(PageTableBuildError::TableWorkspaceExhausted);
        }

        // An inactive table must be empty before it is reused. This also
        // validates the invariant established by unmap/release reclamation.
        for frame_index in &new_frame_indices[..additional_frames] {
            if !self.table_is_empty(*frame_index)? {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
        }

        // Reserve selected frames in metadata before publishing any parent
        // entry. All selected frames are owned by this hierarchy's workspace.
        for frame_index in &new_frame_indices[..additional_frames] {
            self.table_frame_active[*frame_index] = true;
        }
        self.used_table_frames = new_used_count;

        // Build from the leaf upward. The link into the existing hierarchy is
        // written last, so an incomplete new branch is never root-reachable.
        let commit_result = (|| {
            self.write_entry(leaf_frame_index, indices[leaf_depth], leaf_value)?;

            if let Some(depth) = missing_parent_depth {
                for child_offset in (1..additional_frames).rev() {
                    let parent_frame_index = new_frame_indices[child_offset - 1];
                    let child_frame_index = new_frame_indices[child_offset];
                    let parent_depth = depth + child_offset;
                    let child_address = self.table_frame_address(child_frame_index)?;
                    self.write_entry(
                        parent_frame_index,
                        indices[parent_depth],
                        child_address
                            | PRESENT
                            | WRITABLE
                            | (if cfg!(any(
                                feature = "qemu-user-mode-test",
                                feature = "qemu-user-process-test",
                                feature = "qemu-user-preempt-test",
                                not(any(
                                    feature = "qemu-buddy-page-table-test",
                                    feature = "qemu-irq-entry-test",
                                    feature = "qemu-pm-clock-test"
                                ))
                            )) && branch == LeafBranch::User
                            {
                                USER_ACCESSIBLE
                            } else {
                                0
                            }),
                    )?;
                }

                let first_child_address = self.table_frame_address(new_frame_indices[0])?;
                self.write_entry(
                    path_frames[depth],
                    indices[depth],
                    first_child_address
                        | PRESENT
                        | WRITABLE
                        | (if branch == LeafBranch::User {
                            USER_ACCESSIBLE
                        } else {
                            0
                        }),
                )?;
            }
            Ok(())
        })();

        if let Err(error) = commit_result {
            // The parent link is the final write. If it fails, the new branch
            // is still unreachable; retain any frame whose clearing fails.
            for frame_index in &new_frame_indices[..additional_frames] {
                if self.clear_table_frame(*frame_index).is_ok() {
                    self.table_frame_active[*frame_index] = false;
                    self.used_table_frames -= 1;
                }
            }
            return Err(error);
        }

        if is_guard {
            self.guard_count += 1;
        } else {
            self.mapping_count += 1;
        }
        Ok(())
    }

    /// Change the effective permissions of one existing 4 KiB leaf in this
    /// detached hierarchy. The physical backing and mapping count are unchanged.
    ///
    /// The operation changes only the leaf's writable and NX bits, preserving
    /// the physical address and all other leaf flags. Intermediate entries in
    /// hierarchies built by this type are supervisor, writable, and executable,
    /// so the leaf controls the effective W/X policy.
    ///
    /// Returns the previous translation, or `Ok(None)` when the page is absent.
    /// A 2 MiB leaf is rejected rather than partially changing its permissions.
    /// No TLB invalidation is performed: this API is for detached page tables
    /// that are not loaded in CR3.
    pub fn protect_4k(
        &mut self,
        virtual_address: VirtualAddress,
        permissions: PagePermissions,
    ) -> Result<Option<DetachedPageTranslation>, PageTableBuildError> {
        let address = virtual_address.value();
        if !is_canonical(address, self.linear_address_bits) {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }
        if !permissions.is_readable() {
            return Err(PageTableBuildError::ReadPermissionRequired);
        }
        if !permissions.is_executable() && !nx_is_enabled() {
            return Err(PageTableBuildError::NoExecuteUnavailable);
        }

        let previous = match self.translate(virtual_address)? {
            Some(translation) => translation,
            None => return Ok(None),
        };
        if previous.page_size_bytes() != PAGE_BYTES {
            return Err(PageTableBuildError::LargePageProtectionUnsupported);
        }

        let mut indices = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(address, self.levels, depth);
        }

        let leaf_depth = self.levels as usize - 1;
        let mut current_frame_index = 0usize;
        for depth in 0..leaf_depth {
            let entry = self.read_entry(current_frame_index, indices[depth])?;
            if entry == 0 || entry & PRESENT == 0 || entry & HUGE_PAGE != 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if !is_valid_any_intermediate_entry(entry, child_physical_address) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            current_frame_index = child_frame_index;
        }

        let old_entry = self.read_entry(current_frame_index, indices[leaf_depth])?;
        if old_entry & PRESENT == 0 {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }
        let physical_base = old_entry & self.physical_address_mask;
        if physical_base == 0
            || physical_base != (previous.physical_address().value() & !(PAGE_BYTES - 1))
        {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }

        let mut new_entry = old_entry & !(WRITABLE | NO_EXECUTE);
        if permissions.is_writable() {
            new_entry |= WRITABLE;
        }
        if !permissions.is_executable() {
            new_entry |= NO_EXECUTE;
        }

        self.write_entry(current_frame_index, indices[leaf_depth], new_entry)?;

        let verified = match self.translate(virtual_address) {
            Ok(Some(current)) => {
                current.physical_address() == previous.physical_address()
                    && current.page_size_bytes() == PAGE_BYTES
                    && current.is_writable() == permissions.is_writable()
                    && current.is_executable() == permissions.is_executable()
                    && !current.is_user_accessible()
            }
            _ => false,
        };

        if !verified {
            self.write_entry(current_frame_index, indices[leaf_depth], old_entry)
                .map_err(|_| PageTableBuildError::ProtectionRollbackFailed)?;
            let restored = matches!(
                self.translate(virtual_address),
                Ok(Some(current))
                    if current.physical_address() == previous.physical_address()
                        && current.page_size_bytes() == previous.page_size_bytes()
                        && current.is_writable() == previous.is_writable()
                        && current.is_executable() == previous.is_executable()
                        && current.is_user_accessible() == previous.is_user_accessible()
            );
            if !restored {
                return Err(PageTableBuildError::ProtectionRollbackFailed);
            }
            return Err(PageTableBuildError::ProtectionVerificationFailed);
        }

        Ok(Some(previous))
    }

    /// Release a previously reserved 4 KiB guard page.
    ///
    /// The non-present software marker is cleared and any newly empty
    /// intermediate tables are reclaimed into the caller-owned table pool.
    /// Returns `false` when no hierarchy or leaf exists at the requested page.
    pub fn release_guard_4k(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<bool, PageTableBuildError> {
        let address = virtual_address.value();
        if !address.is_multiple_of(PAGE_BYTES) {
            return Err(PageTableBuildError::GuardPageMisaligned);
        }
        let last_byte = address
            .checked_add(PAGE_BYTES - 1)
            .ok_or(PageTableBuildError::GuardPageAddressOverflow)?;
        if !is_canonical(address, self.linear_address_bits)
            || !is_canonical(last_byte, self.linear_address_bits)
        {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }

        let mut indices = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(address, self.levels, depth);
        }

        let leaf_depth = self.levels as usize - 1;
        let mut path_frames = [usize::MAX; 5];
        path_frames[0] = 0;
        let mut current_frame_index = 0usize;
        let mut deepest_existing_depth = 0usize;
        let mut stopped_at_missing_entry = false;
        let mut found_guard = false;

        for depth in 0..self.levels as usize {
            let entry = self.read_entry(current_frame_index, indices[depth])?;
            if entry == 0 {
                deepest_existing_depth = depth;
                stopped_at_missing_entry = true;
                break;
            }
            deepest_existing_depth = depth;

            if depth == leaf_depth {
                if entry == GUARD_PAGE_MARKER {
                    found_guard = true;
                } else if entry & PRESENT != 0 {
                    return Err(PageTableBuildError::GuardPageNotReserved);
                } else {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                break;
            }

            if entry & PRESENT == 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            if entry & HUGE_PAGE != 0 {
                return Err(PageTableBuildError::GuardPageConflictsWithLargeMapping);
            }

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if !is_valid_any_intermediate_entry(entry, child_physical_address) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            path_frames[depth + 1] = child_frame_index;
            current_frame_index = child_frame_index;
        }

        if found_guard {
            if self.guard_count == 0 {
                return Err(PageTableBuildError::GuardPageCountUnderflow);
            }

            // Clear the non-present marker before considering any ancestor for
            // reclamation. The page is now an ordinary unmapped virtual address.
            self.write_entry(path_frames[leaf_depth], indices[leaf_depth], 0)?;
            self.guard_count -= 1;
        }

        // If a previous release cleared the leaf but failed while detaching an
        // empty parent, a retry can still finish pruning the empty branch.
        let prune_depth = if stopped_at_missing_entry {
            deepest_existing_depth
        } else {
            leaf_depth
        };

        for child_depth in (1..=prune_depth).rev() {
            let child_frame_index = path_frames[child_depth];
            if child_frame_index == usize::MAX {
                break;
            }
            if !self.table_frame_active[child_frame_index] || self.used_table_frames <= 1 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            if !self.table_is_empty(child_frame_index)? {
                break;
            }

            self.write_entry(path_frames[child_depth - 1], indices[child_depth - 1], 0)?;
            self.table_frame_active[child_frame_index] = false;
            self.used_table_frames -= 1;
        }

        Ok(found_guard)
    }

    /// Remove one 4 KiB mapping from the detached hierarchy.
    ///
    /// The returned translation describes the removed leaf. The backing
    /// physical frame remains owned by the caller and is never released here.
    /// Empty intermediate tables are detached and returned to this builder's
    /// bounded table-frame workspace for later reuse. The root is never freed.
    pub fn unmap_4k(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<Option<DetachedPageTranslation>, PageTableBuildError> {
        let address = virtual_address.value();
        if !is_canonical(address, self.linear_address_bits) {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }

        let mut indices = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(address, self.levels, depth);
        }

        let leaf_depth = self.levels as usize - 1;
        let mut path_frames = [usize::MAX; 5];
        path_frames[0] = 0;
        let mut current_frame_index = 0usize;
        let mut effective_writable = true;
        let mut effective_executable = true;
        let mut effective_user_accessible = true;
        let mut leaf_entry = 0u64;
        let mut deepest_existing_depth = 0usize;
        let mut stopped_at_missing_entry = false;

        for depth in 0..self.levels as usize {
            let entry = self.read_entry(current_frame_index, indices[depth])?;
            if entry == 0 {
                deepest_existing_depth = depth;
                stopped_at_missing_entry = true;
                break;
            }
            deepest_existing_depth = depth;
            if entry & PRESENT == 0 {
                if depth == leaf_depth && entry == GUARD_PAGE_MARKER {
                    return Err(PageTableBuildError::GuardPageEncountered);
                }
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            effective_writable &= entry & WRITABLE != 0;
            effective_executable &= entry & NO_EXECUTE == 0;
            effective_user_accessible &= entry & USER_ACCESSIBLE != 0;

            if depth == leaf_depth {
                leaf_entry = entry;
                break;
            }

            if entry & HUGE_PAGE != 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if !is_valid_any_intermediate_entry(entry, child_physical_address) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            path_frames[depth + 1] = child_frame_index;
            current_frame_index = child_frame_index;
        }

        let removed = if leaf_entry == 0 {
            None
        } else {
            if self.mapping_count == 0 {
                return Err(PageTableBuildError::MappingCountUnderflow);
            }

            let physical_base = leaf_entry & self.physical_address_mask;
            if physical_base == 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            let page_offset = address & (PAGE_BYTES - 1);
            let physical_address = physical_base
                .checked_add(page_offset)
                .ok_or(PageTableBuildError::PhysicalAddressOverflow)?;
            let translation = DetachedPageTranslation {
                physical_address: PhysicalAddress::new(physical_address),
                page_size_bytes: PAGE_BYTES,
                writable: effective_writable,
                executable: effective_executable,
                user_accessible: effective_user_accessible,
                pat_index: decode_leaf_pat_index(leaf_entry, false),
            };

            // Clear the leaf first. Only then may now-empty ancestors be detached.
            self.write_entry(path_frames[leaf_depth], indices[leaf_depth], 0)?;
            self.mapping_count -= 1;
            Some(translation)
        };

        // If the leaf was already absent, still inspect the existing path. This
        // lets a retry finish reclamation after an earlier recoverable failure.
        let prune_depth = if stopped_at_missing_entry {
            deepest_existing_depth
        } else {
            leaf_depth
        };

        // Walk back toward the root. Reclaim only tables that are completely
        // empty; stop at the first table that still contains another mapping.
        for child_depth in (1..=prune_depth).rev() {
            let child_frame_index = path_frames[child_depth];
            if child_frame_index == usize::MAX {
                break;
            }
            if !self.table_frame_active[child_frame_index] || self.used_table_frames <= 1 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            if !self.table_is_empty(child_frame_index)? {
                break;
            }

            self.write_entry(path_frames[child_depth - 1], indices[child_depth - 1], 0)?;
            self.table_frame_active[child_frame_index] = false;
            self.used_table_frames -= 1;
        }

        Ok(removed)
    }

    /// Remove one 2 MiB leaf mapping from the detached hierarchy.
    /// The backing physical range remains owned by the caller. Empty ancestor
    /// tables are detached and returned to the bounded table-frame workspace.
    pub fn unmap_2m(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<Option<DetachedPageTranslation>, PageTableBuildError> {
        let address = virtual_address.value();
        if !is_canonical(address, self.linear_address_bits) {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }
        if !address.is_multiple_of(LARGE_PAGE_BYTES) {
            return Err(PageTableBuildError::LargePageMisaligned);
        }

        let mut indices = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(address, self.levels, depth);
        }
        let leaf_depth = self.levels as usize - 2;
        let mut path_frames = [usize::MAX; 5];
        path_frames[0] = 0;
        let mut current_frame_index = 0usize;
        let mut effective_writable = true;
        let mut effective_executable = true;
        let mut effective_user_accessible = true;

        for depth in 0..=leaf_depth {
            let entry = self.read_entry(current_frame_index, indices[depth])?;
            if entry == 0 {
                return Ok(None);
            }
            if entry & PRESENT == 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            effective_writable &= entry & WRITABLE != 0;
            effective_executable &= entry & NO_EXECUTE == 0;
            effective_user_accessible &= entry & USER_ACCESSIBLE != 0;

            if depth == leaf_depth {
                if entry & HUGE_PAGE == 0 || self.mapping_count == 0 {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                let physical_base = (entry & self.physical_address_mask) & !(LARGE_PAGE_BYTES - 1);
                if physical_base == 0 {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                let translation = DetachedPageTranslation {
                    physical_address: PhysicalAddress::new(physical_base),
                    page_size_bytes: LARGE_PAGE_BYTES,
                    writable: effective_writable,
                    executable: effective_executable,
                    user_accessible: effective_user_accessible,
                    pat_index: decode_leaf_pat_index(entry, true),
                };
                self.write_entry(current_frame_index, indices[depth], 0)?;
                self.mapping_count -= 1;

                for child_depth in (1..=leaf_depth).rev() {
                    let child_frame_index = path_frames[child_depth];
                    if child_frame_index == usize::MAX
                        || !self.table_frame_active[child_frame_index]
                        || self.used_table_frames <= 1
                    {
                        return Err(PageTableBuildError::InvalidConstructedEntry);
                    }
                    if !self.table_is_empty(child_frame_index)? {
                        break;
                    }
                    self.write_entry(path_frames[child_depth - 1], indices[child_depth - 1], 0)?;
                    self.table_frame_active[child_frame_index] = false;
                    self.used_table_frames -= 1;
                }
                return Ok(Some(translation));
            }

            if entry & HUGE_PAGE != 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if !is_valid_any_intermediate_entry(entry, child_physical_address) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            path_frames[depth + 1] = child_frame_index;
            current_frame_index = child_frame_index;
        }

        Ok(None)
    }

    /// Walk the detached hierarchy as a hardware page walker would.
    ///
    /// The walk reads only the allocator-owned table frames through the
    /// existing HHDM. It does not activate the root or dereference the
    /// resulting virtual address. Intermediate entries may contain the
    /// hardware-managed Accessed bit after a test-only temporary CR3 load;
    /// all other non-leaf flags remain strictly validated.
    pub fn translate(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<Option<DetachedPageTranslation>, PageTableBuildError> {
        let address = virtual_address.value();
        if !is_canonical(address, self.linear_address_bits) {
            return Err(PageTableBuildError::NonCanonicalVirtualAddress);
        }

        let mut effective_writable = true;
        let mut effective_executable = true;
        let mut effective_user_accessible = true;
        let mut current_frame_index = 0usize;

        for depth in 0..self.levels as usize {
            let index = page_table_index(address, self.levels, depth);
            let entry = self.read_entry(current_frame_index, index)?;

            if entry == 0 {
                return Ok(None);
            }
            let is_leaf = depth + 1 == self.levels as usize;
            if is_leaf && entry == GUARD_PAGE_MARKER {
                return Err(PageTableBuildError::GuardPageEncountered);
            }
            if entry & PRESENT == 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            effective_writable &= entry & WRITABLE != 0;
            effective_executable &= entry & NO_EXECUTE == 0;
            effective_user_accessible &= entry & USER_ACCESSIBLE != 0;

            if !is_leaf && entry & HUGE_PAGE != 0 {
                let shift = 12 + 9 * (self.levels as usize - depth - 1);
                if shift != 21 {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                let page_size_bytes = 1u64 << shift;
                let physical_base = (entry & self.physical_address_mask) & !(page_size_bytes - 1);
                if physical_base == 0 {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                let page_offset = address & (page_size_bytes - 1);
                let physical_address = physical_base
                    .checked_add(page_offset)
                    .ok_or(PageTableBuildError::PhysicalAddressOverflow)?;
                return Ok(Some(DetachedPageTranslation {
                    physical_address: PhysicalAddress::new(physical_address),
                    page_size_bytes,
                    writable: effective_writable,
                    executable: effective_executable,
                    user_accessible: effective_user_accessible,
                    pat_index: decode_leaf_pat_index(entry, true),
                }));
            }

            if is_leaf {
                let physical_base = entry & self.physical_address_mask;
                if physical_base == 0 {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                let page_offset = address & (PAGE_BYTES - 1);
                let physical_address = physical_base
                    .checked_add(page_offset)
                    .ok_or(PageTableBuildError::PhysicalAddressOverflow)?;

                return Ok(Some(DetachedPageTranslation {
                    physical_address: PhysicalAddress::new(physical_address),
                    page_size_bytes: PAGE_BYTES,
                    writable: effective_writable,
                    executable: effective_executable,
                    user_accessible: effective_user_accessible,
                    pat_index: decode_leaf_pat_index(entry, false),
                }));
            }

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if !is_valid_any_intermediate_entry(entry, child_physical_address) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            current_frame_index = child_frame_index;
        }

        Ok(None)
    }

    /// Verify one mapping by walking the detached hierarchy and comparing the
    /// resulting physical address and effective permissions with its request.
    pub fn verify_mapping<F: PhysicalFrameToken + ?Sized>(
        &mut self,
        mapping: PageMapping,
        backing_frame: &F,
    ) -> Result<(), PageTableBuildError> {
        if mapping.page_size().bytes() != PAGE_BYTES
            || mapping.physical_start().value() != backing_frame.start_address()
        {
            return Err(PageTableBuildError::BackingFrameMismatch);
        }

        let translation = self
            .translate(mapping.virtual_start())?
            .ok_or(PageTableBuildError::InvalidConstructedEntry)?;

        if translation.physical_address().value() != backing_frame.start_address()
            || translation.page_size_bytes() != PAGE_BYTES
            || translation.is_writable() != mapping.permissions().is_writable()
            || translation.is_executable() != mapping.permissions().is_executable()
            || translation.is_user_accessible()
        {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }

        Ok(())
    }

    /// Count present leaves whose effective permission is
    /// user-accessible (U/S set at every level). UM-01 isolation
    /// invariant: exactly the intended window leaves, nothing else
    /// in the whole candidate. The walk validates every intermediate
    /// against the two exact shapes and rejects anything else.
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    pub fn count_user_mappings(&mut self) -> Result<usize, PageTableBuildError> {
        // Bounded explicit stack, packed u16 entries:
        // frame index (bits 0..10, capacity <= 512), depth
        // (bits 10..13, at most 5), user-so-far (bit 13).
        // 640 entries cover any hierarchy this builder can hold
        // because each stack entry names a distinct active table.
        // Packed form keeps this walk's frame at 2 KiB: UM-02b
        // runs it inside the APIC transaction call chain, where
        // the tuple form (24 KiB) broke the 32 KiB bootstrap
        // stack headroom gate.
        let mut stack = [1u16 << 13; 640];
        let mut stack_len = 1usize;
        let mut count = 0usize;
        while stack_len > 0 {
            stack_len -= 1;
            let packed = stack[stack_len];
            let frame_index = usize::from(packed & 0x3ff);
            let depth = usize::from((packed >> 10) & 0x7);
            let user_so_far = packed & (1 << 13) != 0;
            let is_leaf_level = depth + 1 == self.levels as usize;
            for entry_index in 0..ENTRY_COUNT {
                let entry = self.read_entry(frame_index, entry_index)?;
                if entry == 0 || entry == GUARD_PAGE_MARKER {
                    continue;
                }
                if entry & PRESENT == 0 {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                let user_here = user_so_far && entry & USER_ACCESSIBLE != 0;
                if is_leaf_level || entry & HUGE_PAGE != 0 {
                    if user_here {
                        count += 1;
                    }
                    continue;
                }
                let child_physical_address = entry & self.physical_address_mask;
                if !is_valid_any_intermediate_entry(entry, child_physical_address) {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                let child_frame_index = self
                    .find_used_table_frame(child_physical_address)
                    .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
                if stack_len >= stack.len() || child_frame_index > 0x3ff {
                    return Err(PageTableBuildError::InvalidConstructedEntry);
                }
                stack[stack_len] = (child_frame_index as u16)
                    | (((depth + 1) as u16) << 10)
                    | if user_here { 1 << 13 } else { 0 };
                stack_len += 1;
            }
        }
        Ok(count)
    }

    fn read_entry(
        &mut self,
        frame_index: usize,
        entry_index: usize,
    ) -> Result<u64, PageTableBuildError> {
        if entry_index >= ENTRY_COUNT {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }
        let frame = self
            .table_frames
            .get_mut(frame_index)
            .and_then(Option::as_mut)
            .ok_or(PageTableBuildError::MissingTableFrame)?;
        let window =
            unsafe { self.direct_map.view_frame(frame) }.map_err(PageTableBuildError::DirectMap)?;
        window
            .read_u64(entry_index * ENTRY_BYTES)
            .map_err(PageTableBuildError::DirectMap)
    }

    fn write_entry(
        &mut self,
        frame_index: usize,
        entry_index: usize,
        value: u64,
    ) -> Result<(), PageTableBuildError> {
        if entry_index >= ENTRY_COUNT {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }
        let frame = self
            .table_frames
            .get_mut(frame_index)
            .and_then(Option::as_mut)
            .ok_or(PageTableBuildError::MissingTableFrame)?;
        let mut window =
            unsafe { self.direct_map.view_frame(frame) }.map_err(PageTableBuildError::DirectMap)?;
        window
            .write_u64(entry_index * ENTRY_BYTES, value)
            .map_err(PageTableBuildError::DirectMap)
    }

    fn find_used_table_frame(&self, physical_address: u64) -> Option<usize> {
        self.table_frames
            .iter()
            .enumerate()
            .find_map(|(index, slot)| {
                if !self.table_frame_active[index] {
                    return None;
                }
                slot.as_ref()
                    .filter(|frame| frame.start_address() == physical_address)
                    .map(|_| index)
            })
    }

    fn table_is_empty(&mut self, frame_index: usize) -> Result<bool, PageTableBuildError> {
        for entry_index in 0..ENTRY_COUNT {
            if self.read_entry(frame_index, entry_index)? != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn clear_table_frame(&mut self, frame_index: usize) -> Result<(), PageTableBuildError> {
        for entry_index in 0..ENTRY_COUNT {
            self.write_entry(frame_index, entry_index, 0)?;
        }
        Ok(())
    }

    fn table_frame_address(&self, frame_index: usize) -> Result<u64, PageTableBuildError> {
        if !self
            .table_frame_active
            .get(frame_index)
            .copied()
            .unwrap_or(false)
        {
            return Err(PageTableBuildError::MissingTableFrame);
        }
        self.table_frames
            .get(frame_index)
            .and_then(Option::as_ref)
            .map(|frame| frame.start_address())
            .ok_or(PageTableBuildError::MissingTableFrame)
    }

    pub fn root_physical_address(&self) -> u64 {
        self.table_frames[0]
            .as_ref()
            .map(|frame| frame.start_address())
            .unwrap_or(0)
    }

    pub const fn levels(&self) -> u8 {
        self.levels
    }

    /// Frame granularity required by this page-table workspace.
    pub fn frame_size(&self) -> crate::memory::FrameSize {
        self.direct_map.frame_size()
    }

    pub const fn physical_address_bits(&self) -> u8 {
        self.physical_address_bits
    }

    pub const fn mapping_count(&self) -> usize {
        self.mapping_count
    }

    /// Number of reserved non-present guard leaves in this detached hierarchy.
    pub const fn guard_count(&self) -> usize {
        self.guard_count
    }

    pub const fn used_table_frames(&self) -> usize {
        self.used_table_frames
    }

    pub fn table_frame_physical_address_at(&self, index: usize) -> Option<u64> {
        self.table_frames
            .get(index)
            .and_then(Option::as_ref)
            .map(|frame| frame.start_address())
    }

    pub fn table_frame_is_active(&self, index: usize) -> Option<bool> {
        self.table_frame_active.get(index).copied()
    }

    pub const fn table_frame_capacity(&self) -> usize {
        self.table_frames.len()
    }

    /// Borrow the backend-issued frame tokens without transferring ownership.
    pub fn frame_workspace(&self) -> &[Option<T>] {
        self.table_frames
    }

    pub const fn available_table_frames(&self) -> usize {
        self.table_frames.len() - self.used_table_frames
    }

    /// Validate that this detached hierarchy is empty and every workspace
    /// slot still contains its original backend-issued token.
    ///
    /// This check is backend-neutral. It proves that the builder has no mapped
    /// leaves, guards, or live intermediate branches and that the root page is
    /// zeroed. It does not prove that the root was never activated externally.
    pub fn validate_empty_workspace(&mut self) -> Result<(), PageTableBuildError> {
        if self.mapping_count != 0
            || self.guard_count != 0
            || self.used_table_frames != 1
            || self.table_frame_active.first().copied() != Some(true)
            || self.table_frame_active.iter().skip(1).any(|active| *active)
        {
            return Err(PageTableBuildError::PageTableNotEmptyForReclaim);
        }

        match self.table_is_empty(0) {
            Ok(true) => {}
            Ok(false) => return Err(PageTableBuildError::PageTableNotEmptyForReclaim),
            Err(error) => return Err(error),
        }

        if self.table_frames.iter().any(Option::is_none) {
            return Err(PageTableBuildError::IncompleteFrameWorkspace);
        }

        Ok(())
    }

    /// Consume a detached hierarchy and transfer both backing workspaces.
    ///
    /// Unlike `into_empty_frame_workspace`, this operation does not require
    /// mappings, guards, or intermediate tables to have been removed. It
    /// transfers every still-owned frame token and the activity bitmap to the
    /// caller, which can then retire the entire never-activated hierarchy,
    /// clear each page-table frame, and return every token to its issuing
    /// backend.
    ///
    /// # Safety
    /// The caller must guarantee that this root has never been loaded into CR3
    /// on any CPU and that no CPU or external code retains or uses any of its
    /// page-table frame addresses. Every token must remain exclusively owned
    /// and must be returned only to the exact backend instance that issued it.
    /// The caller is responsible for clearing or otherwise safely retiring all
    /// table pages before releasing their tokens. This method does not validate
    /// the hierarchy, clear page contents, or release tokens.
    pub unsafe fn into_detached_frame_workspaces(
        self,
    ) -> (&'slots mut [Option<T>], &'slots mut [bool]) {
        (self.table_frames, self.table_frame_active)
    }

    /// Consume an empty detached hierarchy and return its still-owned frame
    /// tokens to the caller for release through the backend that issued them.
    ///
    /// # Safety
    /// The caller must guarantee that this root has never been loaded into
    /// CR3 on any CPU and that no CPU or external code retains or uses any of
    /// its page-table frame addresses. Every token must be returned only to
    /// the exact backend instance that issued it. This method does not release
    /// tokens; it transfers the workspace borrow back to the caller.
    pub unsafe fn into_empty_frame_workspace(
        mut self,
    ) -> Result<&'slots mut [Option<T>], (PageTableBuildError, Self)> {
        if let Err(error) = self.validate_empty_workspace() {
            return Err((error, self));
        }

        for active in self.table_frame_active.iter_mut() {
            *active = false;
        }

        Ok(self.table_frames)
    }
}

impl<'view, 'slots, 'allocator>
    DetachedPageTable<'view, 'slots, 'allocator, PhysicalFrame<'allocator>>
{
    /// Consume an empty detached hierarchy and transfer its frame workspace to
    /// an explicit physical-frame reclamation handle.
    ///
    /// The method verifies that no mappings, guards, or intermediate branches
    /// remain; that the root is empty; that every workspace slot contains a
    /// token issued by `allocator`; and that the allocator has enough bounded
    /// reuse capacity to accept all tokens. If preflight fails, the original
    /// builder is returned with the error and all frame tokens remain owned by
    /// the caller's workspace.
    ///
    /// # Safety
    /// The caller must guarantee that this detached root has never been loaded
    /// into CR3 on any CPU and that no external code retains or uses any of its
    /// page-table frame addresses. The builder itself never activates a root,
    /// but it cannot detect activation performed by external unsafe code.
    /// Validate that this detached hierarchy can be consumed and every
    /// page-table frame can be returned to the supplied allocator.
    ///
    /// This is a read-only preflight. It is useful to coordinate a higher-level
    /// lifecycle transition before ownership of the hierarchy is consumed.
    pub fn validate_reclaimable<S: MemoryRegionSource>(
        &mut self,
        allocator: &PhysicalFrameAllocator<'allocator, S>,
    ) -> Result<(), PageTableBuildError> {
        self.validate_empty_workspace()?;

        if allocator.free_storage_remaining() < self.table_frames.len() {
            return Err(PageTableBuildError::FrameReleaseWorkspaceInsufficient);
        }

        for frame in self.table_frames.iter().filter_map(|slot| slot.as_ref()) {
            allocator
                .validate_owned_frame(frame)
                .map_err(PageTableBuildError::FrameAllocator)?;
        }

        Ok(())
    }

    /// Consume an empty detached hierarchy into an explicit frame-reclamation
    /// handle. The caller must guarantee that the root was never loaded into
    /// CR3 and that no CPU or external code retains references to its table
    /// frames.
    ///
    /// # Safety
    /// The caller must guarantee that this detached root has never been loaded
    /// into CR3 on any CPU and that no external code retains or uses any of its
    /// page-table frame addresses. The builder itself never activates a root,
    /// but it cannot detect activation performed by external unsafe code.
    pub unsafe fn into_reclaimable_frames<S: MemoryRegionSource>(
        mut self,
        allocator: &'slots mut PhysicalFrameAllocator<'allocator, S>,
    ) -> Result<ReclaimedPageTableFrames<'slots, 'allocator, S>, (PageTableBuildError, Self)> {
        if let Err(error) = self.validate_reclaimable(allocator) {
            return Err((error, self));
        }

        for active in self.table_frame_active.iter_mut() {
            *active = false;
        }

        Ok(ReclaimedPageTableFrames {
            allocator,
            frames: self.table_frames,
        })
    }
}

/// A fully detached, empty page-table frame workspace ready to be returned to
/// the physical-frame allocator.
///
/// This value can only be created by consuming a `DetachedPageTable` through
/// its unsafe `into_reclaimable_frames` method. Its allocator borrow prevents
/// unrelated allocations while the workspace is being returned. If the handle
/// is dropped without calling `release_all`, the remaining ownership tokens
/// stay in the caller's original workspace slots and are not returned to PMM.
#[must_use = "call release_all to return the owned page-table frames to the allocator"]
pub struct ReclaimedPageTableFrames<'slots, 'allocator, S: MemoryRegionSource> {
    allocator: &'slots mut PhysicalFrameAllocator<'allocator, S>,
    frames: &'slots mut [Option<PhysicalFrame<'allocator>>],
}

impl<'slots, 'allocator, S: MemoryRegionSource> ReclaimedPageTableFrames<'slots, 'allocator, S> {
    /// Number of page-table ownership tokens not yet returned to the allocator.
    pub fn remaining_frames(&self) -> usize {
        self.frames.iter().filter(|slot| slot.is_some()).count()
    }

    /// Return every remaining page-table frame token to the physical allocator.
    ///
    /// On failure, the token that could not be released is restored to its
    /// original workspace slot. Tokens released by earlier iterations remain
    /// released, so this method may be called again after handling the error.
    pub fn release_all(&mut self) -> Result<usize, FrameAllocatorError> {
        let mut released = 0usize;
        for slot in self.frames.iter_mut() {
            let Some(frame) = slot.take() else {
                continue;
            };

            match self.allocator.free_frame(frame) {
                Ok(()) => released += 1,
                Err(error) => {
                    let reason = error.reason();
                    *slot = Some(error.into_frame());
                    return Err(reason);
                }
            }
        }

        Ok(released)
    }
}

fn page_table_index(virtual_address: u64, levels: u8, depth: usize) -> usize {
    let shift = 12 + 9 * (levels as usize - depth - 1);
    ((virtual_address >> shift) & 0x1ff) as usize
}

fn is_canonical(address: u64, linear_address_bits: u8) -> bool {
    if !(48..=57).contains(&linear_address_bits) {
        return false;
    }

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

pub(crate) fn nx_is_enabled() -> bool {
    let maximum_extended_leaf = __cpuid(0x8000_0000).eax;
    if maximum_extended_leaf < 0x8000_0001 {
        return false;
    }
    let features = __cpuid(0x8000_0001);
    if features.edx & (1 << 20) == 0 {
        return false;
    }

    let low: u32;
    let high: u32;
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") 0xc000_0080u32,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }
    let efer = ((high as u64) << 32) | low as u64;
    efer & (1 << 11) != 0
}
