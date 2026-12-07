// SPDX-License-Identifier: MIT OR Apache-2.0
//! Access to exclusively owned physical frames through the bootloader-provided HHDM.
//!
//! This is not a page-table manager. It consumes an HHDM offset supplied by
//! the active boot adapter and never creates or changes mappings. Normal boot
//! uses PMM-allocatable frames; controlled experiments may also use a
//! separately owned, explicitly reserved subdomain after auditing its HHDM.

use core::arch::asm;
use core::marker::PhantomData;
use core::ptr::NonNull;

use crate::memory::{FrameSize, PhysicalFrameToken};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectMapError {
    InvalidOffset,
    AddressOverflow,
    NonCanonicalAddress,
    InvalidFrameAddress,
    AddressNotRepresentable,
    OffsetOutOfBounds,
    MisalignedAccess,
}

impl DirectMapError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidOffset => "HHDM offset is zero or not frame-aligned",
            Self::AddressOverflow => "physical-to-virtual address addition overflows",
            Self::NonCanonicalAddress => "translated address is not canonical",
            Self::InvalidFrameAddress => "physical frame address is zero or misaligned",
            Self::AddressNotRepresentable => "translated address cannot be represented as a pointer",
            Self::OffsetOutOfBounds => "frame-window byte offset is out of bounds",
            Self::MisalignedAccess => "frame-window access is not naturally aligned",
        }
    }
}

/// A view over the direct map established by the bootloader.
///
/// # Safety boundary
/// Construction is unsafe because the caller must prove that `offset` came
/// from the active boot handoff and that its HHDM maps every frame the PMM may
/// issue. The 0.0.29 readiness audit verifies supervisor-writable HHDM
/// coverage for both Limine `Usable` and admitted `ReclaimedBootloader` ranges.
pub struct DirectMapView {
    offset: u64,
    frame_size: FrameSize,
    linear_address_bits: u8,
}

impl DirectMapView {
    /// Create a view over the existing HHDM; no page tables are modified.
    ///
    /// # Safety
    /// `offset` must be the valid HHDM offset for the currently active page
    /// tables, and those mappings must remain active for the lifetime of this
    /// view. The caller must only use frames from memory regions covered by
    /// that HHDM (the current Limine adapter supplies `Usable` frames).
    pub unsafe fn new(
        offset: u64,
        frame_size: FrameSize,
    ) -> Result<Self, DirectMapError> {
        let size = frame_size.bytes();
        if offset == 0 || offset % size != 0 {
            return Err(DirectMapError::InvalidOffset);
        }

        let linear_address_bits = detect_linear_address_bits();
        if !is_canonical(offset, linear_address_bits) {
            return Err(DirectMapError::NonCanonicalAddress);
        }

        Ok(Self {
            offset,
            frame_size,
            linear_address_bits,
        })
    }

    /// Borrow an allocated frame as a bounded byte window.
    ///
    /// # Safety
    /// `frame` must be a live, exclusively owned, single-frame token issued
    /// by a backend whose frame size matches this view and whose validated
    /// physical range is covered by the active HHDM. Normal boot uses
    /// `Usable` or verified `ReclaimedBootloader` frames. A controlled test may
    /// use a disjoint subrange of a kernel-owned reservation only after the
    /// caller proves that the subrange was exclusively assigned to that test
    /// backend and its HHDM mapping was audited. No other alias may access the
    /// frame while the returned exclusive window is alive.
    pub unsafe fn view_frame<'view, 'borrow, T: PhysicalFrameToken>(
        &'view self,
        frame: &'borrow mut T,
    ) -> Result<FrameWindow<'view, 'borrow, T>, DirectMapError> {
        let physical = frame.start_address();
        let size = self.frame_size.bytes();

        if physical == 0 || physical % size != 0 {
            return Err(DirectMapError::InvalidFrameAddress);
        }

        let virtual_start = self
            .offset
            .checked_add(physical)
            .ok_or(DirectMapError::AddressOverflow)?;
        let virtual_end = virtual_start
            .checked_add(size - 1)
            .ok_or(DirectMapError::AddressOverflow)?;

        if !is_canonical(virtual_start, self.linear_address_bits)
            || !is_canonical(virtual_end, self.linear_address_bits)
        {
            return Err(DirectMapError::NonCanonicalAddress);
        }

        let pointer_value = usize::try_from(virtual_start)
            .map_err(|_| DirectMapError::AddressNotRepresentable)?;
        let base = NonNull::new(pointer_value as *mut u8)
            .ok_or(DirectMapError::AddressNotRepresentable)?;
        let length = usize::try_from(size)
            .map_err(|_| DirectMapError::AddressNotRepresentable)?;

        Ok(FrameWindow {
            base,
            length,
            _view: PhantomData,
            _frame: PhantomData,
        })
    }

    /// Obtain the HHDM pointer to one physical page-table page.
    ///
    /// # Safety
    /// The caller must prove that the complete physical page belongs to a
    /// memory-map region mapped by the active HHDM. In the current boot path,
    /// this is used for Limine page-table pages in BOOTLOADER_RECLAIMABLE
    /// memory and for allocator-issued `Usable` or verified
    /// `ReclaimedBootloader` frames. Limine base revision 5 maps the source
    /// `BootloaderReclaimable` ranges; the readiness audit validates them.
    pub(crate) unsafe fn mapped_page_entries(
        &self,
        physical_address: u64,
    ) -> Result<NonNull<u64>, DirectMapError> {
        let size = self.frame_size.bytes();

        if physical_address == 0 || physical_address % size != 0 {
            return Err(DirectMapError::InvalidFrameAddress);
        }

        let virtual_start = self
            .offset
            .checked_add(physical_address)
            .ok_or(DirectMapError::AddressOverflow)?;
        let virtual_end = virtual_start
            .checked_add(size - 1)
            .ok_or(DirectMapError::AddressOverflow)?;

        if !is_canonical(virtual_start, self.linear_address_bits)
            || !is_canonical(virtual_end, self.linear_address_bits)
        {
            return Err(DirectMapError::NonCanonicalAddress);
        }

        let pointer_value = usize::try_from(virtual_start)
            .map_err(|_| DirectMapError::AddressNotRepresentable)?;
        let pointer = NonNull::new(pointer_value as *mut u64)
            .ok_or(DirectMapError::AddressNotRepresentable)?;

        Ok(pointer)
    }

    pub const fn offset(&self) -> u64 {
        self.offset
    }

    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }
}

/// Exclusive, bounds-checked access to one allocated physical frame.
///
/// The mutable borrow prevents the backend-specific ownership token from being
/// released while this view exists. Access is volatile because the window
/// represents physical memory rather than ordinary Rust-owned storage.
pub struct FrameWindow<'view, 'borrow, T: PhysicalFrameToken> {
    base: NonNull<u8>,
    length: usize,
    _view: PhantomData<&'view DirectMapView>,
    _frame: PhantomData<&'borrow mut T>,
}

impl<T: PhysicalFrameToken> FrameWindow<'_, '_, T> {
    pub const fn len(&self) -> usize {
        self.length
    }

    pub const fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Volatile-zero every byte in the exclusively borrowed physical frame.
    ///
    /// Newly allocated and reused frames are not implicitly cleared by the
    /// physical-frame allocator. Consumers that may expose frame contents to
    /// less-trusted code must call this operation before installing such a
    /// mapping. The operation is deliberately explicit and does not change
    /// allocator ownership or page-table state.
    pub fn zero_fill(&mut self) {
        for offset in 0..self.length {
            // SAFETY: this window exclusively borrows one allocator-issued
            // frame, and `offset` is bounded by the frame length. Volatile
            // writes ensure the physical-memory clearing is not optimized out.
            unsafe {
                self.base.as_ptr().add(offset).write_volatile(0);
            }
        }
    }

    pub fn write_byte(&mut self, offset: usize, value: u8) -> Result<(), DirectMapError> {
        if offset >= self.length {
            return Err(DirectMapError::OffsetOutOfBounds);
        }

        // SAFETY: the DirectMapView constructor and view_frame caller uphold
        // the mapping and ownership requirements; offset is bounds-checked.
        unsafe {
            self.base.as_ptr().add(offset).write_volatile(value);
        }
        Ok(())
    }

    pub fn read_byte(&self, offset: usize) -> Result<u8, DirectMapError> {
        if offset >= self.length {
            return Err(DirectMapError::OffsetOutOfBounds);
        }

        // SAFETY: the DirectMapView constructor and view_frame caller uphold
        // the mapping and ownership requirements; offset is bounds-checked.
        let value = unsafe { self.base.as_ptr().add(offset).read_volatile() };
        Ok(value)
    }

    /// Write one naturally aligned 64-bit page-table entry.
    pub(crate) fn write_u64(
        &mut self,
        offset: usize,
        value: u64,
    ) -> Result<(), DirectMapError> {
        let end = offset
            .checked_add(core::mem::size_of::<u64>())
            .ok_or(DirectMapError::OffsetOutOfBounds)?;
        if end > self.length {
            return Err(DirectMapError::OffsetOutOfBounds);
        }
        if offset % core::mem::align_of::<u64>() != 0 {
            return Err(DirectMapError::MisalignedAccess);
        }

        // SAFETY: the HHDM base is page-aligned, the offset is 8-byte aligned,
        // and the complete u64 access is within the borrowed frame window.
        unsafe {
            self.base
                .as_ptr()
                .add(offset)
                .cast::<u64>()
                .write_volatile(value);
        }
        Ok(())
    }

    /// Read one naturally aligned 64-bit page-table entry.
    pub(crate) fn read_u64(&self, offset: usize) -> Result<u64, DirectMapError> {
        let end = offset
            .checked_add(core::mem::size_of::<u64>())
            .ok_or(DirectMapError::OffsetOutOfBounds)?;
        if end > self.length {
            return Err(DirectMapError::OffsetOutOfBounds);
        }
        if offset % core::mem::align_of::<u64>() != 0 {
            return Err(DirectMapError::MisalignedAccess);
        }

        // SAFETY: the HHDM base is page-aligned, the offset is 8-byte aligned,
        // and the complete u64 access is within the borrowed frame window.
        let value = unsafe {
            self.base
                .as_ptr()
                .add(offset)
                .cast::<u64>()
                .read_volatile()
        };
        Ok(value)
    }
}

fn detect_linear_address_bits() -> u8 {
    // Canonicality depends on the active paging mode, not merely on the
    // widest mode supported by the CPU. CR4.LA57 selects five-level paging.
    let cr4: u64;
    unsafe {
        asm!(
            "mov {value}, cr4",
            value = out(reg) cr4,
            options(nomem, nostack, preserves_flags)
        );
    }

    if cr4 & (1 << 12) != 0 { 57 } else { 48 }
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
