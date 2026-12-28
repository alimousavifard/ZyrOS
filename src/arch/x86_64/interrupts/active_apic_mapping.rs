// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only preflight for the reserved active-root APIC MMIO virtual window.
//!
//! This phase proves that the fixed supervisor window and both guard pages are
//! canonical and currently unmapped. It issues no software page-table writes,
//! allocates no frames, plans/executes no TLB invalidations, dereferences no MMIO,
//! and accesses no device registers. Hardware may set Accessed bits on HHDM
//! translations used to read page-table pages (ADR-031).
//! The active-root transaction is a separate Gate A.2.2 deliverable.

use super::apic_mapping::ApicMmioCandidate;
use crate::arch::x86_64::{activation, paging_inspect::PageTableInspector, tlb::TlbCpuState};
use crate::memory::VirtualAddress;

const PAGE_BYTES: u64 = 4096;
const LARGE_PAGE_BYTES: u64 = 2 * 1024 * 1024;
const CR3_ROOT_MASK: u64 = 0x000f_ffff_ffff_f000;

/// Fixed 2 MiB-aligned high-half window reserved for APIC MMIO pages.
pub(crate) const APIC_MMIO_WINDOW_BASE: u64 = 0xffff_fe00_0000_0000;
pub(crate) const MAX_APIC_MMIO_PAGES: usize = 1 + super::MAX_IO_APICS;

/// Geometry of the reserved virtual interval; metadata only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ApicMmioWindow {
    base: VirtualAddress,
    page_count: usize,
    leading_guard: VirtualAddress,
    trailing_guard: VirtualAddress,
    reserved_end_exclusive: u64,
}

impl ApicMmioWindow {
    pub(crate) fn new(
        base: VirtualAddress,
        page_count: usize,
        levels: u8,
    ) -> Result<Self, ApicActiveWindowError> {
        let linear_bits = match levels {
            4 => 48,
            5 => 57,
            _ => return Err(ApicActiveWindowError::UnsupportedPagingLevels),
        };
        if page_count == 0 || page_count > MAX_APIC_MMIO_PAGES {
            return Err(ApicActiveWindowError::InvalidPageCount);
        }
        if !base.value().is_multiple_of(LARGE_PAGE_BYTES) {
            return Err(ApicActiveWindowError::MisalignedWindowBase);
        }

        let leading = base
            .value()
            .checked_sub(PAGE_BYTES)
            .ok_or(ApicActiveWindowError::AddressRangeOverflow)?;
        let mapped_bytes = (page_count as u64)
            .checked_mul(PAGE_BYTES)
            .ok_or(ApicActiveWindowError::AddressRangeOverflow)?;
        let trailing = base
            .value()
            .checked_add(mapped_bytes)
            .ok_or(ApicActiveWindowError::AddressRangeOverflow)?;
        let reserved_end = trailing
            .checked_add(PAGE_BYTES)
            .ok_or(ApicActiveWindowError::AddressRangeOverflow)?;
        let reserved_last = reserved_end
            .checked_sub(1)
            .ok_or(ApicActiveWindowError::AddressRangeOverflow)?;
        let last_mapped = trailing
            .checked_sub(1)
            .ok_or(ApicActiveWindowError::AddressRangeOverflow)?;

        for address in [leading, base.value(), last_mapped, trailing, reserved_last] {
            if !is_kernel_canonical(address, linear_bits) {
                return Err(ApicActiveWindowError::NonCanonicalWindow);
            }
        }
        if base.value() / LARGE_PAGE_BYTES != last_mapped / LARGE_PAGE_BYTES {
            return Err(ApicActiveWindowError::WindowCrossesLargePageBoundary);
        }

        Ok(Self {
            base,
            page_count,
            leading_guard: VirtualAddress::new(leading),
            trailing_guard: VirtualAddress::new(trailing),
            reserved_end_exclusive: reserved_end,
        })
    }

    pub(crate) const fn base(self) -> VirtualAddress {
        self.base
    }

    pub(crate) const fn page_count(self) -> usize {
        self.page_count
    }

    pub(crate) const fn leading_guard(self) -> VirtualAddress {
        self.leading_guard
    }

    pub(crate) const fn trailing_guard(self) -> VirtualAddress {
        self.trailing_guard
    }

    pub(crate) const fn reserved_end_exclusive(self) -> u64 {
        self.reserved_end_exclusive
    }

    pub(crate) fn page_at(self, index: usize) -> Option<VirtualAddress> {
        if index >= self.page_count {
            return None;
        }
        let offset = (index as u64).checked_mul(PAGE_BYTES)?;
        self.base.checked_add(offset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApicActiveWindowError {
    UnsupportedPagingLevels,
    InvalidPageCount,
    MisalignedWindowBase,
    AddressRangeOverflow,
    NonCanonicalWindow,
    WindowCrossesLargePageBoundary,
    InterruptsEnabled,
    ActiveRootMismatch,
    CpuStateChanged,
    WindowAlreadyMapped,
    PageTableInspectionFailed,
}

impl ApicActiveWindowError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPagingLevels => {
                "APIC active window requires four- or five-level paging"
            }
            Self::InvalidPageCount => {
                "APIC active window page count is outside the registry capacity"
            }
            Self::MisalignedWindowBase => "APIC active window base is not 2 MiB aligned",
            Self::AddressRangeOverflow => "APIC active window or guard range overflows",
            Self::NonCanonicalWindow => "APIC active window or guard is not canonical kernel space",
            Self::WindowCrossesLargePageBoundary => {
                "APIC mapped window crosses a 2 MiB leaf-table span"
            }
            Self::InterruptsEnabled => {
                "APIC active-window preflight requires maskable interrupts disabled"
            }
            Self::ActiveRootMismatch => {
                "page-table inspector root differs from the captured active CR3"
            }
            Self::CpuStateChanged => {
                "CR3, CR4, or paging feature state changed during active-window preflight"
            }
            Self::WindowAlreadyMapped => {
                "APIC active window or one of its guard pages is already mapped"
            }
            Self::PageTableInspectionFailed => {
                "active page-table inspection failed during APIC window preflight"
            }
        }
    }
}

/// Prove that the reserved APIC window and guard pages are currently unmapped.
/// This QEMU-only function performs no software page-table write or TLB operation.
pub(crate) fn preflight_window(
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
) -> Result<ApicMmioWindow, ApicActiveWindowError> {
    if activation::interrupts_enabled() {
        return Err(ApicActiveWindowError::InterruptsEnabled);
    }

    // SAFETY: QEMU-only boot experiment, CPL 0, executing on the BSP.
    let cpu_before = unsafe { TlbCpuState::capture() };
    if cpu_before.paging_levels() != active.levels()
        || (cpu_before.raw_cr3() & CR3_ROOT_MASK) != active.root_physical_address()
    {
        return Err(ApicActiveWindowError::ActiveRootMismatch);
    }

    let window = ApicMmioWindow::new(
        VirtualAddress::new(APIC_MMIO_WINDOW_BASE),
        candidate.page_count(),
        active.levels(),
    )?;

    // Inspect leading guard, every potential APIC page, and trailing guard.
    let mut address = window.leading_guard().value();
    for _ in 0..(window.page_count() + 2) {
        let translation = active
            .translate(VirtualAddress::new(address))
            .map_err(|_| ApicActiveWindowError::PageTableInspectionFailed)?;
        if translation.is_some() {
            return Err(ApicActiveWindowError::WindowAlreadyMapped);
        }
        address = address
            .checked_add(PAGE_BYTES)
            .ok_or(ApicActiveWindowError::AddressRangeOverflow)?;
    }

    if activation::interrupts_enabled() {
        return Err(ApicActiveWindowError::InterruptsEnabled);
    }
    // SAFETY: same BSP and CPL 0; this read-only capture detects paging-state drift.
    if unsafe { TlbCpuState::capture() } != cpu_before {
        return Err(ApicActiveWindowError::CpuStateChanged);
    }
    Ok(window)
}

pub(crate) fn test_window_contract() -> bool {
    let base = VirtualAddress::new(APIC_MMIO_WINDOW_BASE);
    let four = match ApicMmioWindow::new(base, 1, 4) {
        Ok(window) => window,
        Err(_) => return false,
    };
    let five = match ApicMmioWindow::new(base, MAX_APIC_MMIO_PAGES, 5) {
        Ok(window) => window,
        Err(_) => return false,
    };
    four.leading_guard().value() == APIC_MMIO_WINDOW_BASE - PAGE_BYTES
        && four.trailing_guard().value() == APIC_MMIO_WINDOW_BASE + PAGE_BYTES
        && four.reserved_end_exclusive() == APIC_MMIO_WINDOW_BASE + 2 * PAGE_BYTES
        && five.page_count() == MAX_APIC_MMIO_PAGES
        && five.page_at(MAX_APIC_MMIO_PAGES - 1).is_some()
        && five.page_at(MAX_APIC_MMIO_PAGES).is_none()
        && ApicMmioWindow::new(base, 0, 4).is_err()
        && ApicMmioWindow::new(base, MAX_APIC_MMIO_PAGES + 1, 4).is_err()
        && ApicMmioWindow::new(base, 1, 3).is_err()
        && ApicMmioWindow::new(
            VirtualAddress::new(APIC_MMIO_WINDOW_BASE + PAGE_BYTES),
            1,
            4,
        )
        .is_err()
        && ApicMmioWindow::new(VirtualAddress::new(0x0000_8000_0000_0000), 1, 4).is_err()
        && ApicMmioWindow::new(VirtualAddress::new(u64::MAX - PAGE_BYTES + 1), 1, 5).is_err()
}

fn is_kernel_canonical(address: u64, linear_bits: u8) -> bool {
    if !matches!(linear_bits, 48 | 57) {
        return false;
    }
    let low_mask = (1u64 << linear_bits) - 1;
    let upper_mask = !low_mask;
    let sign_bit = 1u64 << (linear_bits - 1);
    let expected_upper = if address & sign_bit != 0 {
        upper_mask
    } else {
        0
    };
    address & upper_mask == expected_upper && address & sign_bit != 0
}
