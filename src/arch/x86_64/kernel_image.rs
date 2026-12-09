// SPDX-License-Identifier: MIT OR Apache-2.0
//! Linker-defined kernel image layout and read-only active-mapping audit.
//!
//! The linker script is the source of truth for the kernel's loadable sections.
//! This module validates that every page in those sections is mapped by the
//! bootloader-provided active page tables with the minimum access the section
//! requires. It does not create mappings or modify the active address space.

use crate::memory::VirtualAddress;

use super::paging_inspect::{PageTableInspectError, PageTableInspector};

const PAGE_BYTES: u64 = 4096;
const PAGE_MASK: u64 = PAGE_BYTES - 1;
const SEGMENT_COUNT: usize = 5;

extern "C" {
    #[link_name = "__zyros_text_start"]
    static ZYROS_TEXT_START: u8;
    #[link_name = "__zyros_text_end"]
    static ZYROS_TEXT_END: u8;
    #[link_name = "__zyros_requests_start"]
    static ZYROS_REQUESTS_START: u8;
    #[link_name = "__zyros_requests_end"]
    static ZYROS_REQUESTS_END: u8;
    #[link_name = "__zyros_rodata_start"]
    static ZYROS_RODATA_START: u8;
    #[link_name = "__zyros_rodata_end"]
    static ZYROS_RODATA_END: u8;
    #[link_name = "__zyros_rw_start"]
    static ZYROS_RW_START: u8;
    #[link_name = "__zyros_rw_end"]
    static ZYROS_RW_END: u8;
    #[link_name = "__zyros_bootstrap_stack_start"]
    static ZYROS_BOOTSTRAP_STACK_START: u8;
    #[link_name = "__zyros_bootstrap_stack_end"]
    static ZYROS_BOOTSTRAP_STACK_END: u8;
}

/// Return the linker-defined bootstrap-stack bounds for early diagnostics.
///
/// This only obtains the symbol addresses; it does not validate or dereference
/// the range. Callers must use the bootstrap-stack audit before relying on it.
#[inline(always)]
pub(crate) unsafe fn bootstrap_stack_bounds() -> (u64, u64) {
    (
        core::ptr::addr_of!(ZYROS_BOOTSTRAP_STACK_START) as u64,
        core::ptr::addr_of!(ZYROS_BOOTSTRAP_STACK_END) as u64,
    )
}

/// One loadable region of the kernel image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelImageSegmentKind {
    Text,
    BootRequests,
    ReadOnlyData,
    WritableData,
    BootstrapStack,
}

impl KernelImageSegmentKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::BootRequests => "boot-requests",
            Self::ReadOnlyData => "rodata",
            Self::WritableData => "writable-data+bss",
            Self::BootstrapStack => "bootstrap-stack",
        }
    }

    const fn requires_execute(self) -> bool {
        matches!(self, Self::Text)
    }

    const fn requires_write(self) -> bool {
        matches!(
            self,
            Self::BootRequests | Self::WritableData | Self::BootstrapStack
        )
    }
}

/// Half-open virtual address range exported by the linker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelImageSegment {
    kind: KernelImageSegmentKind,
    start: u64,
    end: u64,
}

impl KernelImageSegment {
    pub const fn new(kind: KernelImageSegmentKind, start: u64, end: u64) -> Self {
        Self { kind, start, end }
    }

    pub const fn kind(self) -> KernelImageSegmentKind {
        self.kind
    }

    pub const fn start(self) -> u64 {
        self.start
    }

    pub const fn end(self) -> u64 {
        self.end
    }
}

/// One 4 KiB virtual page belonging to a linker-defined kernel image segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelImagePage {
    kind: KernelImageSegmentKind,
    virtual_address: VirtualAddress,
}

impl KernelImagePage {
    pub const fn kind(self) -> KernelImageSegmentKind {
        self.kind
    }

    pub const fn virtual_address(self) -> VirtualAddress {
        self.virtual_address
    }
}

/// Allocation-free iterator over all pages in a validated kernel image layout.
pub struct KernelImagePageIter<'a> {
    layout: &'a KernelImageLayout,
    segment_index: usize,
    next_page: u64,
}

impl Iterator for KernelImagePageIter<'_> {
    type Item = KernelImagePage;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.segment_index >= SEGMENT_COUNT {
                return None;
            }

            let segment = self.layout.segments[self.segment_index];
            if self.next_page < segment.end {
                let page = self.next_page;
                self.next_page = self.next_page.checked_add(PAGE_BYTES)?;
                return Some(KernelImagePage {
                    kind: segment.kind,
                    virtual_address: VirtualAddress::new(page),
                });
            }

            self.segment_index += 1;
            if self.segment_index < SEGMENT_COUNT {
                self.next_page = self.layout.segments[self.segment_index].start;
            }
        }
    }
}

/// Errors returned while validating the linker layout or active mappings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelImageAuditError {
    InvalidSegmentOrder,
    InvalidSegmentBounds(KernelImageSegmentKind),
    UnalignedSegmentStart(KernelImageSegmentKind),
    SegmentOverlap(KernelImageSegmentKind, KernelImageSegmentKind),
    AddressOverflow(KernelImageSegmentKind),
    PageTable(PageTableInspectError),
    MissingPage(KernelImageSegmentKind),
    PhysicalPageUnaligned(KernelImageSegmentKind),
    UserAccessiblePage(KernelImageSegmentKind),
    RequiredPermissionMissing(KernelImageSegmentKind),
    PageCountOverflow,
}

impl KernelImageAuditError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidSegmentOrder => "linker kernel image segments are not in canonical order",
            Self::InvalidSegmentBounds(_) => {
                "linker kernel image segment has an empty or reversed range"
            }
            Self::UnalignedSegmentStart(_) => {
                "linker kernel image segment start is not 4 KiB aligned"
            }
            Self::SegmentOverlap(_, _) => "linker kernel image segment page ranges overlap",
            Self::AddressOverflow(_) => {
                "linker kernel image segment end overflows while rounding to pages"
            }
            Self::PageTable(error) => error.as_str(),
            Self::MissingPage(_) => "a kernel image page is not mapped in the active page tables",
            Self::PhysicalPageUnaligned(_) => {
                "kernel image translation is not aligned to a 4 KiB page"
            }
            Self::UserAccessiblePage(_) => "kernel image page is accessible from user mode",
            Self::RequiredPermissionMissing(_) => {
                "active kernel image page lacks the access required by its ELF segment"
            }
            Self::PageCountOverflow => "kernel image page counter overflowed",
        }
    }
}

/// A summary of the active mapping permissions for one image segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelImageSegmentAudit {
    kind: KernelImageSegmentKind,
    page_count: u64,
    writable_pages: u64,
    executable_pages: u64,
    writable_executable_pages: u64,
}

impl KernelImageSegmentAudit {
    const fn empty(kind: KernelImageSegmentKind) -> Self {
        Self {
            kind,
            page_count: 0,
            writable_pages: 0,
            executable_pages: 0,
            writable_executable_pages: 0,
        }
    }

    pub const fn kind(self) -> KernelImageSegmentKind {
        self.kind
    }

    pub const fn page_count(self) -> u64 {
        self.page_count
    }

    pub const fn writable_pages(self) -> u64 {
        self.writable_pages
    }

    pub const fn executable_pages(self) -> u64 {
        self.executable_pages
    }

    pub const fn writable_executable_pages(self) -> u64 {
        self.writable_executable_pages
    }
}

/// Aggregate result of auditing the complete linker-defined kernel image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelImageAuditReport {
    segments: [KernelImageSegmentAudit; SEGMENT_COUNT],
    total_pages: u64,
    writable_executable_pages: u64,
}

impl KernelImageAuditReport {
    pub const fn total_pages(self) -> u64 {
        self.total_pages
    }

    pub const fn writable_executable_pages(self) -> u64 {
        self.writable_executable_pages
    }

    pub fn segment(self, index: usize) -> Option<KernelImageSegmentAudit> {
        self.segments.get(index).copied()
    }
}

/// Validated, fixed-capacity description of the kernel's loadable image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelImageLayout {
    segments: [KernelImageSegment; SEGMENT_COUNT],
}

impl KernelImageLayout {
    /// Build a layout from linker-exported symbols.
    ///
    /// # Safety
    /// The linked image must use the ZyrOS linker script, which exports the
    /// five section boundary pairs declared below.
    pub unsafe fn from_linker_symbols() -> Result<Self, KernelImageAuditError> {
        let segments = [
            KernelImageSegment::new(
                KernelImageSegmentKind::Text,
                core::ptr::addr_of!(ZYROS_TEXT_START) as u64,
                core::ptr::addr_of!(ZYROS_TEXT_END) as u64,
            ),
            KernelImageSegment::new(
                KernelImageSegmentKind::BootRequests,
                core::ptr::addr_of!(ZYROS_REQUESTS_START) as u64,
                core::ptr::addr_of!(ZYROS_REQUESTS_END) as u64,
            ),
            KernelImageSegment::new(
                KernelImageSegmentKind::ReadOnlyData,
                core::ptr::addr_of!(ZYROS_RODATA_START) as u64,
                core::ptr::addr_of!(ZYROS_RODATA_END) as u64,
            ),
            KernelImageSegment::new(
                KernelImageSegmentKind::WritableData,
                core::ptr::addr_of!(ZYROS_RW_START) as u64,
                core::ptr::addr_of!(ZYROS_RW_END) as u64,
            ),
            KernelImageSegment::new(
                KernelImageSegmentKind::BootstrapStack,
                core::ptr::addr_of!(ZYROS_BOOTSTRAP_STACK_START) as u64,
                core::ptr::addr_of!(ZYROS_BOOTSTRAP_STACK_END) as u64,
            ),
        ];

        Self::from_segments(segments)
    }

    /// Validate an ordered set of linker-style half-open segment ranges.
    pub fn from_segments(
        segments: [KernelImageSegment; SEGMENT_COUNT],
    ) -> Result<Self, KernelImageAuditError> {
        let expected_kinds = [
            KernelImageSegmentKind::Text,
            KernelImageSegmentKind::BootRequests,
            KernelImageSegmentKind::ReadOnlyData,
            KernelImageSegmentKind::WritableData,
            KernelImageSegmentKind::BootstrapStack,
        ];

        let mut previous_end = 0u64;
        for index in 0..SEGMENT_COUNT {
            let segment = segments[index];
            if segment.kind != expected_kinds[index] {
                return Err(KernelImageAuditError::InvalidSegmentOrder);
            }
            if segment.end <= segment.start {
                return Err(KernelImageAuditError::InvalidSegmentBounds(segment.kind));
            }
            if segment.start & PAGE_MASK != 0 {
                return Err(KernelImageAuditError::UnalignedSegmentStart(segment.kind));
            }

            let rounded_end = align_up(segment.end)
                .ok_or(KernelImageAuditError::AddressOverflow(segment.kind))?;
            if index > 0 && segment.start < previous_end {
                return Err(KernelImageAuditError::SegmentOverlap(
                    segments[index - 1].kind,
                    segment.kind,
                ));
            }
            if rounded_end <= segment.start {
                return Err(KernelImageAuditError::InvalidSegmentBounds(segment.kind));
            }
            previous_end = rounded_end;
        }

        Ok(Self { segments })
    }

    pub const fn segments(&self) -> &[KernelImageSegment; SEGMENT_COUNT] {
        &self.segments
    }

    /// Return the linker-defined writable data/BSS image range.
    pub const fn writable_data(&self) -> KernelImageSegment {
        self.segments[3]
    }

    /// Return the linker-defined, dedicated kernel bootstrap stack range.
    pub const fn bootstrap_stack(&self) -> KernelImageSegment {
        self.segments[4]
    }

    /// Iterate over every 4 KiB page covered by the validated image segments.
    ///
    /// Segment starts are page-aligned and each segment was checked for a
    /// non-overflowing rounded end by `from_segments`, so the iterator can
    /// advance one base page at a time without allocation.
    pub fn pages(&self) -> KernelImagePageIter<'_> {
        KernelImagePageIter {
            layout: self,
            segment_index: 0,
            next_page: self.segments[0].start,
        }
    }

    /// Audit every 4 KiB virtual page covered by the complete kernel image.
    ///
    /// Large active mappings are accepted; each 4 KiB sub-page is translated
    /// independently. Required access follows the ELF segment role, and all
    /// kernel image pages must remain supervisor-only. Additional active
    /// permissions are reported for later tightening in a detached candidate.
    pub fn audit_active(
        &self,
        active: &PageTableInspector<'_>,
    ) -> Result<KernelImageAuditReport, KernelImageAuditError> {
        let mut audits = [
            KernelImageSegmentAudit::empty(KernelImageSegmentKind::Text),
            KernelImageSegmentAudit::empty(KernelImageSegmentKind::BootRequests),
            KernelImageSegmentAudit::empty(KernelImageSegmentKind::ReadOnlyData),
            KernelImageSegmentAudit::empty(KernelImageSegmentKind::WritableData),
            KernelImageSegmentAudit::empty(KernelImageSegmentKind::BootstrapStack),
        ];

        let mut total_pages = 0u64;
        let mut total_wx_pages = 0u64;

        for (index, segment) in self.segments.iter().copied().enumerate() {
            let page_end = align_up(segment.end)
                .ok_or(KernelImageAuditError::AddressOverflow(segment.kind))?;
            let mut page = segment.start;

            while page < page_end {
                let translation = active
                    .translate(VirtualAddress::new(page))
                    .map_err(KernelImageAuditError::PageTable)?
                    .ok_or(KernelImageAuditError::MissingPage(segment.kind))?;

                let physical = translation.physical_address().value();
                if physical & PAGE_MASK != 0 {
                    return Err(KernelImageAuditError::PhysicalPageUnaligned(segment.kind));
                }

                let permissions = translation.permissions();
                if permissions.is_user_accessible() {
                    return Err(KernelImageAuditError::UserAccessiblePage(segment.kind));
                }
                if (segment.kind.requires_execute() && !permissions.is_executable())
                    || (segment.kind.requires_write() && !permissions.is_writable())
                {
                    return Err(KernelImageAuditError::RequiredPermissionMissing(
                        segment.kind,
                    ));
                }

                let audit = &mut audits[index];
                audit.page_count = audit
                    .page_count
                    .checked_add(1)
                    .ok_or(KernelImageAuditError::PageCountOverflow)?;
                if permissions.is_writable() {
                    audit.writable_pages = audit
                        .writable_pages
                        .checked_add(1)
                        .ok_or(KernelImageAuditError::PageCountOverflow)?;
                }
                if permissions.is_executable() {
                    audit.executable_pages = audit
                        .executable_pages
                        .checked_add(1)
                        .ok_or(KernelImageAuditError::PageCountOverflow)?;
                }
                if permissions.is_writable() && permissions.is_executable() {
                    audit.writable_executable_pages = audit
                        .writable_executable_pages
                        .checked_add(1)
                        .ok_or(KernelImageAuditError::PageCountOverflow)?;
                    total_wx_pages = total_wx_pages
                        .checked_add(1)
                        .ok_or(KernelImageAuditError::PageCountOverflow)?;
                }

                total_pages = total_pages
                    .checked_add(1)
                    .ok_or(KernelImageAuditError::PageCountOverflow)?;
                page = page
                    .checked_add(PAGE_BYTES)
                    .ok_or(KernelImageAuditError::AddressOverflow(segment.kind))?;
            }
        }

        Ok(KernelImageAuditReport {
            segments: audits,
            total_pages,
            writable_executable_pages: total_wx_pages,
        })
    }
}

fn align_up(value: u64) -> Option<u64> {
    value
        .checked_add(PAGE_MASK)
        .map(|rounded| rounded & !PAGE_MASK)
}
