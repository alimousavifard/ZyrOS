// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only machine inventory evidence collected before PMM initialization.
//!
//! These helpers inspect the inherited boot environment. They do not mutate
//! page tables, reclaim memory, issue frames, or change allocator ownership.

use crate::arch::x86_64::{
    direct_map::DirectMapView,
    kernel_image::{KernelImageAuditReport, KernelImageLayout},
    memory_inventory::{DirectMapAuditReport, PageTableOwnershipReport},
    paging_inspect::{PageTableFrameRecord, PageTableInspectError, PageTableInspector},
};
use crate::{arch, boot, memory};

/// Validated linker image layout and its active-mapping audit.
pub(super) struct KernelImageEvidence {
    pub(super) layout: KernelImageLayout,
    pub(super) report: KernelImageAuditReport,
}

/// Read-only evidence for the active page-table hierarchy and its HHDM ownership.
pub(super) struct ActivePageTableEvidence<'a> {
    pub(super) records: &'a [PageTableFrameRecord],
    pub(super) ownership: PageTableOwnershipReport,
    pub(super) direct_map: DirectMapAuditReport,
}

/// Attach to the bootloader-provided HHDM without changing its mappings.
#[inline(never)]
pub(super) fn initialize_direct_map_view(
    hhdm_offset: u64,
    frame_size: memory::FrameSize,
) -> DirectMapView {
    // SAFETY: the validated Limine snapshot supplies the active HHDM offset;
    // this view only reads the mappings inherited from the bootloader.
    let direct_map = match unsafe { DirectMapView::new(hhdm_offset, frame_size) } {
        Ok(view) => view,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] x86-64 direct-map view: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_DIRECT_MAP_INIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    arch::x86_64::serial::write_str("[ OK ] x86-64 boot direct-map view initialized\r\n");
    if direct_map.offset() != hhdm_offset
        || direct_map.frame_size().bytes() != frame_size.bytes()
    {
        arch::x86_64::serial::write_str("[FAIL] Direct-map view configuration mismatch.\r\n");
        arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_DIRECT_MAP_CONFIG_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    direct_map
}

/// Verify the inherited descriptor-table and IST backing mappings are RW/NX.
#[inline(never)]
pub(super) fn audit_active_descriptor_mappings(
    page_table_inspector: &PageTableInspector<'_>,
) {
    if let Err(error) =
        arch::x86_64::descriptor_tables::audit_active_mappings(page_table_inspector)
    {
        arch::x86_64::serial::write_str("[FAIL] Active IDT/GDT/TSS/IST1 mapping audit: ");
        arch::x86_64::serial::write_str(error);
        arch::x86_64::serial::write_str("\r\n");
        arch::x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_ACTIVE_IST_MAPPING_AUDIT_FAILED\r\n",
        );
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Active IDT/GDT/TSS/IST1 backing mappings verified RW/NX\r\n",
    );
    arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_ACTIVE_IST_MAPPING_AUDIT_PASSED\r\n");
}

/// Validate the linker-defined Kernel image against the currently active tables.
#[inline(never)]
pub(super) fn audit_kernel_image_layout(
    page_table_inspector: &PageTableInspector<'_>,
) -> KernelImageEvidence {
    // SAFETY: the linked image uses the ZyrOS linker script and exports the
    // five section-boundary pairs required by KernelImageLayout.
    let layout = match unsafe { KernelImageLayout::from_linker_symbols() } {
        Ok(layout) => layout,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Kernel image linker layout: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_KERNEL_IMAGE_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let report = match layout.audit_active(page_table_inspector) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Kernel image active mapping audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_KERNEL_IMAGE_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    KernelImageEvidence { layout, report }
}

/// Compact ownership and direct-map evidence for the active page-table frames.
pub(super) struct PageTableMappingEvidence {
    pub(super) ownership: PageTableOwnershipReport,
    pub(super) direct_map: DirectMapAuditReport,
}

/// Inventory and validate the active page-table hierarchy in caller-owned storage.
#[inline(never)]
pub(super) fn inventory_active_page_tables<'a>(
    page_table_inspector: &PageTableInspector<'_>,
    storage: &'a mut [PageTableFrameRecord],
) -> &'a [PageTableFrameRecord] {
    let mut empty_page_table_storage: [PageTableFrameRecord; 0] = [];
    if page_table_inspector.inventory_table_frames(&mut empty_page_table_storage)
        != Err(PageTableInspectError::TableInventoryStorageFull)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Empty page-table inventory workspace was not rejected.\r\n",
        );
        arch::x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
        );
        arch::x86_64::halt_forever();
    }

    let active_page_table_frame_count =
        match page_table_inspector.inventory_table_frames(storage) {
            Ok(count) if count > 0 => count,
            Ok(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Active page-table inventory was empty.\r\n",
                );
                arch::x86_64::debugcon::write_str(
                    "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
                );
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Active page-table inventory: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                arch::x86_64::debugcon::write_str(
                    "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
                );
                arch::x86_64::halt_forever();
            }
        };
    let records = &storage[..active_page_table_frame_count];

    if records[0].physical_address() != page_table_inspector.root_physical_address()
        || records[0].level() != page_table_inspector.levels()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Active page-table inventory root record is inconsistent.\r\n",
        );
        arch::x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
        );
        arch::x86_64::halt_forever();
    }

    for (index, record) in records.iter().enumerate() {
        if record.physical_address() == 0
            || record.physical_address() % arch::x86_64::BASE_PAGE_SIZE != 0
            || record.level() == 0
            || record.level() > page_table_inspector.levels()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Active page-table inventory contains an invalid record.\r\n",
            );
            arch::x86_64::debugcon::write_str(
                "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
            );
            arch::x86_64::halt_forever();
        }
        if records[..index]
            .iter()
            .any(|previous| previous.physical_address() == record.physical_address())
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Active page-table inventory contains a duplicate frame.\r\n",
            );
            arch::x86_64::debugcon::write_str(
                "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
            );
            arch::x86_64::halt_forever();
        }
    }

    records
}

/// Audit ownership and HHDM coverage without changing the active hierarchy.
#[inline(never)]
pub(super) fn audit_active_page_table_ownership_and_hhdm(
    page_table_inspector: &PageTableInspector<'_>,
    boot_info: &boot::BootInfoSnapshot,
    records: &[PageTableFrameRecord],
    hhdm_offset: u64,
) -> PageTableMappingEvidence {
    let ownership =
        match arch::x86_64::memory_inventory::audit_page_table_frame_ownership(
            boot_info,
            records,
        ) {
            Ok(report) => report,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Active page-table memory ownership: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                arch::x86_64::debugcon::write_str(
                    "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
                );
                arch::x86_64::halt_forever();
            }
        };

    if let Err(error) = arch::x86_64::memory_inventory::audit_page_table_frame_hhdm(
        page_table_inspector,
        records,
        hhdm_offset,
    ) {
        arch::x86_64::serial::write_str("[FAIL] Active page-table HHDM audit: ");
        arch::x86_64::serial::write_str(error.as_str());
        arch::x86_64::serial::write_str("\r\n");
        arch::x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
        );
        arch::x86_64::halt_forever();
    }

    let direct_map =
        match arch::x86_64::memory_inventory::audit_boot_direct_map(
            page_table_inspector,
            boot_info,
            hhdm_offset,
        ) {
            Ok(report) => report,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Required HHDM range audit: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                arch::x86_64::debugcon::write_str(
                    "[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n",
                );
                arch::x86_64::halt_forever();
            }
        };

    PageTableMappingEvidence {
        ownership,
        direct_map,
    }
}
