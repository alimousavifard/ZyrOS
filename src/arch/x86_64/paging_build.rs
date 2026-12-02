//! Construction, walking, and validation of a detached x86-64 page-table hierarchy.
//!
//! This module writes real x86-64 paging entries into allocator-owned frames,
//! but deliberately does not load the new root into CR3. The active Limine
//! address space therefore remains untouched in this milestone.

use core::arch::{asm, x86_64::__cpuid};

use crate::memory::{PageMapping, PhysicalAddress, PhysicalFrame, VirtualAddress};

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
    TableWorkspaceExhausted,
    MappingCountOverflow,
    EntryAlreadyOccupied,
    InvalidConstructedEntry,
    DirectMap(DirectMapError),
}

impl PageTableBuildError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPagingLevels => "only four-level and five-level paging are supported",
            Self::UnsupportedPhysicalAddressWidth => "CPU physical-address width is unsupported",
            Self::InvalidWorkspaceLength => "table-frame workspace must contain at least one frame per paging level",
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
            Self::TableWorkspaceExhausted => "bounded page-table frame workspace is exhausted",
            Self::MappingCountOverflow => "detached page-table mapping count overflows",
            Self::EntryAlreadyOccupied => "the requested virtual page is already mapped",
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

/// Owns a bounded, detached hierarchy of x86-64 page-table frames.
///
/// The caller supplies all table-frame ownership tokens up front. The first
/// frame is the root; remaining frames form a bounded pool used as additional
/// branches are needed. Existing intermediate tables are shared by mappings
/// whose virtual addresses fall within the same page-table branches.
///
/// The hierarchy is not active: this type never writes CR3 or invalidates TLBs.
pub struct DetachedPageTable<'view, 'slots, 'allocator> {
    direct_map: &'view DirectMapView,
    table_frames: &'slots mut [Option<PhysicalFrame<'allocator>>],
    levels: u8,
    linear_address_bits: u8,
    physical_address_bits: u8,
    physical_address_mask: u64,
    used_table_frames: usize,
    mapping_count: usize,
}

impl<'view, 'slots, 'allocator> DetachedPageTable<'view, 'slots, 'allocator> {
    /// Prepare an empty hierarchy using a caller-provided pool of allocator-issued frames.
    ///
    /// At least one frame per paging level is required to create the first
    /// 4 KiB mapping. Additional frames allow mappings in other page-table
    /// branches. All supplied frames are validated and cleared during setup.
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
        if table_frames.len() < levels as usize {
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
            used_table_frames: 1,
            mapping_count: 0,
        })
    }

    /// Install one 4 KiB leaf mapping in this detached hierarchy.
    ///
    /// Existing intermediate tables are reused. Missing branches consume
    /// frames from the caller-provided bounded workspace. The backing token is
    /// borrowed and is not consumed or implicitly freed; the caller must keep
    /// it allocated for as long as the mapping may later be activated or used.
    pub fn map_4k(
        &mut self,
        mapping: PageMapping,
        backing_frame: &PhysicalFrame<'allocator>,
    ) -> Result<(), PageTableBuildError> {
        if self.mapping_count == usize::MAX {
            return Err(PageTableBuildError::MappingCountOverflow);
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
        for depth in 0..self.levels as usize {
            indices[depth] = page_table_index(virtual_address, self.levels, depth);
        }

        let leaf_depth = self.levels as usize - 1;
        let mut path_frames = [usize::MAX; 5];
        path_frames[0] = 0;
        let mut current_frame_index = 0usize;
        let mut missing_parent_depth = None;

        // Inspect the existing branch. Every present non-leaf entry must
        // point to one of this hierarchy's already-used table frames.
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
            let expected_entry = child_physical_address | PRESENT | WRITABLE;
            if entry != expected_entry {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }

            path_frames[depth + 1] = child_frame_index;
            current_frame_index = child_frame_index;
        }

        let (leaf_frame_index, additional_frames, missing_depth) =
            if let Some(depth) = missing_parent_depth {
                let required = leaf_depth - depth;
                let new_used_count = self
                    .used_table_frames
                    .checked_add(required)
                    .ok_or(PageTableBuildError::TableWorkspaceExhausted)?;
                if new_used_count > self.table_frames.len() {
                    return Err(PageTableBuildError::TableWorkspaceExhausted);
                }
                (new_used_count - 1, required, Some(depth))
            } else {
                (path_frames[leaf_depth], 0, None)
            };

        let existing_leaf = self.read_entry(leaf_frame_index, indices[leaf_depth])?;
        if existing_leaf != 0 {
            return if existing_leaf & PRESENT != 0 {
                Err(PageTableBuildError::EntryAlreadyOccupied)
            } else {
                Err(PageTableBuildError::InvalidConstructedEntry)
            };
        }

        let first_new_frame = self.used_table_frames;
        if additional_frames > 0 {
            // Reserve the frames before the first write. If a direct-map access
            // unexpectedly fails during commit, the partially written frames
            // remain unavailable and can never be mistaken for empty tables.
            self.used_table_frames += additional_frames;
        }

        let leaf_flags = PRESENT
            | (if mapping.permissions().is_writable() { WRITABLE } else { 0 })
            | (if executable { 0 } else { NO_EXECUTE });

        // Build the new branch from the leaf upward. The first link into the
        // existing hierarchy is written last, so an incomplete branch is
        // never reachable from the root.
        self.write_entry(
            leaf_frame_index,
            indices[leaf_depth],
            physical_address | leaf_flags,
        )?;

        if let Some(depth) = missing_depth {
            for child_offset in (1..additional_frames).rev() {
                let parent_frame_index = first_new_frame + child_offset - 1;
                let child_frame_index = first_new_frame + child_offset;
                let parent_depth = depth + child_offset;
                let child_address = self.table_frame_address(child_frame_index)?;
                self.write_entry(
                    parent_frame_index,
                    indices[parent_depth],
                    child_address | PRESENT | WRITABLE,
                )?;
            }

            let first_child_address = self.table_frame_address(first_new_frame)?;
            self.write_entry(
                path_frames[depth],
                indices[depth],
                first_child_address | PRESENT | WRITABLE,
            )?;
        }

        self.mapping_count += 1;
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
        let mut current_frame_index = 0usize;

        for depth in 0..self.levels as usize {
            let index = page_table_index(address, self.levels, depth);
            let entry = self.read_entry(current_frame_index, index)?;

            if entry == 0 {
                return Ok(None);
            }
            if entry & PRESENT == 0 {
                return Err(PageTableBuildError::InvalidConstructedEntry);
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

            let child_physical_address = entry & self.physical_address_mask;
            let child_frame_index = self
                .find_used_table_frame(child_physical_address)
                .ok_or(PageTableBuildError::InvalidConstructedEntry)?;
            if entry != (child_physical_address | PRESENT | WRITABLE) {
                return Err(PageTableBuildError::InvalidConstructedEntry);
            }
            current_frame_index = child_frame_index;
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
        let window = unsafe { self.direct_map.view_frame(frame) }
            .map_err(PageTableBuildError::DirectMap)?;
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
        let mut window = unsafe { self.direct_map.view_frame(frame) }
            .map_err(PageTableBuildError::DirectMap)?;
        window
            .write_u64(entry_index * ENTRY_BYTES, value)
            .map_err(PageTableBuildError::DirectMap)
    }

    fn find_used_table_frame(&self, physical_address: u64) -> Option<usize> {
        self.table_frames[..self.used_table_frames]
            .iter()
            .position(|slot| {
                slot.as_ref()
                    .map(|frame| frame.start_address() == physical_address)
                    .unwrap_or(false)
            })
    }

    fn table_frame_address(
        &self,
        frame_index: usize,
    ) -> Result<u64, PageTableBuildError> {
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

    pub const fn physical_address_bits(&self) -> u8 {
        self.physical_address_bits
    }

    pub const fn mapping_count(&self) -> usize {
        self.mapping_count
    }

    pub const fn used_table_frames(&self) -> usize {
        self.used_table_frames
    }

    pub const fn table_frame_capacity(&self) -> usize {
        self.table_frames.len()
    }

    pub const fn available_table_frames(&self) -> usize {
        self.table_frames.len() - self.used_table_frames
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
