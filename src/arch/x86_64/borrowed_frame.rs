// SPDX-License-Identifier: MIT OR Apache-2.0
//! Non-owning references to physical pages already mapped by the active address space.
//!
//! A borrowed frame is proof that one 4 KiB physical page is reachable through
//! a validated active x86-64 mapping. It does not allocate, own, pin, or free
//! the physical memory. The caller must keep the source mapping and backing
//! memory valid until every detached mapping using this proof has been removed.

use core::marker::PhantomData;

use crate::memory::{PhysicalAddress, VirtualAddress};

use super::paging_inspect::{HardwarePagePermissions, PageTableInspectError, PageTableInspector};

const PAGE_BYTES: u64 = 4096;

/// Errors returned while deriving a borrowed physical-page proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorrowedPhysicalFrameError {
    ActivePageTable(PageTableInspectError),
    SourceNotMapped,
    SourceMappingMustBeSupervisorOnly,
    UnsupportedSourcePageSize,
    InvalidPhysicalAddress,
    PhysicalAddressOutOfRange,
    PhysicalAddressOverflow,
}

impl BorrowedPhysicalFrameError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ActivePageTable(error) => error.as_str(),
            Self::SourceNotMapped => {
                "the source virtual page is not mapped in the active address space"
            }
            Self::SourceMappingMustBeSupervisorOnly => {
                "borrowed kernel pages must be supervisor-only"
            }
            Self::UnsupportedSourcePageSize => {
                "the active source mapping cannot cover a complete 4 KiB page"
            }
            Self::InvalidPhysicalAddress => {
                "the borrowed physical page is zero or not 4 KiB aligned"
            }
            Self::PhysicalAddressOutOfRange => {
                "the borrowed physical page exceeds the active CPU physical-address width"
            }
            Self::PhysicalAddressOverflow => "the borrowed physical page range overflows",
        }
    }
}

/// A non-owning proof for one physical 4 KiB page observed through the active
/// page-table inspector.
///
/// The proof is tied to the inspector borrow, but it does not pin the physical
/// page or prevent external page-table mutation. The current kernel must keep
/// the active source mapping stable while the proof is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorrowedPhysicalFrame<'source> {
    source_virtual_page: VirtualAddress,
    physical_start: PhysicalAddress,
    source_permissions: HardwarePagePermissions,
    _source: PhantomData<&'source ()>,
}

impl<'source> BorrowedPhysicalFrame<'source> {
    /// Derive a proof for the 4 KiB page containing `source_virtual_address`.
    ///
    /// The source must already be mapped in the active address space and must
    /// be supervisor-only. Large active mappings are accepted because any
    /// aligned 4 KiB sub-page can be represented by a 4 KiB leaf in a detached
    /// candidate.
    pub fn from_active_mapping<'inspector>(
        inspector: &'source PageTableInspector<'inspector>,
        source_virtual_address: VirtualAddress,
    ) -> Result<Self, BorrowedPhysicalFrameError> {
        let source_page = VirtualAddress::new(source_virtual_address.value() & !(PAGE_BYTES - 1));

        let translation = inspector
            .translate(source_page)
            .map_err(BorrowedPhysicalFrameError::ActivePageTable)?
            .ok_or(BorrowedPhysicalFrameError::SourceNotMapped)?;

        if translation.page_size_bytes() < PAGE_BYTES
            || translation.page_size_bytes() % PAGE_BYTES != 0
        {
            return Err(BorrowedPhysicalFrameError::UnsupportedSourcePageSize);
        }

        let source_permissions = translation.permissions();
        if source_permissions.is_user_accessible() {
            return Err(BorrowedPhysicalFrameError::SourceMappingMustBeSupervisorOnly);
        }

        // The input virtual address was rounded down to 4 KiB, so even when
        // the active mapping is a 2 MiB or 1 GiB leaf this translation is
        // aligned to the corresponding 4 KiB physical sub-page.
        let physical_start = translation.physical_address().value();
        if physical_start == 0 || physical_start % PAGE_BYTES != 0 {
            return Err(BorrowedPhysicalFrameError::InvalidPhysicalAddress);
        }

        let physical_limit = 1u64 << inspector.physical_address_bits();
        let physical_end = physical_start
            .checked_add(PAGE_BYTES)
            .ok_or(BorrowedPhysicalFrameError::PhysicalAddressOverflow)?;

        if physical_end > physical_limit {
            return Err(BorrowedPhysicalFrameError::PhysicalAddressOutOfRange);
        }

        Ok(Self {
            source_virtual_page: source_page,
            physical_start: PhysicalAddress::new(physical_start),
            source_permissions,
            _source: PhantomData,
        })
    }

    pub const fn source_virtual_page(self) -> VirtualAddress {
        self.source_virtual_page
    }

    pub const fn physical_start(self) -> PhysicalAddress {
        self.physical_start
    }

    pub const fn source_permissions(self) -> HardwarePagePermissions {
        self.source_permissions
    }
}
