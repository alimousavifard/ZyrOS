//! Construction, walking, and validation of one detached x86-64 page-table mapping.
//!
//! This module writes real x86-64 paging entries into allocator-owned frames,
//! but deliberately does not load the new root into CR3. The active Limine
//! address space therefore remains untouched in this milestone.

use core::arch::{asm, x86_64::__cpuid};

use crate::memory::{
    PageMapping, PhysicalAddress, PhysicalFrame, VirtualAddress,
};

use super::direct_map::{DirectMapError, DirectMapView};

const PAGE_BYTES: u64 = 4096;
const ENTRY_COUNT: usize = 512;
const ENTRY_BYTES: usize = core::mem::size_of::<u64>();

const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const USER_ACCESSIBLE: u64 = 1 << 2;
const NO_EXECUTE: u64 = 1 << 63;
const HUGE_PAGE: u64 = 1 << 7;

/// Errors returned by the detached page-table builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTableBuildError {
    UnsupportedPagingLevels,
    UnsupportedPhysicalAddressWidth,
    InvalidWorkspaceLength,
    MissingTableFrame,
    InvalidTableFrame,
    DuplicateTableFrame,
    UnsupportedFrameSize,
    UnsupportedPageSize,
    NonCanonicalVirtualAddress,
    PhysicalAddressOutOfRange,
    PhysicalAddressOverflow,
    BackingFrameMismatch,
    ReadPermissionRequired,
    NoExecuteUnavailable,
    MappingAlreadyCreated,
    EntryAlreadyOccupied,
    InvalidConstructedEntry,
    DirectMap(DirectMapError),
}

impl PageTableBuildError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPagingLevels => "only four-level and five-level paging are supported",
            Self::UnsupportedPhysicalAddressWidth => "CPU physical-address width is unsupported",
            Self::InvalidWorkspaceLength => "table-frame workspace must contain one frame per paging level",
            Self::MissingTableFrame => "page-table workspace contains a missing frame",
            Self::InvalidTableFrame => "page-table frame is zero, misaligned, or outside the physical-address width",
            Self::DuplicateTableFrame => "page-table workspace contains duplicate physical frames",
            Self::UnsupportedFrameSize => "x86-64 page-table pages require 4 KiB physical frames",
            Self::UnsupportedPageSize => "this milestone constructs 4 KiB mappings only",
            Self::NonCanonicalVirtualAddress => "mapping virtual address is not canonical",
            Self::PhysicalAddressOutOfRange => "mapping physical address exceeds the CPU address width",
            Self::PhysicalAddressOverflow => "translated physical address overflows",
            Self::BackingFrameMismatch => "mapping physical address does not match its owned backing frame",
            Self::ReadPermissionRequired => "x86-64 ordinary page mappings cannot express write-only or execute-only access",
            Self::NoExecuteUnavailable => "NX is not supported and enabled by the active processor state",
            Self::MappingAlreadyCreated => "this detached page-table workspace already contains a mapping",
            Self::EntryAlreadyOccupied => "a page-table entry was unexpectedly occupied",
            Self::InvalidConstructedEntry => "constructed page-table entry failed validation",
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
}

/// Owns a small detached hierarchy of page-table frames.
///
/// The table-frame tokens remain borrowed for the lifetime of this object.
/// The hierarchy is not active: this type never writes CR3 or invalidates TLBs.
pub struct DetachedPageTable<'view, 'slots, 'allocator> {
    direct_map: &'view DirectMapView,
    table_frames: &'slots mut [Option<PhysicalFrame<'allocator>>],
    levels: u8,
    linear_address_bits: u8,
    physical_address_bits: u8,
    physical_address_mask: u64,
    mapped: bool,
}

impl<'view, 'slots, 'allocator> DetachedPageTable<'view, 'slots, 'allocator> {
    /// Prepare a new empty hierarchy using allocator-issued 4 KiB frames.
    ///
    /// # Safety
    /// Every token in `table_frames` must come from the same live physical
    /// frame allocator and validated memory map used to construct `direct_map`.
    /// The frames must be mapped by that view's active HHDM for the duration
    /// of this object. The caller must retain exclusive ownership of the
    /// supplied tokens and must not release or alias their frames.
    pub unsafe fn new(
        direct_map: &'view DirectMapView,
        table_frames: &'slots mut [Option<PhysicalFrame<'allocator>>],
        levels: u8,
        physical_address_bits: u8,
    ) -> Result<Self, PageTableBuildError> {
        if levels != 4 && levels != 5 {
            return Err(PageTableBuildError::UnsupportedPagingLevels);
        }
        if table_frames.len() != levels as usize {
            return Err(PageTableBuildError::InvalidWorkspaceLength);
        }
        if direct_map.frame_size().bytes() != PAGE_BYTES {
            return Err(PageTableBuildError::UnsupportedFrameSize);
        }
        if !(32..=52).contains(&physical_address_bits) {
            return Err(PageTableBuildError::UnsupportedPhysicalAddressWidth);
        }

        let physical_address_mask =
            ((1u64 << physical_address_bits) - 1) & !(PAGE_BYTES - 1);

        for index in 0..table_frames.len() {
            let address = table_frames[index]
                .as_ref()
                .ok_or(PageTableBuildError::MissingTableFrame)?
                .start_address();

            if address == 0
                || address % PAGE_BYTES != 0
                || address & !physical_address_mask != 0
            {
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
            let mut window = unsafe { direct_map.view_frame(frame) }
                .map_err(PageTableBuildError::DirectMap)?;

            if window.len() != PAGE_BYTES as usize
                || window.len() / ENTRY_BYTES != ENTRY_COUNT
            {
                return Err(PageTableBuildError::UnsupportedFrameSize);
            }

            for entry_index in 0..ENTRY_COUNT {
                window
                    .write_u64(entry_index * ENTRY_BYTES, 0)
                    .map_err(PageTableBuildError::DirectMap)?;
            }
        }

        Ok(Self {
            direct_map,
            table_frames,
            levels,
            linear_address_bits: if levels == 5 { 57 } else { 48 },
            physical_address_bits,
            physical_address_mask,
            mapped: false,
        })
    }

    /// Install one 4 KiB leaf mapping in this detached hierarchy.
    ///
    /// The backing token is borrowed and is not consumed or implicitly freed.
    /// The caller must keep it allocated for as long as the mapping may later
    /// be activated or otherwise relied upon.
    pub fn map_4k(
        &mut self,
        mapping: PageMapping,
        backing_frame: &PhysicalFrame<'allocator>,
    ) -> Result<(), PageTableBuildError> {
        if self.mapped {
            return Err(PageTableBuildError::MappingAlreadyCreated);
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
        if physical_address != backing_frame.start_address()
            || physical_address == 0
            || physical_address % PAGE_BYTES != 0
        {
            return Err(PageTableBuildError::BackingFrameMismatch);
        }
        if physical_address & !self.physical_address_mask != 0 {
            return Err(PageTableBuildError::PhysicalAddressOutOfRange);
        }

        let executable = mapping.permissions().is_executable();
        if !executable && !nx_is_enabled() {
            return Err(PageTableBuildError::NoExecuteUnavailable);
        }

        let mut indices = [0usize; 5];
        let mut parent_offsets = [0usize; 5];
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(virtual_address, self.levels, depth);
            parent_offsets[depth] = indices[depth] * ENTRY_BYTES;
        }

        // Preflight the complete path before writing anything. The detached
        // hierarchy is intentionally single-mapping in this milestone, so
        // every parent and the leaf must still be empty.
        for depth in 0..(self.levels as usize - 1) {
            let frame = self.table_frames[depth]
                .as_mut()
                .ok_or(PageTableBuildError::MissingTableFrame)?;
            let window = unsafe { self.direct_map.view_frame(frame) }
                .map_err(PageTableBuildError::DirectMap)?;
            if window
                .read_u64(parent_offsets[depth])
                .map_err(PageTableBuildError::DirectMap)?
                != 0
            {
                return Err(PageTableBuildError::EntryAlreadyOccupied);
            }
        }

        let leaf_depth = self.levels as usize - 1;
        let existing_leaf = {
            let leaf_frame = self.table_frames[leaf_depth]
                .as_mut()
                .ok_or(PageTableBuildError::MissingTableFrame)?;
            let leaf_window = unsafe { self.direct_map.view_frame(leaf_frame) }
                .map_err(PageTableBuildError::DirectMap)?;
            leaf_window
                .read_u64(parent_offsets[leaf_depth])
                .map_err(PageTableBuildError::DirectMap)?
        };
        if existing_leaf != 0 {
            return Err(PageTableBuildError::EntryAlreadyOccupied);
        }

        // Populate each non-leaf entry with the next allocator-owned table.
        // Parent entries are supervisor-only and writable; the leaf controls
        // the final page's write and execute permissions.
        for depth in 0..leaf_depth {
            let next_address = self.table_frames[depth + 1]
                .as_ref()
                .ok_or(PageTableBuildError::MissingTableFrame)?
                .start_address();
            let entry_value = next_address | PRESENT | WRITABLE;
            let frame = self.table_frames[depth]
                .as_mut()
                .ok_or(PageTableBuildError::MissingTableFrame)?;
            let mut window = unsafe { self.direct_map.view_frame(frame) }
                .map_err(PageTableBuildError::DirectMap)?;
            window
                .write_u64(parent_offsets[depth], entry_value)
                .map_err(PageTableBuildError::DirectMap)?;
        }

        let leaf_flags = PRESENT
            | (if mapping.permissions().is_writable() { WRITABLE } else { 0 })
            | (if executable { 0 } else { NO_EXECUTE });
        let leaf_frame = self.table_frames[leaf_depth]
            .as_mut()
            .ok_or(PageTableBuildError::MissingTableFrame)?;
        let mut leaf_window = unsafe { self.direct_map.view_frame(leaf_frame) }
            .map_err(PageTableBuildError::DirectMap)?;
        leaf_window
            .write_u64(parent_offsets[leaf_depth], physical_address | leaf_flags)
            .map_err(PageTableBuildError::DirectMap)?;

        self.mapped = true;
        Ok(())
    }

    /// Walk the detached hierarchy as a hardware page walker would.
    ///
    /// The walk reads only the allocator-owned table frames through the
    /// existing HHDM. It does not activate the root or dereference the
    /// resulting virtual address.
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

        for depth in 0..self.levels as usize {
            let index = page_table_index(address, self.levels, depth);
            let entry = {
                let frame = self.table_frames[depth]
                    .as_mut()
                    .ok_or(PageTableBuildError::MissingTableFrame)?;
                let window = unsafe { self.direct_map.view_frame(frame) }
                    .map_err(PageTableBuildError::DirectMap)?;
                window
                    .read_u64(index * ENTRY_BYTES)
                    .map_err(PageTableBuildError::DirectMap)?
            };

            if entry & PRESENT == 0 {
                return Ok(None);
            }

            effective_writable &= entry & WRITABLE != 0;
            effective_executable &= entry & NO_EXECUTE == 0;
            effective_user_accessible &= entry & USER_ACCESSIBLE != 0;

            let is_leaf = depth + 1 == self.levels as usize;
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
                }));
            }

            if entry & HUGE_PAGE != 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            let expected_next = self.table_frames[depth + 1]
                .as_ref()
                .ok_or(PageTableBuildError::MissingTableFrame)?
                .start_address();
            if entry != (expected_next | PRESENT | WRITABLE) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
        }

        Ok(None)
    }

    /// Verify one mapping by walking the detached hierarchy and comparing the
    /// resulting physical address and effective permissions with its request.
    pub fn verify_mapping(
        &mut self,
        mapping: PageMapping,
        backing_frame: &PhysicalFrame<'allocator>,
    ) -> Result<(), PageTableBuildError> {
        if !self.mapped {
            return Err(PageTableBuildError::InvalidConstructedEntry);
        }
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

    pub fn root_physical_address(&self) -> u64 {
        self.table_frames[0]
            .as_ref()
            .map(|frame| frame.start_address())
            .unwrap_or(0)
    }

    pub const fn levels(&self) -> u8 {
        self.levels
    }

    pub const fn physical_address_bits(&self) -> u8 {
        self.physical_address_bits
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
    let expected_upper = if address & sign_bit == 0 { 0 } else { upper_mask };
    address & upper_mask == expected_upper
}

fn nx_is_enabled() -> bool {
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
