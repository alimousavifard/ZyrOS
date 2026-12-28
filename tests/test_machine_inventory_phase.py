#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the read-only K-04B1 machine-inventory extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
MACHINE_INVENTORY = (
    ROOT / "src" / "boot" / "orchestrator" / "machine_inventory.rs"
)


class MachineInventoryPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.inventory = MACHINE_INVENTORY.read_text(encoding="utf-8")

    def test_machine_inventory_module_is_registered_and_called_in_order(self) -> None:
        self.assertIn("mod machine_inventory;", self.orchestrator)
        calls = (
            "machine_inventory::initialize_direct_map_view(",
            "machine_inventory::audit_active_descriptor_mappings(",
            "machine_inventory::audit_kernel_image_layout(",
            "machine_inventory::inventory_active_page_tables(",
            "machine_inventory::audit_active_page_table_ownership_and_hhdm(",
        )
        positions = [self.orchestrator.index(call) for call in calls]
        self.assertEqual(positions, sorted(positions))

    def test_direct_map_view_remains_read_only_and_configuration_checked(self) -> None:
        self.assertIn("DirectMapView::new(hhdm_offset, frame_size)", self.inventory)
        self.assertIn("direct_map.offset() != hhdm_offset", self.inventory)
        self.assertIn("direct_map.frame_size().bytes() != frame_size.bytes()", self.inventory)
        self.assertNotIn("write_page_table", self.inventory)
        self.assertNotIn("set_page_table", self.inventory)

    def test_descriptor_and_kernel_image_audits_keep_their_fail_closed_markers(self) -> None:
        self.assertIn("descriptor_tables::audit_active_mappings(page_table_inspector)", self.inventory)
        self.assertIn("ZYROS_ACTIVE_IST_MAPPING_AUDIT_FAILED", self.inventory)
        self.assertIn("ZYROS_ACTIVE_IST_MAPPING_AUDIT_PASSED", self.inventory)
        self.assertIn("KernelImageLayout::from_linker_symbols()", self.inventory)
        self.assertIn("layout.audit_active(page_table_inspector)", self.inventory)
        self.assertIn("ZYROS_KERNEL_IMAGE_AUDIT_FAILED", self.inventory)

    def test_active_page_table_inventory_keeps_capacity_root_and_duplicate_checks(self) -> None:
        self.assertIn("TableInventoryStorageFull", self.inventory)
        self.assertIn("inventory_table_frames(storage)", self.inventory)
        self.assertIn("records[0].physical_address()", self.inventory)
        self.assertIn("records[0].level()", self.inventory)
        self.assertIn("records[..index]", self.inventory)
        self.assertIn("contains an invalid record", self.inventory)
        self.assertIn("contains a duplicate frame", self.inventory)
        self.assertIn("ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED", self.inventory)

    def test_mapping_audits_return_compact_reports_without_moving_checkpoints(self) -> None:
        self.assertIn("PageTableMappingEvidence", self.inventory)
        self.assertIn("PageTableOwnershipReport", self.inventory)
        self.assertIn("DirectMapAuditReport", self.inventory)
        self.assertIn("audit_page_table_frame_ownership", self.inventory)
        self.assertIn("audit_page_table_frame_hhdm", self.inventory)
        self.assertIn("audit_boot_direct_map", self.inventory)
        self.assertIn('"post_active_page_table_inventory"', self.orchestrator)
        self.assertIn('"post_page_table_ownership_and_hhdm_audit"', self.orchestrator)
        self.assertLess(
            self.orchestrator.index("machine_inventory::inventory_active_page_tables("),
            self.orchestrator.index('"post_active_page_table_inventory"'),
        )
        self.assertLess(
            self.orchestrator.index("machine_inventory::audit_active_page_table_ownership_and_hhdm("),
            self.orchestrator.index('"post_page_table_ownership_and_hhdm_audit"'),
        )

    def test_boot_info_and_page_table_storage_remain_borrowed(self) -> None:
        signature = self.inventory[
            self.inventory.index("pub(super) fn inventory_active_page_tables"):
            self.inventory.index("/// Audit ownership and HHDM coverage")
        ]
        self.assertIn("storage: &'a mut [PageTableFrameRecord]", signature)
        self.assertIn("-> &'a [PageTableFrameRecord]", signature)
        self.assertIn("boot_info: &boot::BootInfoSnapshot", self.inventory)
        self.assertNotIn("Vec<", self.inventory)
        self.assertNotIn("Box<", self.inventory)


if __name__ == "__main__":
    unittest.main()
