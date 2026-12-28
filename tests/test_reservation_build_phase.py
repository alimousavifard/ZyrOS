#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04B2B2 typed reservation-construction phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
RESERVATION_BUILD = (
    ROOT / "src" / "boot" / "orchestrator" / "reservation_build.rs"
)
WORKSPACES = ROOT / "src" / "boot" / "workspaces.rs"


class ReservationBuildPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = RESERVATION_BUILD.read_text(encoding="utf-8")
        self.inventory = (
            ROOT / "src" / "boot" / "orchestrator" / "critical_mapping_inventory.rs"
        ).read_text(encoding="utf-8")
        self.workspaces = WORKSPACES.read_text(encoding="utf-8")

    def test_builder_is_registered_and_called_after_machine_and_descriptor_capture(self) -> None:
        self.assertIn("mod reservation_build;", self.orchestrator)
        inventory = self.orchestrator.index(
            "machine_inventory::audit_active_page_table_ownership_and_hhdm("
        )
        descriptor = self.orchestrator.index(
            "descriptor_state::capture(&page_table_inspector)"
        )
        descriptor_checkpoint = self.orchestrator.index(
            '"post_descriptor_state_capture"'
        )
        builder = self.orchestrator.index("reservation_build::build(")
        coverage = self.orchestrator.index("reservation_state::audit_coverage(")
        self.assertLess(inventory, descriptor)
        self.assertLess(descriptor, descriptor_checkpoint)
        self.assertLess(descriptor_checkpoint, builder)
        self.assertLess(builder, coverage)

    def test_builder_initializes_the_existing_one_shot_bss_registry(self) -> None:
        self.assertIn("ZYROS_MEMORY_RESERVATION_STORAGE", self.workspaces)
        self.assertIn("reservation_slots: &'static mut [MaybeUninit<MemoryReservationSlot>]", self.workspaces)
        self.assertIn("slots: &'slots mut [MaybeUninit<MemoryReservationSlot>]", self.phase)
        self.assertIn("MemoryReservationRegistry::new_uninit(slots)", self.phase)
        self.assertIn("slots: reservation_slots", self.orchestrator)
        self.assertNotIn("MemoryReservationRegistry::new_uninit(", self.orchestrator)

    def test_typed_inputs_cover_all_original_reservation_sources(self) -> None:
        for field in (
            "inspector: &'phase PageTableInspector<'direct_map>",
            "boot_info: &'phase BootInfoSnapshot",
            "kernel_image_layout: &'phase KernelImageLayout",
            "active_page_table_records: &'phase [PageTableFrameRecord]",
            "runtime_objects: RuntimeObjectRanges",
            "allocator_metadata: AllocatorMetadataRanges",
            "early_stack_start: u64",
            "early_stack_end: u64",
        ):
            self.assertIn(field, self.phase)
        for range_name in ("idt", "gdt", "task_state_segment"):
            self.assertIn(range_name, self.phase)
        for range_name in ("primary", "restored", "buddy_fallback"):
            self.assertIn(range_name, self.phase)

    def test_kernel_snapshot_and_active_table_reservations_keep_original_order(self) -> None:
        calls = (
            "for page in kernel_image_layout.pages()",
            "BootInfoSnapshot::storage_virtual_range()",
            "for record in active_page_table_records",
            '"post_kernel_reservation_set"',
            "runtime_objects.idt",
            "runtime_objects.gdt",
            "runtime_objects.task_state_segment",
            '"post_runtime_object_reservations"',
            "allocator_metadata.primary",
            "allocator_metadata.restored",
            "allocator_metadata.buddy_fallback",
            '"post_allocator_metadata_reservations"',
        )
        positions = [self.phase.index(call) for call in calls]
        self.assertEqual(positions, sorted(positions))

    def test_kernel_and_bootstrap_pages_keep_distinct_kinds_and_kernel_ownership(self) -> None:
        self.assertIn("KernelImageSegmentKind::BootstrapStack", self.phase)
        self.assertIn("MemoryReservationKind::BootstrapStack", self.phase)
        self.assertIn("MemoryReservationKind::KernelImage", self.phase)
        self.assertIn("MemoryReservationOwner::Kernel", self.phase)
        self.assertIn("ReservationLifetime::Permanent", self.phase)

    def test_active_page_table_owner_resolution_preserves_nested_same_owner_claims(self) -> None:
        overlap = self.phase.index("owner_for_overlapping_range(")
        classify = self.phase.index("memory_inventory::owner_for_physical_range(", overlap)
        reserve = self.phase.index("MemoryReservationKind::ActivePageTable", classify)
        self.assertLess(overlap, classify)
        self.assertLess(classify, reserve)
        self.assertIn("ReservationLifetime::UntilActiveAddressSpaceRetired", self.phase)
        self.assertIn("Active page-table owner classification", self.phase)
        self.assertIn("Active page-table reservation", self.phase)

    def test_runtime_objects_and_allocator_metadata_preserve_kind_owner_lifetime(self) -> None:
        self.assertIn("MemoryReservationKind::DescriptorTable", self.phase)
        self.assertIn("runtime_objects.idt", self.phase)
        self.assertIn("ReservationLifetime::Permanent", self.phase)
        self.assertIn("runtime_objects.gdt", self.phase)
        self.assertIn("ReservationLifetime::UntilReplaced", self.phase)
        self.assertIn("MemoryReservationKind::TaskStateSegment", self.phase)
        for range_name in ("primary", "restored", "buddy_fallback"):
            self.assertIn(f"allocator_metadata.{range_name}", self.phase)
        self.assertIn("MemoryReservationKind::AllocatorMetadata", self.phase)

    def test_builder_returns_registry_and_all_original_reporting_counters(self) -> None:
        self.assertIn("pub(super) registry: MemoryReservationRegistry<'slots>", self.phase)
        for counter in (
            "kernel_image_reserved_pages",
            "bootstrap_stack_reserved_pages",
            "snapshot_reserved_pages",
            "active_page_table_reserved_frames",
            "allocator_metadata_reserved_pages",
            "restored_allocator_metadata_reserved_pages",
            "buddy_fallback_allocator_metadata_reserved_pages",
            "idt_reserved_pages",
            "gdt_reserved_pages",
            "task_state_segment_reserved_pages",
        ):
            self.assertIn(counter, self.phase)
            self.assertIn(f"reservation_report.{counter}", self.orchestrator)

    def test_snapshot_dependency_range_is_returned_for_critical_mapping(self) -> None:
        self.assertIn("pub(super) snapshot_dependency_range: VirtualRange", self.phase)
        self.assertIn("snapshot_dependency_range: VirtualRange::new(", self.phase)
        self.assertIn(
            "let snapshot_virtual_start = snapshot_dependency_range.start();",
            self.orchestrator,
        )
        self.assertIn(
            "let snapshot_byte_length = snapshot_dependency_range.byte_length();",
            self.orchestrator,
        )
        self.assertIn('"boot snapshot dependency range"', self.inventory)
        self.assertIn("boot_snapshot: reservation_build::VirtualRange::new(", self.orchestrator)
        self.assertLess(
            self.orchestrator.index("let snapshot_virtual_start = snapshot_dependency_range."),
            self.orchestrator.index("critical_mapping_inventory::build("),
        )

    def test_fail_closed_error_context_and_stack_checkpoints_are_preserved(self) -> None:
        self.assertIn("ZYROS_MEMORY_RESERVATIONS_FAILED", self.orchestrator)
        for checkpoint in (
            '"post_kernel_reservation_set"',
            '"post_runtime_object_reservations"',
            '"post_allocator_metadata_reservations"',
        ):
            self.assertEqual(self.phase.count(checkpoint), 1)
        self.assertIn("ReservationBuildError", self.phase)
        self.assertIn("error.context()", self.orchestrator)
        self.assertIn("error.detail()", self.orchestrator)
        self.assertIn("#[inline(never)]", self.phase)

    def test_builder_does_not_allocate_or_mutate_page_tables_or_allocator_ownership(self) -> None:
        for forbidden in (
            "Vec<",
            "Box<",
            "write_page_table",
            "set_page_table",
            "PhysicalFrameAllocator",
            "BootloaderReclaimMap::prepare",
            "PhysicalMemoryDomain::claim_exclusive",
        ):
            self.assertNotIn(forbidden, self.phase)


if __name__ == "__main__":
    unittest.main()
