// SPDX-License-Identifier: MIT OR Apache-2.0
//! Construct the fixed-capacity physical reservation ledger for early boot.
//!
//! This phase owns reservation insertion only. The BSS workspace remains
//! supplied by the one-shot BootWorkspaces lease; this module neither allocates
//! storage nor changes page tables or allocator ownership.

use core::mem::MaybeUninit;

use crate::arch::x86_64::{
    kernel_image::{KernelImageLayout, KernelImageSegmentKind},
    memory_inventory,
    paging_inspect::{PageTableFrameRecord, PageTableInspector},
};
use crate::boot::{
    diagnostics::report_bootstrap_stack_checkpoint,
    reservations::{reserve_runtime_object_range, reserve_virtual_range},
    BootInfoSnapshot,
};
use crate::memory::{
    MemoryReservationKind, MemoryReservationOwner, MemoryReservationRegistry,
    MemoryReservationSlot, ReservationLifetime,
};

/// A validated-by-consumer virtual byte range used to identify a live object.
#[derive(Clone, Copy)]
pub(super) struct VirtualRange {
    start: u64,
    byte_length: u64,
}

impl VirtualRange {
    pub(super) const fn new(start: u64, byte_length: u64) -> Self {
        Self { start, byte_length }
    }

    pub(super) const fn start(self) -> u64 {
        self.start
    }

    pub(super) const fn byte_length(self) -> u64 {
        self.byte_length
    }
}

/// Runtime descriptor objects whose backing pages must remain reserved.
pub(super) struct RuntimeObjectRanges {
    pub(super) idt: VirtualRange,
    pub(super) gdt: VirtualRange,
    pub(super) task_state_segment: Option<VirtualRange>,
}

/// The three separately-owned PMM metadata workspaces.
pub(super) struct AllocatorMetadataRanges {
    pub(super) primary: VirtualRange,
    pub(super) restored: VirtualRange,
    pub(super) buddy_fallback: VirtualRange,
}

/// Complete inputs for building the boot-time physical ownership ledger.
pub(super) struct ReservationBuildInputs<'slots, 'phase, 'direct_map> {
    pub(super) slots: &'slots mut [MaybeUninit<MemoryReservationSlot>],
    pub(super) inspector: &'phase PageTableInspector<'direct_map>,
    pub(super) boot_info: &'phase BootInfoSnapshot,
    pub(super) kernel_image_layout: &'phase KernelImageLayout,
    pub(super) active_page_table_records: &'phase [PageTableFrameRecord],
    pub(super) runtime_objects: RuntimeObjectRanges,
    pub(super) allocator_metadata: AllocatorMetadataRanges,
    pub(super) early_stack_start: u64,
    pub(super) early_stack_end: u64,
}

/// Stable counters emitted by the orchestrator after construction succeeds.
pub(super) struct ReservationBuildReport {
    pub(super) snapshot_virtual_start: u64,
    pub(super) snapshot_byte_length: u64,
    pub(super) kernel_image_reserved_pages: u64,
    pub(super) bootstrap_stack_reserved_pages: u64,
    pub(super) snapshot_reserved_pages: u64,
    pub(super) active_page_table_reserved_frames: u64,
    pub(super) allocator_metadata_reserved_pages: u64,
    pub(super) restored_allocator_metadata_reserved_pages: u64,
    pub(super) buddy_fallback_allocator_metadata_reserved_pages: u64,
    pub(super) idt_reserved_pages: u64,
    pub(super) gdt_reserved_pages: u64,
    pub(super) task_state_segment_reserved_pages: u64,
}

/// The constructed registry and its immutable reporting counters.
pub(super) struct ReservationBuildEvidence<'slots> {
    pub(super) registry: MemoryReservationRegistry<'slots>,
    pub(super) report: ReservationBuildReport,
    pub(super) snapshot_dependency_range: VirtualRange,
}

/// A fail-closed reservation-construction error with stable diagnostic context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReservationBuildError {
    context: &'static str,
    detail: Option<&'static str>,
}

impl ReservationBuildError {
    const fn new(context: &'static str, detail: Option<&'static str>) -> Self {
        Self { context, detail }
    }

    pub(super) const fn context(self) -> &'static str {
        self.context
    }

    pub(super) const fn detail(self) -> Option<&'static str> {
        self.detail
    }
}

/// Build all boot-time physical reservations in their established insertion order.
///
/// The function is non-inlined so reservation insertion and its local counters
/// remain in a separate stack frame. It preserves same-owner nested claims,
/// owner inference, fixed BSS capacity, and the original phase checkpoints.
#[inline(never)]
pub(super) fn build<'slots, 'phase, 'direct_map>(
    inputs: ReservationBuildInputs<'slots, 'phase, 'direct_map>,
) -> Result<ReservationBuildEvidence<'slots>, ReservationBuildError> {
    let ReservationBuildInputs {
        slots,
        inspector,
        boot_info,
        kernel_image_layout,
        active_page_table_records,
        runtime_objects,
        allocator_metadata,
        early_stack_start,
        early_stack_end,
    } = inputs;

    // The one-shot workspace lease supplies the existing dedicated BSS slots.
    // The storage itself is covered by the writable kernel-image reservations
    // inserted first in this phase. Initialization writes every slot before use.
    let mut registry = MemoryReservationRegistry::new_uninit(slots);

    let mut kernel_image_reserved_pages = 0u64;
    let mut bootstrap_stack_reserved_pages = 0u64;
    for page in kernel_image_layout.pages() {
        let is_bootstrap_stack = page.kind() == KernelImageSegmentKind::BootstrapStack;
        let kind = if is_bootstrap_stack {
            MemoryReservationKind::BootstrapStack
        } else {
            MemoryReservationKind::KernelImage
        };
        let reserved = reserve_virtual_range(
            inspector,
            &mut registry,
            page.virtual_address().value(),
            4096,
            kind,
            MemoryReservationOwner::Kernel,
            ReservationLifetime::Permanent,
        )
        .map_err(|detail| {
            ReservationBuildError::new("Kernel image physical reservation", Some(detail))
        })?;
        let counter = if is_bootstrap_stack {
            &mut bootstrap_stack_reserved_pages
        } else {
            &mut kernel_image_reserved_pages
        };
        *counter = (*counter)
            .checked_add(reserved)
            .ok_or(ReservationBuildError::new(
                "Kernel image reservation counter overflow.",
                None,
            ))?;
    }

    let (snapshot_virtual_start, snapshot_byte_length) = BootInfoSnapshot::storage_virtual_range();
    let snapshot_reserved_pages = reserve_virtual_range(
        inspector,
        &mut registry,
        snapshot_virtual_start,
        snapshot_byte_length,
        MemoryReservationKind::BootInfoSnapshot,
        MemoryReservationOwner::Kernel,
        ReservationLifetime::Permanent,
    )
    .map_err(|detail| {
        ReservationBuildError::new("Boot snapshot physical reservation", Some(detail))
    })?;

    let mut active_page_table_reserved_frames = 0u64;
    for record in active_page_table_records {
        let physical_page = record.physical_address();
        let owner = match registry
            .owner_for_overlapping_range(physical_page, crate::arch::x86_64::BASE_PAGE_SIZE)
        {
            Some(owner) => owner,
            None => memory_inventory::owner_for_physical_range(
                boot_info,
                physical_page,
                crate::arch::x86_64::BASE_PAGE_SIZE,
            )
            .map_err(|error| {
                ReservationBuildError::new(
                    "Active page-table owner classification",
                    Some(error.as_str()),
                )
            })?,
        };
        registry
            .reserve(
                physical_page,
                crate::arch::x86_64::BASE_PAGE_SIZE,
                MemoryReservationKind::ActivePageTable,
                owner,
                ReservationLifetime::UntilActiveAddressSpaceRetired,
            )
            .map_err(|error| {
                ReservationBuildError::new("Active page-table reservation", Some(error.as_str()))
            })?;
        active_page_table_reserved_frames = active_page_table_reserved_frames
            .checked_add(1)
            .ok_or(ReservationBuildError::new(
                "Active page-table reservation counter overflow.",
                None,
            ))?;
    }

    report_bootstrap_stack_checkpoint(
        "post_kernel_reservation_set",
        early_stack_start,
        early_stack_end,
    );

    let idt_reserved_pages = reserve_runtime_object_range(
        inspector,
        &mut registry,
        boot_info,
        runtime_objects.idt.start,
        runtime_objects.idt.byte_length,
        MemoryReservationKind::DescriptorTable,
        ReservationLifetime::Permanent,
    )
    .map_err(|detail| ReservationBuildError::new("IDT reservation", Some(detail)))?;

    let gdt_reserved_pages = reserve_runtime_object_range(
        inspector,
        &mut registry,
        boot_info,
        runtime_objects.gdt.start,
        runtime_objects.gdt.byte_length,
        MemoryReservationKind::DescriptorTable,
        ReservationLifetime::UntilReplaced,
    )
    .map_err(|detail| ReservationBuildError::new("GDT reservation", Some(detail)))?;

    let task_state_segment_reserved_pages = match runtime_objects.task_state_segment {
        Some(range) => reserve_runtime_object_range(
            inspector,
            &mut registry,
            boot_info,
            range.start,
            range.byte_length,
            MemoryReservationKind::TaskStateSegment,
            ReservationLifetime::UntilReplaced,
        )
        .map_err(|detail| ReservationBuildError::new("Active TSS reservation", Some(detail)))?,
        None => 0,
    };

    report_bootstrap_stack_checkpoint(
        "post_runtime_object_reservations",
        early_stack_start,
        early_stack_end,
    );

    let allocator_metadata_reserved_pages = reserve_virtual_range(
        inspector,
        &mut registry,
        allocator_metadata.primary.start,
        allocator_metadata.primary.byte_length,
        MemoryReservationKind::AllocatorMetadata,
        MemoryReservationOwner::Kernel,
        ReservationLifetime::Permanent,
    )
    .map_err(|detail| {
        ReservationBuildError::new("Allocator metadata physical reservation", Some(detail))
    })?;

    let restored_allocator_metadata_reserved_pages = reserve_virtual_range(
        inspector,
        &mut registry,
        allocator_metadata.restored.start,
        allocator_metadata.restored.byte_length,
        MemoryReservationKind::AllocatorMetadata,
        MemoryReservationOwner::Kernel,
        ReservationLifetime::Permanent,
    )
    .map_err(|detail| {
        ReservationBuildError::new(
            "Restored allocator metadata physical reservation",
            Some(detail),
        )
    })?;

    let buddy_fallback_allocator_metadata_reserved_pages = reserve_virtual_range(
        inspector,
        &mut registry,
        allocator_metadata.buddy_fallback.start,
        allocator_metadata.buddy_fallback.byte_length,
        MemoryReservationKind::AllocatorMetadata,
        MemoryReservationOwner::Kernel,
        ReservationLifetime::Permanent,
    )
    .map_err(|detail| {
        ReservationBuildError::new(
            "Buddy-fallback allocator metadata physical reservation",
            Some(detail),
        )
    })?;

    report_bootstrap_stack_checkpoint(
        "post_allocator_metadata_reservations",
        early_stack_start,
        early_stack_end,
    );

    Ok(ReservationBuildEvidence {
        registry,
        report: ReservationBuildReport {
            kernel_image_reserved_pages,
            bootstrap_stack_reserved_pages,
            snapshot_reserved_pages,
            active_page_table_reserved_frames,
            allocator_metadata_reserved_pages,
            restored_allocator_metadata_reserved_pages,
            buddy_fallback_allocator_metadata_reserved_pages,
            idt_reserved_pages,
            gdt_reserved_pages,
            task_state_segment_reserved_pages,
        },
        snapshot_dependency_range: VirtualRange::new(
            snapshot_virtual_start,
            snapshot_byte_length,
        ),
    })
}
