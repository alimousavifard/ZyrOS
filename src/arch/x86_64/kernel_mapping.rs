// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded shared-kernel mapping operations for detached x86-64 address spaces.
//!
//! A shared kernel mapping means that the same supervisor virtual page maps to
//! the same physical backing frame with the same effective permissions in each
//! participating address space. Each root keeps its own page-table structures
//! in this milestone; intermediate page-table frames are deliberately not
//! aliased between roots.

use crate::memory::{AddressSpaceState, PageMapping, PhysicalFrame};

use super::address_space::{RegisteredAddressSpace, RegisteredAddressSpaceError};
use super::paging_build::DetachedPageTranslation;

const PAGE_BYTES: u64 = 4096;

/// One validated 4 KiB supervisor mapping intended to be present in multiple
/// address spaces at the same virtual and physical addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedKernelMapping {
    mapping: PageMapping,
    levels: u8,
}

/// Errors from validating or applying a shared kernel mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedKernelMappingError {
    UnsupportedPagingLevels,
    UnsupportedPageSize,
    ReadPermissionRequired,
    NonCanonicalVirtualAddress,
    NotKernelHalf,
    AddressSpacesMustBeDistinct,
    PagingConfigurationMismatch,
    AddressSpaceRetired,
    BackingFrameMismatch,
    FirstAddressSpace(RegisteredAddressSpaceError),
    SecondAddressSpace(RegisteredAddressSpaceError),
    SecondAddressSpaceMapFailed(RegisteredAddressSpaceError),
    MappingNotPresent,
    MappingMismatch,
    SecondAddressSpaceUnmapFailed(RegisteredAddressSpaceError),
    RollbackFailed,
}

impl SharedKernelMappingError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPagingLevels => {
                "shared kernel mappings require four- or five-level paging"
            }
            Self::UnsupportedPageSize => {
                "shared kernel mappings currently support 4 KiB pages only"
            }
            Self::ReadPermissionRequired => "shared kernel mappings must be readable",
            Self::NonCanonicalVirtualAddress => "shared kernel mapping address is not canonical",
            Self::NotKernelHalf => {
                "shared kernel mapping must reside in the supervisor kernel half"
            }
            Self::AddressSpacesMustBeDistinct => {
                "shared mapping requires two distinct address spaces"
            }
            Self::PagingConfigurationMismatch => {
                "address spaces use incompatible paging configurations"
            }
            Self::AddressSpaceRetired => {
                "a retired address space cannot receive shared kernel mappings"
            }
            Self::BackingFrameMismatch => {
                "the shared mapping physical address does not match its owned backing frame"
            }
            Self::FirstAddressSpace(error) => error.as_str(),
            Self::SecondAddressSpace(error) => error.as_str(),
            Self::SecondAddressSpaceMapFailed(error) => error.as_str(),
            Self::MappingNotPresent => "shared mapping is missing from one of the address spaces",
            Self::MappingMismatch => {
                "shared mapping does not resolve identically in both address spaces"
            }
            Self::SecondAddressSpaceUnmapFailed(error) => error.as_str(),
            Self::RollbackFailed => {
                "shared mapping transaction could not restore both address spaces"
            }
        }
    }
}

impl SharedKernelMapping {
    /// Validate a 4 KiB mapping in the canonical high half of the selected
    /// x86-64 paging mode. PageMapping already enforces alignment and W^X.
    pub fn new(mapping: PageMapping, levels: u8) -> Result<Self, SharedKernelMappingError> {
        let linear_address_bits = match levels {
            4 => 48,
            5 => 57,
            _ => return Err(SharedKernelMappingError::UnsupportedPagingLevels),
        };

        if mapping.page_size().bytes() != PAGE_BYTES {
            return Err(SharedKernelMappingError::UnsupportedPageSize);
        }
        if !mapping.permissions().is_readable() {
            return Err(SharedKernelMappingError::ReadPermissionRequired);
        }

        let start = mapping.virtual_start().value();
        let end = mapping
            .virtual_end_exclusive()
            .value()
            .checked_sub(1)
            .ok_or(SharedKernelMappingError::NonCanonicalVirtualAddress)?;

        if !is_canonical(start, linear_address_bits) || !is_canonical(end, linear_address_bits) {
            return Err(SharedKernelMappingError::NonCanonicalVirtualAddress);
        }

        let sign_bit = 1u64 << (linear_address_bits - 1);
        if start & sign_bit == 0 || end & sign_bit == 0 {
            return Err(SharedKernelMappingError::NotKernelHalf);
        }

        Ok(Self { mapping, levels })
    }

    pub const fn mapping(&self) -> PageMapping {
        self.mapping
    }

    pub const fn levels(&self) -> u8 {
        self.levels
    }

    /// Install the same kernel mapping into two distinct detached address
    /// spaces. If the second install fails, the first is rolled back.
    ///
    /// The same backing-frame token is borrowed for both mappings. The caller
    /// retains ownership and must keep the frame allocated until the mapping
    /// has been removed from every participating address space.
    pub fn map_into_two<'record_a, 'view_a, 'slots_a, 'record_b, 'view_b, 'slots_b, 'allocator>(
        &self,
        first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'slots_a, 'allocator>,
        second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'slots_b, 'allocator>,
        backing_frame: &PhysicalFrame<'allocator>,
    ) -> Result<(), SharedKernelMappingError> {
        self.validate_pair(first, second)?;
        self.validate_backing_frame(backing_frame)?;

        first
            .map_4k(self.mapping, backing_frame)
            .map_err(SharedKernelMappingError::FirstAddressSpace)?;

        if let Err(error) = second.map_4k(self.mapping, backing_frame) {
            match first.unmap_4k(self.mapping.virtual_start()) {
                Ok(Some(removed)) if self.translation_matches(removed) => {
                    return Err(SharedKernelMappingError::SecondAddressSpaceMapFailed(error));
                }
                _ => return Err(SharedKernelMappingError::RollbackFailed),
            }
        }

        Ok(())
    }

    /// Remove the shared mapping from both spaces as one recoverable operation.
    ///
    /// If the second removal fails, the method attempts to restore the mapping
    /// in both spaces before returning the original failure. It never releases
    /// the backing frame.
    pub fn unmap_from_two<
        'record_a,
        'view_a,
        'slots_a,
        'record_b,
        'view_b,
        'slots_b,
        'allocator,
    >(
        &self,
        first: &mut RegisteredAddressSpace<'record_a, 'view_a, 'slots_a, 'allocator>,
        second: &mut RegisteredAddressSpace<'record_b, 'view_b, 'slots_b, 'allocator>,
        backing_frame: &PhysicalFrame<'allocator>,
    ) -> Result<(), SharedKernelMappingError> {
        self.validate_pair(first, second)?;
        self.validate_backing_frame(backing_frame)?;

        let first_current = first
            .translate(self.mapping.virtual_start())
            .map_err(SharedKernelMappingError::FirstAddressSpace)?
            .ok_or(SharedKernelMappingError::MappingNotPresent)?;
        let second_current = second
            .translate(self.mapping.virtual_start())
            .map_err(SharedKernelMappingError::SecondAddressSpace)?
            .ok_or(SharedKernelMappingError::MappingNotPresent)?;

        if !self.translation_matches(first_current) || !self.translation_matches(second_current) {
            return Err(SharedKernelMappingError::MappingMismatch);
        }

        let first_removed = first
            .unmap_4k(self.mapping.virtual_start())
            .map_err(SharedKernelMappingError::FirstAddressSpace)?
            .ok_or(SharedKernelMappingError::MappingNotPresent)?;

        if !self.translation_matches(first_removed) {
            return Err(SharedKernelMappingError::MappingMismatch);
        }

        let second_failure = match second.unmap_4k(self.mapping.virtual_start()) {
            Ok(Some(removed)) if self.translation_matches(removed) => return Ok(()),
            Ok(Some(_)) => SharedKernelMappingError::MappingMismatch,
            Ok(None) => SharedKernelMappingError::MappingNotPresent,
            Err(error) => SharedKernelMappingError::SecondAddressSpaceUnmapFailed(error),
        };

        let first_restored = ensure_first_present(first, self, backing_frame);
        let second_restored = ensure_second_present(second, self, backing_frame);

        if first_restored && second_restored {
            Err(second_failure)
        } else {
            Err(SharedKernelMappingError::RollbackFailed)
        }
    }

    fn validate_pair<'record_a, 'view_a, 'slots_a, 'record_b, 'view_b, 'slots_b, 'allocator>(
        &self,
        first: &RegisteredAddressSpace<'record_a, 'view_a, 'slots_a, 'allocator>,
        second: &RegisteredAddressSpace<'record_b, 'view_b, 'slots_b, 'allocator>,
    ) -> Result<(), SharedKernelMappingError> {
        if first.id() == second.id() {
            return Err(SharedKernelMappingError::AddressSpacesMustBeDistinct);
        }

        if first.levels() != self.levels
            || second.levels() != self.levels
            || first.physical_address_bits() != second.physical_address_bits()
        {
            return Err(SharedKernelMappingError::PagingConfigurationMismatch);
        }

        let first_info = first
            .info()
            .map_err(SharedKernelMappingError::FirstAddressSpace)?;
        let second_info = second
            .info()
            .map_err(SharedKernelMappingError::SecondAddressSpace)?;

        if first_info.state() == AddressSpaceState::Retired
            || second_info.state() == AddressSpaceState::Retired
        {
            return Err(SharedKernelMappingError::AddressSpaceRetired);
        }

        Ok(())
    }

    fn validate_backing_frame(
        &self,
        backing_frame: &PhysicalFrame<'_>,
    ) -> Result<(), SharedKernelMappingError> {
        if backing_frame.start_address() != self.mapping.physical_start().value() {
            return Err(SharedKernelMappingError::BackingFrameMismatch);
        }
        Ok(())
    }

    fn translation_matches(&self, translation: DetachedPageTranslation) -> bool {
        translation.physical_address().value() == self.mapping.physical_start().value()
            && translation.page_size_bytes() == PAGE_BYTES
            && translation.is_writable() == self.mapping.permissions().is_writable()
            && translation.is_executable() == self.mapping.permissions().is_executable()
            && !translation.is_user_accessible()
    }
}

fn ensure_first_present<'record, 'view, 'slots, 'allocator>(
    space: &mut RegisteredAddressSpace<'record, 'view, 'slots, 'allocator>,
    mapping: &SharedKernelMapping,
    backing_frame: &PhysicalFrame<'allocator>,
) -> bool {
    match space.translate(mapping.mapping.virtual_start()) {
        Ok(Some(translation)) => mapping.translation_matches(translation),
        Ok(None) => space.map_4k(mapping.mapping, backing_frame).is_ok(),
        Err(_) => false,
    }
}

fn ensure_second_present<'record, 'view, 'slots, 'allocator>(
    space: &mut RegisteredAddressSpace<'record, 'view, 'slots, 'allocator>,
    mapping: &SharedKernelMapping,
    backing_frame: &PhysicalFrame<'allocator>,
) -> bool {
    match space.translate(mapping.mapping.virtual_start()) {
        Ok(Some(translation)) => mapping.translation_matches(translation),
        Ok(None) => space.map_4k(mapping.mapping, backing_frame).is_ok(),
        Err(_) => false,
    }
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
