#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04D2 critical mapping inventory phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "critical_mapping_inventory.rs"


class CriticalMappingInventoryPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")

    def test_critical_mapping_inventory_module_is_registered_in_canonical_order(self) -> None:
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("critical_mapping_inventory", module_names)

    def test_inventory_build_stays_after_candidate_table_checkpoint_and_before_audits(self) -> None:
        checkpoint = self.orchestrator.index('"post_candidate_table_pool_init"')
        call = self.orchestrator.index("critical_mapping_inventory::build(")
        alias_audit = self.orchestrator.index("audit_hhdm_alias_policy(")
        self.assertLess(checkpoint, call)
        self.assertLess(call, alias_audit)
        self.assertIn("let critical_mappings = critical_mapping_inventory.mappings;", self.orchestrator)

    def test_typed_inputs_borrow_the_existing_workspace_and_inventory_sources(self) -> None:
        for field in (
            "workspace: &'a mut [CriticalMapping]",
            "kernel_image_layout: &'a KernelImageLayout",
            "active_page_table_records: &'a [PageTableFrameRecord]",
            "boot_memory_regions: &'a [MemoryRegion]",
            "runtime_objects: RuntimeObjectRanges",
            "allocator_metadata: AllocatorMetadataRanges",
        ):
            self.assertIn(field, self.phase)
        self.assertIn("CriticalMappingInventoryEvidence<'a>", self.phase)
        self.assertIn("mappings: &'a [CriticalMapping]", self.phase)
        self.assertIn("kernel_image_pages_planned: u64", self.phase)

    def test_kernel_image_segments_keep_the_original_role_classification(self) -> None:
        expected = (
            "KernelImageSegmentKind::Text => CriticalMappingRole::KernelCode",
            "KernelImageSegmentKind::BootRequests => CriticalMappingRole::KernelBootRequests",
            "KernelImageSegmentKind::ReadOnlyData => CriticalMappingRole::KernelReadOnlyData",
            "KernelImageSegmentKind::WritableData => CriticalMappingRole::KernelWritableData",
            "KernelImageSegmentKind::BootstrapStack => CriticalMappingRole::KernelStack",
        )
        positions = [self.phase.index(item) for item in expected]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("kernel_image_pages_planned != kernel_image_total_pages", self.phase)
        self.assertIn("Kernel-image page iterator disagrees with active audit count", self.phase)

    def test_runtime_sentinels_are_page_deduplicated_without_changing_roles(self) -> None:
        self.assertIn("let additional_critical_mappings = [", self.phase)
        self.assertIn("kernel_entry_address", self.phase)
        self.assertIn("exception_dispatch_address", self.phase)
        self.assertIn("previous_stack_byte", self.phase)
        self.assertIn("let page = additional.virtual_address().value() & !0xfff;", self.phase)
        self.assertIn("if existing.virtual_address().value() & !0xfff == page", self.phase)

    def test_non_allocatable_active_page_table_frames_keep_explicit_hhdm_dependencies(self) -> None:
        self.assertIn("for record in active_page_table_records", self.phase)
        self.assertIn("MemoryRegionKind::Usable", self.phase)
        self.assertIn("MemoryRegionKind::BootloaderReclaimable", self.phase)
        self.assertIn("MemoryRegionKind::ReclaimedBootloader", self.phase)
        self.assertIn(".checked_add(region.length)", self.phase)
        self.assertIn("hhdm_offset.checked_add(physical)", self.phase)
        self.assertIn("CriticalMappingRole::ActivePageTable", self.phase)

    def test_descriptor_snapshot_and_allocator_ranges_keep_original_order_and_roles(self) -> None:
        ordered = (
            '"IDT dependency range"',
            '"GDT dependency range"',
            '"TSS dependency range"',
            '"boot snapshot dependency range"',
            '"physical allocator object dependency range"',
            '"allocator metadata workspace dependency range"',
            '"restored allocator metadata workspace dependency range"',
            '"Buddy-fallback allocator metadata workspace dependency range"',
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("CriticalMappingRole::InterruptDescriptorTable", self.phase)
        self.assertIn("CriticalMappingRole::GlobalDescriptorTable", self.phase)
        self.assertIn("CriticalMappingRole::TaskStateSegment", self.phase)
        self.assertIn("CriticalMappingRole::KernelWritableData", self.phase)
        self.assertIn("CriticalMappingRole::KernelStack", self.phase)

    def test_workspace_overflow_and_address_overflow_keep_fail_closed_markers(self) -> None:
        self.assertIn("Complete kernel-image mapping workspace is too small", self.phase)
        self.assertIn("Complete critical mapping workspace is too small", self.phase)
        self.assertIn("ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED", self.phase)
        self.assertIn("Active page-table HHDM dependency address overflowed", self.phase)
        self.assertIn("ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED", self.phase)
        self.assertIn("append_critical_range_or_halt(", self.phase)

    def test_inventory_is_bounded_and_does_not_mutate_paging_or_allocator_state(self) -> None:
        self.assertIn("#[inline(never)]", self.phase)
        self.assertIn("workspace.fill(empty_mapping);", self.phase)
        self.assertIn("&workspace[..critical_mapping_count]", self.phase)
        for forbidden in (
            "PhysicalFrameAllocator",
            "DetachedPageTable",
            "write_cr3",
            "invlpg",
            "tlb::",
            "write_page_table",
            "set_page_table",
            "Vec<",
            "Box<",
            "alloc::",
            "std::",
        ):
            self.assertNotIn(forbidden, self.phase)

    def test_mapping_population_and_hhdm_alias_audit_remain_after_inventory(self) -> None:
        call = self.orchestrator.index("critical_mapping_inventory::build(")
        alias_audit = self.orchestrator.index("audit_hhdm_alias_policy(", call)
        populate = self.orchestrator.index("populate_critical_mappings(", alias_audit)
        self.assertLess(call, alias_audit)
        self.assertLess(alias_audit, populate)
        self.assertIn("candidate_page_table::initialize(", self.orchestrator)
        self.assertIn("candidate_hhdm::prepare(", self.orchestrator)
        self.assertNotIn("populate_allocatable_hhdm(", self.orchestrator)
        self.assertNotIn("audit_buddy_hhdm_admission(", self.orchestrator)


if __name__ == "__main__":
    unittest.main()
