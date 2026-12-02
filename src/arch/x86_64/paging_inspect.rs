//! Read-only inspection of the currently active x86-64 page tables.
//!
//! The inspector never changes CR3 or any page-table entry. It walks the
//! bootloader-provided tables through the HHDM and reports effective mapping
//! information for the current address space.

use core::arch::{asm, x86_64::__cpuid};
use core::ptr::NonNull;

use crate::memory::{PhysicalAddress, VirtualAddress};

use super::direct_map::{DirectMapError, DirectMapView};

const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const USER_ACCESSIBLE: u64 = 1 << 2;
const HUGE_PAGE: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63;
const PAGE_SHIFT: u8 = 12;
const PAGE_INDEX_MASK: u64 = 0x1ff;

/// Errors returned while inspecting the active hardware page tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTableInspectError {
    UnsupportedPhysicalAddressWidth,
    InvalidRootAddress,
    NonCanonicalVirtualAddress,
    InvalidLargePageEntry,
    PhysicalAddressOverflow,
    DirectMap(DirectMapError),
}

impl PageTableInspectError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPhysicalAddressWidth =>
                "CPU reported an unsupported physical-address width",
            Self::InvalidRootAddress =>
                "CR3 does not contain a valid page-table root address",
            Self::NonCanonicalVirtualAddress =>
                "virtual address is not canonical for the active paging mode",
            Self::InvalidLargePageEntry =>
                "a large-page bit appeared at an unsupported page-table level",
            Self::PhysicalAddressOverflow =>
                "translated physical address overflowed",
            Self::DirectMap(error) => error.as_str(),
        }
    }
}

/// Effective permissions observed while walking a hardware mapping.
///
/// These fields describe the hardware state. Unlike the portable mapping
/// request, this report does not reject W+X because it must faithfully report
/// mappings inherited from the bootloader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwarePagePermissions {
    writable: bool,
    executable: bool,
    user_accessible: bool,
}

impl HardwarePagePermissions {
    pub const fn is_writable(self) -> bool {
        self.writable
    }

    pub const fn is_executable(self) -> bool {
        self.executable
    }

    pub const fn is_user_accessible(self) -> bool {
        self.user_accessible
    }
}

/// Result of translating one address through the active hardware page tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageTranslation {
    physical_address: PhysicalAddress,
    page_size_bytes: u64,
    permissions: HardwarePagePermissions,
}

impl PageTranslation {
    pub const fn physical_address(self) -> PhysicalAddress {
        self.physical_address
    }

    pub const fn page_size_bytes(self) -> u64 {
        self.page_size_bytes
    }

    pub const fn permissions(self) -> HardwarePagePermissions {
        self.permissions
    }
}

/// Read-only view of the active x86-64 page-table hierarchy.
///
/// The reference to `DirectMapView` ensures the HHDM offset used to read table
/// pages cannot be accidentally replaced while the inspector is alive.
pub struct PageTableInspector<'a> {
    direct_map: &'a DirectMapView,
    root_physical_address: u64,
    levels: u8,
    linear_address_bits: u8,
    physical_address_bits: u8,
    physical_address_mask: u64,
}

impl<'a> PageTableInspector<'a> {
    /// Attach to the page-table root currently selected by CR3.
    ///
    /// # Safety
    /// Must be called after a successful Limine base-revision-5 handoff while
    /// the bootloader page tables remain active. The caller must ensure that
    /// page-table pages reachable from CR3 are mapped by the supplied HHDM,
    /// and no other CPU or kernel component modifies those tables while the
    /// inspector is used. Under the current Limine contract, the bootloader
    /// page tables reside in BOOTLOADER_RECLAIMABLE memory and that memory
    /// class is HHDM-mapped.
    pub unsafe fn current(
        direct_map: &'a DirectMapView,
    ) -> Result<Self, PageTableInspectError> {
        let cr3: u64;
        let cr4: u64;

        unsafe {
            asm!(
                "mov {value}, cr3",
                value = out(reg) cr3,
                options(nomem, nostack, preserves_flags)
            );
            asm!(
                "mov {value}, cr4",
                value = out(reg) cr4,
                options(nomem, nostack, preserves_flags)
            );
        }

        let levels = if cr4 & (1 << 12) != 0 { 5 } else { 4 };
        let linear_address_bits = if levels == 5 { 57 } else { 48 };
        let physical_address_bits = detect_physical_address_bits();

        if !(32..=52).contains(&physical_address_bits) {
            return Err(PageTableInspectError::UnsupportedPhysicalAddressWidth);
        }

        let physical_address_mask =
            ((1u64 << physical_address_bits) - 1) & !((1u64 << PAGE_SHIFT) - 1);
        let root_physical_address = cr3 & physical_address_mask;

        if root_physical_address == 0
            || root_physical_address % (1u64 << PAGE_SHIFT) != 0
        {
            return Err(PageTableInspectError::InvalidRootAddress);
        }

        // Validate that the root table has an HHDM address. The unsafe
        // constructor contract guarantees that this address is mapped.
        let _root = unsafe {
            direct_map.mapped_page_entries(root_physical_address)
        }
        .map_err(PageTableInspectError::DirectMap)?;

        Ok(Self {
            direct_map,
            root_physical_address,
            levels,
            linear_address_bits,
            physical_address_bits,
            physical_address_mask,
        })
    }

    /// Translate a virtual address using the active page-table hierarchy.
    ///
    /// `Ok(None)` means a non-present entry was encountered. Large 1 GiB and
    /// 2 MiB pages are supported; an unexpected large-page bit is rejected.
    pub fn translate(
        &self,
        virtual_address: VirtualAddress,
    ) -> Result<Option<PageTranslation>, PageTableInspectError> {
        let address = virtual_address.value();

        if !is_canonical(address, self.linear_address_bits) {
            return Err(PageTableInspectError::NonCanonicalVirtualAddress);
        }

        let mut table_physical_address = self.root_physical_address;
        let mut effective_writable = true;
        let mut effective_executable = true;
        let mut effective_user_accessible = true;

        for depth in 0..self.levels {
            let shift = PAGE_SHIFT + 9 * (self.levels - depth - 1);
            let index = ((address >> shift) & PAGE_INDEX_MASK) as usize;

            let entries = self.table_entries(table_physical_address)?;
            let entry = unsafe { entries.as_ptr().add(index).read_volatile() };

            if entry & PRESENT == 0 {
                return Ok(None);
            }

            effective_writable &= entry & WRITABLE != 0;
            effective_executable &= entry & NO_EXECUTE == 0;
            effective_user_accessible &= entry & USER_ACCESSIBLE != 0;

            let is_last_level = depth + 1 == self.levels;

            if !is_last_level && entry & HUGE_PAGE != 0 {
                if shift != 21 && shift != 30 {
                    return Err(PageTableInspectError::InvalidLargePageEntry);
                }

                let page_size_bytes = 1u64 << shift;
                let page_mask = page_size_bytes - 1;
                let physical_base =
                    (entry & self.physical_address_mask) & !page_mask;
                let offset = address & page_mask;
                let physical_address = physical_base
                    .checked_add(offset)
                    .ok_or(PageTableInspectError::PhysicalAddressOverflow)?;

                return Ok(Some(PageTranslation {
                    physical_address: PhysicalAddress::new(physical_address),
                    page_size_bytes,
                    permissions: HardwarePagePermissions {
                        writable: effective_writable,
                        executable: effective_executable,
                        user_accessible: effective_user_accessible,
                    },
                }));
            }

            if is_last_level {
                let physical_base = entry & self.physical_address_mask;
                let offset = address & ((1u64 << PAGE_SHIFT) - 1);
                let physical_address = physical_base
                    .checked_add(offset)
                    .ok_or(PageTableInspectError::PhysicalAddressOverflow)?;

                return Ok(Some(PageTranslation {
                    physical_address: PhysicalAddress::new(physical_address),
                    page_size_bytes: 1u64 << PAGE_SHIFT,
                    permissions: HardwarePagePermissions {
                        writable: effective_writable,
                        executable: effective_executable,
                        user_accessible: effective_user_accessible,
                    },
                }));
            }

            table_physical_address = entry & self.physical_address_mask;
            if table_physical_address == 0 {
                return Err(PageTableInspectError::InvalidRootAddress);
            }
        }

        Ok(None)
    }

    fn table_entries(
        &self,
        physical_address: u64,
    ) -> Result<NonNull<u64>, PageTableInspectError> {
        // SAFETY: `current` requires the active Limine page-table hierarchy to
        // be reachable through HHDM. Each next-level table is a page-table
        // page referenced by a present entry in that hierarchy.
        unsafe {
            self.direct_map.mapped_page_entries(physical_address)
        }
        .map_err(PageTableInspectError::DirectMap)
    }

    pub const fn root_physical_address(&self) -> u64 {
        self.root_physical_address
    }

    pub const fn levels(&self) -> u8 {
        self.levels
    }

    pub const fn linear_address_bits(&self) -> u8 {
        self.linear_address_bits
    }

    pub const fn physical_address_bits(&self) -> u8 {
        self.physical_address_bits
    }
}

fn detect_physical_address_bits() -> u8 {
    let maximum_extended_leaf = unsafe { __cpuid(0x8000_0000) }.eax;
    if maximum_extended_leaf >= 0x8000_0008 {
        (unsafe { __cpuid(0x8000_0008) }.eax & 0xff) as u8
    } else {
        // x86-64's architectural baseline physical-address width.
        36
    }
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
