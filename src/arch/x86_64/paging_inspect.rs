// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only inspection of the currently active x86-64 page tables.
//!
//! The inspector never changes CR3 or any page-table entry. It walks the
//! bootloader-provided tables through the HHDM and reports effective mapping
//! information for the current address space.

use core::arch::{asm, x86_64::__cpuid};
use core::ptr::NonNull;

use crate::memory::{PhysicalAddress, VirtualAddress};

use super::direct_map::{DirectMapError, DirectMapView};
use super::pat::decode_leaf_pat_index;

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
    TableInventoryStorageFull,
    PhysicalAliasStorageFull,
    InvalidPhysicalRange,
    InvalidTableFrameAddress,
    ConflictingTableLevel,
    DirectMap(DirectMapError),
}

impl PageTableInspectError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPhysicalAddressWidth => {
                "CPU reported an unsupported physical-address width"
            }
            Self::InvalidRootAddress => "CR3 does not contain a valid page-table root address",
            Self::NonCanonicalVirtualAddress => {
                "virtual address is not canonical for the active paging mode"
            }
            Self::InvalidLargePageEntry => {
                "a large-page bit appeared at an unsupported page-table level"
            }
            Self::PhysicalAddressOverflow => "translated physical address overflowed",
            Self::TableInventoryStorageFull => {
                "caller-provided page-table inventory storage is too small"
            }
            Self::PhysicalAliasStorageFull => {
                "caller-provided physical-alias inventory storage is too small"
            }
            Self::InvalidPhysicalRange => {
                "physical-alias inventory range is empty, unaligned, or overflows"
            }
            Self::InvalidTableFrameAddress => {
                "page-table entry contains an invalid child-table frame address"
            }
            Self::ConflictingTableLevel => {
                "one physical page is referenced as page tables at different levels"
            }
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
    pat_index: u8,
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

    /// Active PAT selector index for this leaf (PWT/PCD/PAT decoded).
    pub const fn pat_index(self) -> u8 {
        self.pat_index
    }
}

/// One physical page used as a table in the currently active paging hierarchy.
///
/// `level` is the architectural level of the table page: four for a PML4 root
/// in four-level paging, five for a PML5 root in five-level paging, and one
/// for a final-level page table. Large-page leaves are not table pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageTableFrameRecord {
    physical_address: u64,
    level: u8,
}

impl PageTableFrameRecord {
    pub const EMPTY: Self = Self {
        physical_address: 0,
        level: 0,
    };

    pub const fn physical_address(self) -> u64 {
        self.physical_address
    }

    pub const fn level(self) -> u8 {
        self.level
    }
}

/// One active leaf mapping whose physical range intersects a caller-supplied
/// physical interval. The record identifies the exact page-table slot that
/// owns the leaf, allowing a later, separately reviewed mutation phase to
/// revalidate the slot before changing it.
///
/// `virtual_base` and `physical_base` are aligned to `page_size_bytes`. For a
/// large-page leaf, the record may cover only part of the requested physical
/// interval; callers must account for the complete leaf range before editing
/// it. `raw_entry` is the exact hardware entry observed during the read-only
/// inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageTableLeafRecord {
    table_physical_address: u64,
    entry_index: usize,
    raw_entry: u64,
    virtual_base: u64,
    physical_base: u64,
    page_size_bytes: u64,
    permissions: HardwarePagePermissions,
    pat_index: u8,
}

impl PageTableLeafRecord {
    /// Construct a synthetic alias record for in-kernel policy contract tests.
    /// This does not represent an observed hardware mapping.
    pub(crate) const fn contract_fixture(
        physical_base: u64,
        page_size_bytes: u64,
        pat_index: u8,
        writable: bool,
        executable: bool,
        user_accessible: bool,
    ) -> Self {
        Self {
            table_physical_address: 0,
            entry_index: 0,
            raw_entry: 0,
            virtual_base: 0,
            physical_base,
            page_size_bytes,
            permissions: HardwarePagePermissions {
                writable,
                executable,
                user_accessible,
            },
            pat_index,
        }
    }

    pub const EMPTY: Self = Self {
        table_physical_address: 0,
        entry_index: 0,
        raw_entry: 0,
        virtual_base: 0,
        physical_base: 0,
        page_size_bytes: 0,
        permissions: HardwarePagePermissions {
            writable: false,
            executable: false,
            user_accessible: false,
        },
        pat_index: 0,
    };

    pub const fn table_physical_address(self) -> u64 {
        self.table_physical_address
    }

    pub const fn entry_index(self) -> usize {
        self.entry_index
    }

    pub const fn raw_entry(self) -> u64 {
        self.raw_entry
    }

    pub const fn virtual_base(self) -> u64 {
        self.virtual_base
    }

    pub const fn physical_base(self) -> u64 {
        self.physical_base
    }

    pub const fn page_size_bytes(self) -> u64 {
        self.page_size_bytes
    }

    pub const fn permissions(self) -> HardwarePagePermissions {
        self.permissions
    }

    /// Active PAT selector index for this leaf (PWT/PCD/PAT decoded).
    pub const fn pat_index(self) -> u8 {
        self.pat_index
    }
}

/// Read-only view of an x86-64 page-table hierarchy reachable through the HHDM.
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
    pub unsafe fn current(direct_map: &'a DirectMapView) -> Result<Self, PageTableInspectError> {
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

        if root_physical_address == 0 || !root_physical_address.is_multiple_of(1u64 << PAGE_SHIFT) {
            return Err(PageTableInspectError::InvalidRootAddress);
        }

        // Validate that the root table has an HHDM address. The unsafe
        // constructor contract guarantees that this address is mapped.
        let _root = unsafe { direct_map.mapped_page_entries(root_physical_address) }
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

    /// Derive a read-only inspector for another page-table root using the
    /// validated HHDM view and paging geometry of this inspector.
    ///
    /// # Safety
    /// The caller must ensure `root_physical_address` identifies a valid root,
    /// every present non-leaf entry references a page-table frame mapped by the
    /// same HHDM, and no CPU or other component mutates the hierarchy while the
    /// returned inspector is used. This is suitable for a retained detached
    /// hierarchy after a test-only CR3 rollback has resumed on its original root.
    #[cfg(feature = "qemu-cr3-rollback-test")]
    pub unsafe fn for_root(
        &self,
        root_physical_address: u64,
    ) -> Result<Self, PageTableInspectError> {
        if root_physical_address == 0 || root_physical_address & !self.physical_address_mask != 0 {
            return Err(PageTableInspectError::InvalidRootAddress);
        }

        // SAFETY: the caller guarantees that this root and its descendants
        // are HHDM-mapped for the duration of the inspection.
        let _root = unsafe { self.direct_map.mapped_page_entries(root_physical_address) }
            .map_err(PageTableInspectError::DirectMap)?;

        Ok(Self {
            direct_map: self.direct_map,
            root_physical_address,
            levels: self.levels,
            linear_address_bits: self.linear_address_bits,
            physical_address_bits: self.physical_address_bits,
            physical_address_mask: self.physical_address_mask,
        })
    }

    /// Translate a virtual address using this inspector's page-table root.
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
                let physical_base = (entry & self.physical_address_mask) & !page_mask;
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
                    pat_index: decode_leaf_pat_index(entry, true),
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
                    pat_index: decode_leaf_pat_index(entry, false),
                }));
            }

            table_physical_address = entry & self.physical_address_mask;
            if table_physical_address == 0 {
                return Err(PageTableInspectError::InvalidRootAddress);
            }
        }

        Ok(None)
    }

    fn table_entries(&self, physical_address: u64) -> Result<NonNull<u64>, PageTableInspectError> {
        // SAFETY: `current` requires the active Limine page-table hierarchy to
        // be reachable through HHDM. Each next-level table is a page-table
        // page referenced by a present entry in that hierarchy.
        unsafe { self.direct_map.mapped_page_entries(physical_address) }
            .map_err(PageTableInspectError::DirectMap)
    }

    /// Inventory every distinct table page reachable from this inspector's root.
    ///
    /// The caller supplies all record storage. The first record is always the
    /// root table; subsequent records are discovered breadth-first. Large-page
    /// leaves are recorded as mappings, not as child table pages. Duplicate
    /// references to the same table at the same level are deduplicated. A page
    /// referenced at two different levels is rejected as a malformed hierarchy.
    ///
    /// This is a read-only walk: it does not modify CR3, page-table entries, or
    /// TLB state. If the workspace is too small, the returned error is explicit
    /// and the prefix already written to `storage` must not be treated as complete.
    pub fn inventory_table_frames(
        &self,
        storage: &mut [PageTableFrameRecord],
    ) -> Result<usize, PageTableInspectError> {
        if storage.is_empty() {
            return Err(PageTableInspectError::TableInventoryStorageFull);
        }

        storage[0] = PageTableFrameRecord {
            physical_address: self.root_physical_address,
            level: self.levels,
        };
        let mut count = 1usize;
        let mut cursor = 0usize;

        while cursor < count {
            let current = storage[cursor];
            let entries = self.table_entries(current.physical_address)?;

            for entry_index in 0..512usize {
                let entry = unsafe { entries.as_ptr().add(entry_index).read_volatile() };
                if entry & PRESENT == 0 || current.level == 1 {
                    continue;
                }

                if entry & HUGE_PAGE != 0 {
                    if current.level == 2 || current.level == 3 {
                        // A 2 MiB or 1 GiB leaf terminates this branch.
                        continue;
                    }
                    return Err(PageTableInspectError::InvalidLargePageEntry);
                }

                let child_address = entry & self.physical_address_mask;
                if child_address == 0 || child_address & ((1u64 << PAGE_SHIFT) - 1) != 0 {
                    return Err(PageTableInspectError::InvalidTableFrameAddress);
                }
                let child_level = current.level - 1;

                let mut already_recorded = false;
                for existing in storage[..count].iter() {
                    if existing.physical_address == child_address {
                        if existing.level != child_level {
                            return Err(PageTableInspectError::ConflictingTableLevel);
                        }
                        already_recorded = true;
                        break;
                    }
                }

                if already_recorded {
                    continue;
                }
                if count >= storage.len() {
                    return Err(PageTableInspectError::TableInventoryStorageFull);
                }

                storage[count] = PageTableFrameRecord {
                    physical_address: child_address,
                    level: child_level,
                };
                count += 1;
            }

            cursor += 1;
        }

        Ok(count)
    }

    /// Collect every active leaf mapping whose physical extent overlaps the
    /// requested page-aligned physical range. Unlike `translate`, this walks
    /// the complete active hierarchy, so aliases outside the HHDM can be
    /// discovered before a physical page's permissions are changed.
    ///
    /// The caller owns the fixed-capacity output storage. If it is too small,
    /// the method returns `PhysicalAliasStorageFull`; the written prefix must
    /// not be treated as a complete alias inventory.
    ///
    /// This operation is read-only: it does not write page tables, change CR3,
    /// or invalidate translations. Shared lower-level tables are visited once
    /// for every virtual path because each path represents a distinct alias.
    /// Callers should first run `inventory_table_frames` so conflicting table
    /// levels and an undersized table-frame workspace are rejected separately.
    pub fn collect_physical_aliases(
        &self,
        physical_start: u64,
        byte_length: u64,
        storage: &mut [PageTableLeafRecord],
    ) -> Result<usize, PageTableInspectError> {
        const PAGE_BYTES: u64 = 1 << PAGE_SHIFT;

        if physical_start == 0
            || !physical_start.is_multiple_of(PAGE_BYTES)
            || byte_length == 0
            || !byte_length.is_multiple_of(PAGE_BYTES)
        {
            return Err(PageTableInspectError::InvalidPhysicalRange);
        }
        let physical_end = physical_start
            .checked_add(byte_length)
            .ok_or(PageTableInspectError::InvalidPhysicalRange)?;

        let mut count = 0usize;
        self.collect_physical_aliases_from_table(
            self.root_physical_address,
            self.levels,
            0,
            true,
            true,
            true,
            physical_start,
            physical_end,
            storage,
            &mut count,
        )?;
        Ok(count)
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_physical_aliases_from_table(
        &self,
        table_physical_address: u64,
        level: u8,
        virtual_prefix: u64,
        parent_writable: bool,
        parent_executable: bool,
        parent_user_accessible: bool,
        physical_start: u64,
        physical_end: u64,
        storage: &mut [PageTableLeafRecord],
        count: &mut usize,
    ) -> Result<(), PageTableInspectError> {
        if level == 0 {
            return Err(PageTableInspectError::InvalidTableFrameAddress);
        }

        let entries = self.table_entries(table_physical_address)?;
        let shift = PAGE_SHIFT + 9 * (level - 1);
        let leaf_size_bytes = 1u64 << shift;

        for entry_index in 0..512usize {
            let entry = unsafe { entries.as_ptr().add(entry_index).read_volatile() };
            if entry & PRESENT == 0 {
                continue;
            }

            let effective_writable = parent_writable && entry & WRITABLE != 0;
            let effective_executable = parent_executable && entry & NO_EXECUTE == 0;
            let effective_user_accessible = parent_user_accessible && entry & USER_ACCESSIBLE != 0;
            let entry_virtual_prefix = virtual_prefix | ((entry_index as u64) << shift);
            let huge_page = entry & HUGE_PAGE != 0;

            // At level one, bit 7 is the PAT selector rather than PS.
            if level > 1 && huge_page && level != 2 && level != 3 {
                return Err(PageTableInspectError::InvalidLargePageEntry);
            }

            if level == 1 || huge_page {
                let physical_base = (entry & self.physical_address_mask) & !(leaf_size_bytes - 1);
                let mapped_physical_end = physical_base
                    .checked_add(leaf_size_bytes)
                    .ok_or(PageTableInspectError::PhysicalAddressOverflow)?;

                if physical_base < physical_end && physical_start < mapped_physical_end {
                    if *count >= storage.len() {
                        return Err(PageTableInspectError::PhysicalAliasStorageFull);
                    }

                    storage[*count] = PageTableLeafRecord {
                        table_physical_address,
                        entry_index,
                        raw_entry: entry,
                        virtual_base: canonicalize_virtual_address(
                            entry_virtual_prefix,
                            self.linear_address_bits,
                        ),
                        physical_base,
                        page_size_bytes: leaf_size_bytes,
                        permissions: HardwarePagePermissions {
                            writable: effective_writable,
                            executable: effective_executable,
                            user_accessible: effective_user_accessible,
                        },
                        pat_index: decode_leaf_pat_index(entry, level > 1 && huge_page),
                    };
                    *count += 1;
                }
                continue;
            }

            let child_table_physical_address = entry & self.physical_address_mask;
            if child_table_physical_address == 0
                || child_table_physical_address & ((1u64 << PAGE_SHIFT) - 1) != 0
            {
                return Err(PageTableInspectError::InvalidTableFrameAddress);
            }

            self.collect_physical_aliases_from_table(
                child_table_physical_address,
                level - 1,
                entry_virtual_prefix,
                effective_writable,
                effective_executable,
                effective_user_accessible,
                physical_start,
                physical_end,
                storage,
                count,
            )?;
        }

        Ok(())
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

fn canonicalize_virtual_address(address: u64, linear_address_bits: u8) -> u64 {
    let lower_mask = (1u64 << linear_address_bits) - 1;
    let sign_bit = 1u64 << (linear_address_bits - 1);
    if address & sign_bit != 0 {
        address | !lower_mask
    } else {
        address & lower_mask
    }
}

fn detect_physical_address_bits() -> u8 {
    let maximum_extended_leaf = __cpuid(0x8000_0000).eax;
    if maximum_extended_leaf >= 0x8000_0008 {
        (__cpuid(0x8000_0008).eax & 0xff) as u8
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
