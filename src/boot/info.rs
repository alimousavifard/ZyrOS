// SPDX-License-Identifier: MIT OR Apache-2.0
//! ZyrOS-owned snapshot of the boot information needed after handoff.
//!
//! The current Limine adapter is deliberately confined to this module. It
//! validates the memory-map and HHDM responses, captures an ACPI RSDP/root
//! summary when available, stores the normalized memory regions and compact
//! discovery object in kernel-owned BSS storage, and returns no Limine or
//! firmware response pointers. Larger MADT/FADT snapshots use dedicated ACPI BSS.

use core::mem::MaybeUninit;
use core::ptr;
use core::slice;

use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;
use crate::memory::{MemoryRegion, MemoryRegionKind, MemoryRegionSource};

use super::acpi::{self, AcpiDiscovery};
use super::limine::{LimineHhdm, LimineMemoryMap, MAX_MEMORY_MAP_ENTRIES};

/// Maximum number of normalized memory regions retained by the boot snapshot.
pub const MAX_BOOT_MEMORY_REGIONS: usize = MAX_MEMORY_MAP_ENTRIES as usize;

const EMPTY_MEMORY_REGION: MemoryRegion = MemoryRegion {
    base: 0,
    length: 0,
    kind: MemoryRegionKind::Reserved,
};

// The snapshot is captured once during single-CPU early boot, before any
// secondary CPU or interrupt-driven consumer exists. Keep the normalized
// memory map and compact ACPI discovery object in one BSS backing object; the
// larger MADT/FADT platform snapshot has a separate ACPI-owned BSS workspace.
#[repr(C)]
struct BootInfoStorage {
    memory_regions: [MaybeUninit<MemoryRegion>; MAX_BOOT_MEMORY_REGIONS],
    acpi: MaybeUninit<AcpiDiscovery>,
}

static mut BOOT_INFO_STORAGE: MaybeUninit<BootInfoStorage> = MaybeUninit::uninit();
static mut BOOT_INFO_CAPTURED: bool = false;

/// Errors while converting bootloader-owned responses into ZyrOS-owned data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootInfoCaptureError {
    MemoryMapResponse(&'static str),
    HhdmResponse(&'static str),
    SnapshotAlreadyCaptured,
    ResponsePointersNotCleared,
    EmptyMemoryMap,
    TooManyMemoryRegions,
    MissingMemoryRegion,
    EmptyMemoryRegion,
    AddressOverflow,
    UnsortedOrOverlappingRegions,
}

impl BootInfoCaptureError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MemoryMapResponse(message) => message,
            Self::HhdmResponse(message) => message,
            Self::SnapshotAlreadyCaptured => "boot information snapshot has already been captured",
            Self::ResponsePointersNotCleared => {
                "Limine response pointers could not be cleared after capture"
            }
            Self::EmptyMemoryMap => "boot information contains no memory regions",
            Self::TooManyMemoryRegions => "boot memory map exceeds the ZyrOS snapshot capacity",
            Self::MissingMemoryRegion => {
                "validated boot memory map changed while it was being copied"
            }
            Self::EmptyMemoryRegion => "boot memory map contains an empty region",
            Self::AddressOverflow => "boot memory region address range overflows",
            Self::UnsortedOrOverlappingRegions => {
                "boot memory regions are not sorted and non-overlapping"
            }
        }
    }
}

/// Immutable, ZyrOS-owned values required by the current early kernel.
///
/// This type intentionally does not implement `Copy` or `Clone`: the physical
/// audited reclaim-map/allocator pipeline takes ownership of the single
/// captured snapshot so ordinary safe code cannot use it to initialize
/// multiple independent PMMs. The memory-region slice and ACPI discovery
/// reference point into `BOOT_INFO_STORAGE` in the kernel's reserved BSS. The
/// ACPI discovery value refers only to a separate ZyrOS-owned BSS platform
/// snapshot, never to firmware. The HHDM value is copied as a scalar. No
/// Limine response, entry-array, or firmware pointer is retained by this type.
pub struct BootInfoSnapshot {
    memory_regions: &'static [MemoryRegion],
    hhdm_offset: u64,
    acpi: &'static AcpiDiscovery,
}

// A BootInfoSnapshot must remain a small set of references/scalars. In
// particular, the bounded ACPI root-table catalog must never become an inline
// field in PMM/domain values again.
const _: [(); 32] = [(); core::mem::size_of::<BootInfoSnapshot>()];

impl BootInfoSnapshot {
    /// Validate Limine's current responses and copy their useful data into
    /// kernel-owned storage.
    ///
    /// The current response inventory is intentionally small and explicit:
    /// (1) the memory-map response and its entry array/entries, (2) the HHDM
    /// response and offset, and (3) the ACPI RSDP/root response reduced to a
    /// ZyrOS-owned discovery snapshot plus separately reserved platform facts.
    /// No bootloader or firmware pointer escapes this function. ACPI discovery
    /// failure is recorded without blocking the existing memory-only boot path.
    ///
    /// # Safety
    /// Must be called exactly once after a successful Limine handoff while
    /// Limine's response structures and the mappings used to read them remain
    /// valid. This is currently guaranteed by the single-CPU early boot path.
    pub(crate) unsafe fn capture_from_limine(
        limine_base_revision: u64,
        stack_start: u64,
        stack_end: u64,
    ) -> Result<Self, BootInfoCaptureError> {
        let already_captured = unsafe { ptr::addr_of!(BOOT_INFO_CAPTURED).read_volatile() };
        if already_captured {
            return Err(BootInfoCaptureError::SnapshotAlreadyCaptured);
        }

        // These adapters validate all response pointers and nested memory-map
        // entries. Their pointer-bearing values remain local to this function.
        let memory_map = unsafe { LimineMemoryMap::from_handoff() }
            .map_err(|error| BootInfoCaptureError::MemoryMapResponse(error.as_str()))?;
        report_bootstrap_stack_checkpoint("boot_info_memory_map_validated", stack_start, stack_end);
        let hhdm = unsafe { LimineHhdm::from_handoff() }
            .map_err(|error| BootInfoCaptureError::HhdmResponse(error.as_str()))?;

        report_bootstrap_stack_checkpoint("boot_info_hhdm_validated", stack_start, stack_end);

        let hhdm_offset = hhdm.offset();
        let storage_ptr = ptr::addr_of_mut!(BOOT_INFO_STORAGE).cast::<BootInfoStorage>();
        let memory_region_storage_ptr = unsafe {
            ptr::addr_of_mut!((*storage_ptr).memory_regions).cast::<MaybeUninit<MemoryRegion>>()
        };
        let copied_count = {
            // SAFETY: the one-shot guard above and single-CPU early-boot
            // contract ensure this is the only mutable access to the BSS storage.
            let destination = unsafe {
                slice::from_raw_parts_mut(memory_region_storage_ptr, MAX_BOOT_MEMORY_REGIONS)
            };
            copy_memory_regions(&memory_map, destination)?
        };
        report_bootstrap_stack_checkpoint("boot_info_regions_copied", stack_start, stack_end);

        // ACPI is optional for the current boot path. A missing or malformed
        // RSDP is retained as an explicit unavailable state; it never enables
        // APIC access or changes the interrupt-disabled boot contract.
        let acpi = unsafe {
            acpi::capture_from_limine(
                limine_base_revision,
                hhdm_offset,
                &memory_map,
                stack_start,
                stack_end,
            )
        };
        report_bootstrap_stack_checkpoint(
            "boot_info_acpi_snapshot_captured",
            stack_start,
            stack_end,
        );

        // SAFETY: no memory has been reclaimed and Limine's page tables
        // are still active. No display pointers escape this call.
        let shown = unsafe {
            super::limine::framebuffer::show(
                &memory_map,
                hhdm_offset,
                matches!(acpi, AcpiDiscovery::Available(_)),
            )
        };
        crate::arch::x86_64::debugcon::write_str(if shown.is_some() {
            "[DEBUG] ZYROS_BOOT_PANEL_DRAWN\r\n"
        } else {
            "[DEBUG] ZYROS_BOOT_PANEL_SKIPPED\r\n"
        });

        // The request fields themselves also contain response pointers. Clear
        // them after copying so the kernel image retains no bootloader pointer.
        if !unsafe { super::limine::clear_consumed_response_pointers() } {
            return Err(BootInfoCaptureError::ResponsePointersNotCleared);
        }

        report_bootstrap_stack_checkpoint(
            "boot_info_response_pointers_cleared",
            stack_start,
            stack_end,
        );

        // The pointer-bearing Limine adapter is not stored in the returned
        // snapshot; its local lifetime ends when this function returns. Move
        // the bounded RSDP/root catalog into the reserved BootInfo BSS object.
        // The larger MADT/FADT platform snapshot is stored separately by the
        // ACPI module so PMM/domain values never carry it inline.
        unsafe {
            ptr::addr_of_mut!((*storage_ptr).acpi).write(MaybeUninit::new(acpi));
        }

        // Publish the immutable snapshot only after the complete copy,
        // ACPI-storage write and response-pointer clearing all succeed.
        unsafe {
            ptr::addr_of_mut!(BOOT_INFO_CAPTURED).write_volatile(true);
        }
        let memory_regions = unsafe {
            slice::from_raw_parts(
                memory_region_storage_ptr.cast::<MemoryRegion>(),
                copied_count,
            )
        };
        let acpi = unsafe { &*ptr::addr_of!((*storage_ptr).acpi).cast::<AcpiDiscovery>() };

        let snapshot = Self {
            memory_regions,
            hhdm_offset,
            acpi,
        };
        report_bootstrap_stack_checkpoint("boot_info_snapshot_published", stack_start, stack_end);
        Ok(snapshot)
    }

    /// Borrow the immutable, kernel-owned normalized memory-map snapshot.
    /// This does not clone the boot snapshot or retain any Limine response
    /// pointer; the returned slice refers to static ZyrOS storage.
    pub const fn memory_regions(&self) -> &'static [MemoryRegion] {
        self.memory_regions
    }

    pub const fn memory_region_count(&self) -> usize {
        self.memory_regions.len()
    }

    /// Return the HHDM offset copied from the validated Limine response.
    pub const fn hhdm_offset(&self) -> u64 {
        self.hhdm_offset
    }

    /// Borrow the ACPI RSDP/root discovery result without copying its bounded
    /// table catalog or separately stored platform snapshot.
    pub const fn acpi_discovery(&self) -> &AcpiDiscovery {
        self.acpi
    }

    /// Return the virtual byte range of the complete kernel-owned snapshot
    /// backing store, including the normalized memory map, compact ACPI
    /// discovery object and unused memory-map capacity. The separate ACPI
    /// platform-table workspace is reserved as part of the Kernel image. The caller must translate and reserve every
    /// touched physical page before enabling allocation.
    pub(crate) fn storage_virtual_range() -> (u64, u64) {
        (
            ptr::addr_of!(BOOT_INFO_STORAGE) as u64,
            core::mem::size_of::<BootInfoStorage>() as u64,
        )
    }
}

impl MemoryRegionSource for BootInfoSnapshot {
    fn region_count(&self) -> usize {
        self.memory_regions.len()
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        self.memory_regions.get(index).copied()
    }
}

/// Copy and revalidate a normalized source into caller-owned storage.
///
/// This helper is source-neutral so the copy contract can be tested without
/// constructing fake Limine pointers or relying on a bootloader environment.
fn copy_memory_regions<S: MemoryRegionSource + ?Sized>(
    source: &S,
    destination: &mut [MaybeUninit<MemoryRegion>],
) -> Result<usize, BootInfoCaptureError> {
    let count = source.region_count();
    if count == 0 {
        return Err(BootInfoCaptureError::EmptyMemoryMap);
    }
    if count > destination.len() {
        return Err(BootInfoCaptureError::TooManyMemoryRegions);
    }

    let mut previous_end = 0u64;
    for index in 0..count {
        let region = source
            .region_at(index)
            .ok_or(BootInfoCaptureError::MissingMemoryRegion)?;
        if region.length == 0 {
            return Err(BootInfoCaptureError::EmptyMemoryRegion);
        }

        let end = region
            .base
            .checked_add(region.length)
            .ok_or(BootInfoCaptureError::AddressOverflow)?;
        if index > 0 && region.base < previous_end {
            return Err(BootInfoCaptureError::UnsortedOrOverlappingRegions);
        }

        destination[index].write(region);
        previous_end = end;
    }

    Ok(count)
}

struct SliceMemoryRegionSource<'a> {
    regions: &'a [MemoryRegion],
}

impl<'a> MemoryRegionSource for SliceMemoryRegionSource<'a> {
    fn region_count(&self) -> usize {
        self.regions.len()
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        self.regions.get(index).copied()
    }
}

/// Exercise the snapshot copy contract with synthetic, source-neutral inputs.
pub fn test_snapshot_copy_contract() -> bool {
    let source_regions = [
        MemoryRegion {
            base: 0x1000,
            length: 0x2000,
            kind: MemoryRegionKind::Usable,
        },
        MemoryRegion {
            base: 0x4000,
            length: 0x1000,
            kind: MemoryRegionKind::BootloaderReclaimable,
        },
        MemoryRegion {
            base: 0x8000,
            length: 0x1000,
            kind: MemoryRegionKind::Unknown(77),
        },
    ];
    let source = SliceMemoryRegionSource {
        regions: &source_regions,
    };
    let mut destination = [MaybeUninit::<MemoryRegion>::uninit(); 3];
    let copied = match copy_memory_regions(&source, &mut destination) {
        Ok(count) => count,
        Err(_) => return false,
    };
    if copied != source_regions.len() {
        return false;
    }
    for index in 0..copied {
        if unsafe { destination[index].assume_init_read() } != source_regions[index] {
            return false;
        }
    }

    let sentinel = MemoryRegion {
        base: 0xdead_0000,
        length: 0x1000,
        kind: MemoryRegionKind::Reserved,
    };
    let mut undersized = [MaybeUninit::new(sentinel); 2];
    if copy_memory_regions(&source, &mut undersized)
        != Err(BootInfoCaptureError::TooManyMemoryRegions)
    {
        return false;
    }
    if unsafe { undersized[0].assume_init_read() } != sentinel
        || unsafe { undersized[1].assume_init_read() } != sentinel
    {
        return false;
    }

    let empty_region = [MemoryRegion {
        base: 0x1000,
        length: 0,
        kind: MemoryRegionKind::Usable,
    }];
    let empty_source = SliceMemoryRegionSource {
        regions: &empty_region,
    };
    if copy_memory_regions(&empty_source, &mut destination)
        != Err(BootInfoCaptureError::EmptyMemoryRegion)
    {
        return false;
    }

    let overflow_region = [MemoryRegion {
        base: u64::MAX - 0x7ff,
        length: 0x1000,
        kind: MemoryRegionKind::Reserved,
    }];
    let overflow_source = SliceMemoryRegionSource {
        regions: &overflow_region,
    };
    if copy_memory_regions(&overflow_source, &mut destination)
        != Err(BootInfoCaptureError::AddressOverflow)
    {
        return false;
    }

    let overlapping_regions = [
        MemoryRegion {
            base: 0x1000,
            length: 0x3000,
            kind: MemoryRegionKind::Usable,
        },
        MemoryRegion {
            base: 0x3000,
            length: 0x1000,
            kind: MemoryRegionKind::Reserved,
        },
    ];
    let overlapping_source = SliceMemoryRegionSource {
        regions: &overlapping_regions,
    };
    if copy_memory_regions(&overlapping_source, &mut destination)
        != Err(BootInfoCaptureError::UnsortedOrOverlappingRegions)
    {
        return false;
    }

    true
}
