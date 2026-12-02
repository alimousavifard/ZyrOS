//! Validated, allocation-free view of the Limine memory map.

use core::mem::{align_of, size_of};

use crate::arch::x86_64::serial;
use crate::boot::limine::{
    self, LimineMemmapEntry, MEMMAP_ACPI_NVS, MEMMAP_ACPI_RECLAIMABLE,
    MEMMAP_BAD_MEMORY, MEMMAP_BOOTLOADER_RECLAIMABLE, MEMMAP_EXECUTABLE_AND_MODULES,
    MEMMAP_FRAMEBUFFER, MEMMAP_RESERVED, MEMMAP_RESERVED_MAPPED, MEMMAP_USABLE,
};

/// A defensive upper bound for bootloader-provided entries.
/// Real firmware/QEMU maps are far smaller; no allocation is needed.
const MAX_MEMORY_MAP_ENTRIES: u64 = 1024;
const PAGE_SIZE: u64 = 4096;

/// A validated memory region copied by value when read from the bootloader map.
#[derive(Clone, Copy)]
pub struct MemoryRegion {
    pub base: u64,
    pub length: u64,
    pub kind: u64,
}

/// A lightweight kernel-side view over the bootloader-owned memory-map array.
///
/// The view intentionally does not copy, reserve, reclaim, or allocate memory.
/// The bootloader's map remains in use until a later milestone implements
/// ownership transfer and bootloader-reclaimable memory handling.
pub struct MemoryMapView {
    entries: *mut *mut LimineMemmapEntry,
    entry_count: usize,
}

#[derive(Clone, Copy)]
pub enum MemoryMapError {
    MissingResponse,
    MisalignedResponse,
    EmptyMap,
    TooManyEntries,
    MissingEntriesArray,
    MisalignedEntriesArray,
    NullEntry,
    MisalignedEntry,
    EmptyRegion,
    AddressOverflow,
    UnsortedEntries,
    UnalignedReclaimableRegion,
}

impl MemoryMapError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingResponse => "Limine did not provide a memory-map response",
            Self::MisalignedResponse => "memory-map response pointer is misaligned",
            Self::EmptyMap => "memory map contains no entries",
            Self::TooManyEntries => "memory map exceeds the safety limit",
            Self::MissingEntriesArray => "memory-map entries array is null",
            Self::MisalignedEntriesArray => "memory-map entries array is misaligned",
            Self::NullEntry => "memory map contains a null entry pointer",
            Self::MisalignedEntry => "memory-map entry pointer is misaligned",
            Self::EmptyRegion => "memory map contains a zero-length region",
            Self::AddressOverflow => "memory region address range overflows",
            Self::UnsortedEntries => "memory-map entries are not sorted by base address",
            Self::UnalignedReclaimableRegion => {
                "usable/reclaimable region is not 4 KiB aligned"
            }
        }
    }
}

impl MemoryMapView {
    /// Read and validate the memory-map response supplied by Limine.
    ///
    /// # Safety
    /// The caller must be executing after Limine's handoff. Limine-provided
    /// response structures and entry pointers must remain mapped and readable.
    pub unsafe fn from_limine() -> Result<Self, MemoryMapError> {
        let response_ptr = unsafe { limine::memory_map_response() };

        if response_ptr.is_null() {
            return Err(MemoryMapError::MissingResponse);
        }

        if (response_ptr as usize) % align_of::<limine::LimineMemmapResponse>() != 0 {
            return Err(MemoryMapError::MisalignedResponse);
        }

        if (response_ptr as usize)
            .checked_add(size_of::<limine::LimineMemmapResponse>())
            .is_none()
        {
            return Err(MemoryMapError::AddressOverflow);
        }

        let response = unsafe { response_ptr.read_volatile() };

        if response.entry_count == 0 {
            return Err(MemoryMapError::EmptyMap);
        }

        if response.entry_count > MAX_MEMORY_MAP_ENTRIES {
            return Err(MemoryMapError::TooManyEntries);
        }

        if response.entries.is_null() {
            return Err(MemoryMapError::MissingEntriesArray);
        }

        if (response.entries as usize) % align_of::<*mut LimineMemmapEntry>() != 0 {
            return Err(MemoryMapError::MisalignedEntriesArray);
        }

        let entry_count = response.entry_count as usize;
        let entries_size = entry_count
            .checked_mul(size_of::<*mut LimineMemmapEntry>())
            .ok_or(MemoryMapError::AddressOverflow)?;

        if (response.entries as usize)
            .checked_add(entries_size)
            .is_none()
        {
            return Err(MemoryMapError::AddressOverflow);
        }

        let mut previous_base = 0u64;

        for index in 0..entry_count {
            let entry_ptr = unsafe { response.entries.add(index).read_volatile() };

            if entry_ptr.is_null() {
                return Err(MemoryMapError::NullEntry);
            }

            if (entry_ptr as usize) % align_of::<LimineMemmapEntry>() != 0 {
                return Err(MemoryMapError::MisalignedEntry);
            }

            if (entry_ptr as usize)
                .checked_add(size_of::<LimineMemmapEntry>())
                .is_none()
            {
                return Err(MemoryMapError::AddressOverflow);
            }

            let entry = unsafe { entry_ptr.read_volatile() };

            if entry.length == 0 {
                return Err(MemoryMapError::EmptyRegion);
            }

            if entry.base.checked_add(entry.length).is_none() {
                return Err(MemoryMapError::AddressOverflow);
            }

            if index > 0 && entry.base < previous_base {
                return Err(MemoryMapError::UnsortedEntries);
            }

            if is_reclaimable(entry.kind)
                && (entry.base % PAGE_SIZE != 0 || entry.length % PAGE_SIZE != 0)
            {
                return Err(MemoryMapError::UnalignedReclaimableRegion);
            }

            previous_base = entry.base;
        }

        Ok(Self {
            entries: response.entries,
            entry_count,
        })
    }

    pub const fn len(&self) -> usize {
        self.entry_count
    }

    pub const fn is_empty(&self) -> bool {
        self.entry_count == 0
    }

    /// Return one region by value. The index is checked before pointer access.
    pub fn get(&self, index: usize) -> Option<MemoryRegion> {
        if index >= self.entry_count {
            return None;
        }

        // SAFETY: from_limine validates the array and every entry pointer.
        // Limine-owned memory is not reclaimed by this milestone.
        let entry_ptr = unsafe { self.entries.add(index).read_volatile() };
        if entry_ptr.is_null() {
            return None;
        }

        let entry = unsafe { entry_ptr.read_volatile() };
        Some(MemoryRegion {
            base: entry.base,
            length: entry.length,
            kind: entry.kind,
        })
    }

    /// Print the validated map to the existing COM1 serial console.
    pub fn write_to_serial(&self) -> bool {
        serial::write_str("[ OK ] Limine memory map validated\r\n");
        serial::write_str("[MEM] entries=");
        serial::write_dec_u64(self.entry_count as u64);
        serial::write_str("\r\n");

        let mut usable_regions = 0u64;
        let mut usable_bytes = Some(0u64);

        for index in 0..self.entry_count {
            let region = match self.get(index) {
                Some(region) => region,
                None => return false,
            };

            serial::write_str("[MEM] #");
            serial::write_dec_u64(index as u64);
            serial::write_str(" base=");
            serial::write_hex_u64(region.base);
            serial::write_str(" length=");
            serial::write_hex_u64(region.length);
            serial::write_str(" type=");
            serial::write_str(memory_type_name(region.kind));
            serial::write_str("\r\n");

            if region.kind == MEMMAP_USABLE {
                usable_regions += 1;
                usable_bytes = usable_bytes.and_then(|total| total.checked_add(region.length));
            }
        }

        serial::write_str("[MEM] usable_regions=");
        serial::write_dec_u64(usable_regions);
        serial::write_str(" usable_bytes=");
        match usable_bytes {
            Some(total) => serial::write_hex_u64(total),
            None => serial::write_str("OVERFLOW"),
        }
        serial::write_str("\r\n");

        true
    }
}

fn is_reclaimable(kind: u64) -> bool {
    kind == MEMMAP_USABLE || kind == MEMMAP_BOOTLOADER_RECLAIMABLE
}

fn memory_type_name(kind: u64) -> &'static str {
    match kind {
        MEMMAP_USABLE => "USABLE",
        MEMMAP_RESERVED => "RESERVED",
        MEMMAP_ACPI_RECLAIMABLE => "ACPI_RECLAIMABLE",
        MEMMAP_ACPI_NVS => "ACPI_NVS",
        MEMMAP_BAD_MEMORY => "BAD_MEMORY",
        MEMMAP_BOOTLOADER_RECLAIMABLE => "BOOTLOADER_RECLAIMABLE",
        MEMMAP_EXECUTABLE_AND_MODULES => "EXECUTABLE_AND_MODULES",
        MEMMAP_FRAMEBUFFER => "FRAMEBUFFER",
        MEMMAP_RESERVED_MAPPED => "RESERVED_MAPPED",
        _ => "UNKNOWN",
    }
}

// Keep layout assumptions explicit: Limine's ABI structures are 64-bit fields.
const _: () = assert!(size_of::<limine::LimineMemmapEntry>() == 24);
