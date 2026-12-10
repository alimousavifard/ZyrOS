// SPDX-License-Identifier: MIT OR Apache-2.0
//! Build the bounded critical-mapping inventory for a detached address space.
//!
//! This phase translates already-validated kernel-image and runtime dependency
//! evidence into the caller-owned fixed mapping workspace. It does not inspect
//! or mutate page tables, change permissions, allocate memory, or transfer
//! allocator ownership. The existing fail-closed diagnostics and mapping order
//! are retained at this phase boundary.

use crate::arch::x86_64::{
    activation::{CriticalMapping, CriticalMappingRole},
    kernel_image::{KernelImageLayout, KernelImageSegmentKind},
    paging_inspect::PageTableFrameRecord,
};
use crate::boot::activation::append_critical_range_or_halt;
use crate::memory::{self, MemoryRegion};

use super::reservation_build::{AllocatorMetadataRanges, RuntimeObjectRanges, VirtualRange};

/// All validated inputs required to build the critical mapping inventory.
pub(super) struct CriticalMappingInventoryInputs<'a> {
    pub(super) workspace: &'a mut [CriticalMapping],
    pub(super) kernel_image_layout: &'a KernelImageLayout,
    pub(super) kernel_image_total_pages: u64,
    pub(super) kernel_entry_address: u64,
    pub(super) exception_dispatch_address: u64,
    pub(super) previous_stack_byte: u64,
    pub(super) active_page_table_records: &'a [PageTableFrameRecord],
    pub(super) boot_memory_regions: &'a [MemoryRegion],
    pub(super) hhdm_offset: u64,
    pub(super) runtime_objects: RuntimeObjectRanges,
    pub(super) boot_snapshot: VirtualRange,
    pub(super) allocator_object: VirtualRange,
    pub(super) allocator_metadata: AllocatorMetadataRanges,
}

/// Borrowed inventory and the original linker-image page count.
pub(super) struct CriticalMappingInventoryEvidence<'a> {
    pub(super) mappings: &'a [CriticalMapping],
    pub(super) kernel_image_pages_planned: u64,
}

/// Build the complete critical mapping inventory in the existing fixed workspace.
///
/// The operation preserves the established order: linker image pages, missing
/// runtime sentinels, non-allocatable active page-table frames, descriptor/TSS
/// ranges, the BootInfo snapshot, allocator object, and the three allocator
/// metadata workspaces. Duplicate runtime pages remain represented where the
/// original builder intentionally retained them for role-policy validation.
#[inline(never)]
pub(super) fn build<'a>(
    inputs: CriticalMappingInventoryInputs<'a>,
) -> CriticalMappingInventoryEvidence<'a> {
    let CriticalMappingInventoryInputs {
        workspace,
        kernel_image_layout,
        kernel_image_total_pages,
        kernel_entry_address,
        exception_dispatch_address,
        previous_stack_byte,
        active_page_table_records,
        boot_memory_regions,
        hhdm_offset,
        runtime_objects,
        boot_snapshot,
        allocator_object,
        allocator_metadata,
    } = inputs;

    let empty_mapping = CriticalMapping::new(
        CriticalMappingRole::KernelCode,
        memory::VirtualAddress::new(0),
    );
    workspace.fill(empty_mapping);
    let mut critical_mapping_count = 0usize;

    // Expand the validated linker layout into one descriptor per image page.
    // This is bounded, allocation-free, and preserves each segment's role.
    for image_page in kernel_image_layout.pages() {
        let role = match image_page.kind() {
            KernelImageSegmentKind::Text => CriticalMappingRole::KernelCode,
            KernelImageSegmentKind::BootRequests => CriticalMappingRole::KernelBootRequests,
            KernelImageSegmentKind::ReadOnlyData => CriticalMappingRole::KernelReadOnlyData,
            KernelImageSegmentKind::WritableData => CriticalMappingRole::KernelWritableData,
            KernelImageSegmentKind::BootstrapStack => CriticalMappingRole::KernelStack,
        };

        if critical_mapping_count >= workspace.len() {
            crate::arch::x86_64::serial::write_str(
                "[FAIL] Complete kernel-image mapping workspace is too small.\r\n",
            );
            crate::arch::x86_64::debugcon::write_str(
                "[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\r\n",
            );
            crate::arch::x86_64::halt_forever();
        }

        workspace[critical_mapping_count] =
            CriticalMapping::new(role, image_page.virtual_address());
        critical_mapping_count += 1;
    }

    let kernel_image_pages_planned = critical_mapping_count as u64;
    if kernel_image_pages_planned != kernel_image_total_pages {
        crate::arch::x86_64::serial::write_str(
            "[FAIL] Kernel-image page iterator disagrees with active audit count.\r\n",
        );
        crate::arch::x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\r\n",
        );
        crate::arch::x86_64::halt_forever();
    }

    // Add non-image runtime sentinels only when their page is not already
    // represented by a linker-defined image page. The complete bootstrap stack
    // is now a dedicated linker segment with its own KernelStack role.
    let additional_critical_mappings = [
        CriticalMapping::new(
            CriticalMappingRole::KernelCode,
            memory::VirtualAddress::new(kernel_entry_address),
        ),
        CriticalMapping::new(
            CriticalMappingRole::KernelCode,
            memory::VirtualAddress::new(exception_dispatch_address),
        ),
        CriticalMapping::new(
            CriticalMappingRole::KernelStack,
            memory::VirtualAddress::new(previous_stack_byte),
        ),
    ];

    for additional in additional_critical_mappings {
        let page = additional.virtual_address().value() & !0xfff;
        let mut already_covered = false;
        for existing in &workspace[..critical_mapping_count] {
            if existing.virtual_address().value() & !0xfff == page {
                already_covered = true;
                break;
            }
        }
        if !already_covered {
            if critical_mapping_count >= workspace.len() {
                crate::arch::x86_64::serial::write_str(
                    "[FAIL] Complete critical mapping workspace is too small.\r\n",
                );
                crate::arch::x86_64::debugcon::write_str(
                    "[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\r\n",
                );
                crate::arch::x86_64::halt_forever();
            }
            workspace[critical_mapping_count] = additional;
            critical_mapping_count += 1;
        }
    }

    // The complete active page-table hierarchy may contain frames outside
    // Usable/BootloaderReclaimable RAM. Add every table frame explicitly via
    // its HHDM address; allocatable ranges are also covered by the bulk HHDM
    // builder below, while these entries cover reserved/mapped exceptions.
    for record in active_page_table_records {
        let physical = record.physical_address();
        let covered_by_allocatable_hhdm = boot_memory_regions.iter().any(|region| {
            matches!(
                region.kind,
                memory::MemoryRegionKind::Usable
                    | memory::MemoryRegionKind::BootloaderReclaimable
                    | memory::MemoryRegionKind::ReclaimedBootloader
            ) && region
                .base
                .checked_add(region.length)
                .map(|end| physical >= region.base && physical < end)
                .unwrap_or(false)
        });
        if covered_by_allocatable_hhdm {
            continue;
        }
        let table_hhdm_address = match hhdm_offset.checked_add(physical) {
            Some(address) => address,
            None => {
                crate::arch::x86_64::serial::write_str(
                    "[FAIL] Active page-table HHDM dependency address overflowed.\r\n",
                );
                crate::arch::x86_64::debugcon::write_str(
                    "[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n",
                );
                crate::arch::x86_64::halt_forever();
            }
        };
        append_critical_range_or_halt(
            workspace,
            &mut critical_mapping_count,
            CriticalMappingRole::ActivePageTable,
            table_hhdm_address,
            4096,
            "active page-table frame HHDM dependency",
        );
    }

    // Include every page touched by descriptor tables and runtime-owned
    // objects. This is intentionally range-based rather than checking only
    // first/last bytes: a future larger IDT, GDT, TSS, or metadata object must
    // not leave an unmapped middle page.
    append_critical_range_or_halt(
        workspace,
        &mut critical_mapping_count,
        CriticalMappingRole::InterruptDescriptorTable,
        runtime_objects.idt.start(),
        runtime_objects.idt.byte_length(),
        "IDT dependency range",
    );
    append_critical_range_or_halt(
        workspace,
        &mut critical_mapping_count,
        CriticalMappingRole::GlobalDescriptorTable,
        runtime_objects.gdt.start(),
        runtime_objects.gdt.byte_length(),
        "GDT dependency range",
    );
    if let Some(task_state_segment) = runtime_objects.task_state_segment {
        append_critical_range_or_halt(
            workspace,
            &mut critical_mapping_count,
            CriticalMappingRole::TaskStateSegment,
            task_state_segment.start(),
            task_state_segment.byte_length(),
            "TSS dependency range",
        );
    }
    append_critical_range_or_halt(
        workspace,
        &mut critical_mapping_count,
        CriticalMappingRole::KernelWritableData,
        boot_snapshot.start(),
        boot_snapshot.byte_length(),
        "boot snapshot dependency range",
    );
    append_critical_range_or_halt(
        workspace,
        &mut critical_mapping_count,
        CriticalMappingRole::KernelStack,
        allocator_object.start(),
        allocator_object.byte_length(),
        "physical allocator object dependency range",
    );
    append_critical_range_or_halt(
        workspace,
        &mut critical_mapping_count,
        CriticalMappingRole::KernelStack,
        allocator_metadata.primary.start(),
        allocator_metadata.primary.byte_length(),
        "allocator metadata workspace dependency range",
    );
    append_critical_range_or_halt(
        workspace,
        &mut critical_mapping_count,
        CriticalMappingRole::KernelStack,
        allocator_metadata.restored.start(),
        allocator_metadata.restored.byte_length(),
        "restored allocator metadata workspace dependency range",
    );
    append_critical_range_or_halt(
        workspace,
        &mut critical_mapping_count,
        CriticalMappingRole::KernelStack,
        allocator_metadata.buddy_fallback.start(),
        allocator_metadata.buddy_fallback.byte_length(),
        "Buddy-fallback allocator metadata workspace dependency range",
    );

    CriticalMappingInventoryEvidence {
        mappings: &workspace[..critical_mapping_count],
        kernel_image_pages_planned,
    }
}
