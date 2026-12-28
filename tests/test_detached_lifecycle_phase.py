#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for K-04D5 detached lifecycle extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "detached_lifecycle.rs"


class DetachedLifecyclePhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")

    def test_phase_modules_follow_rustfmt_canonical_module_order(self) -> None:
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("buddy_experiment", module_names)
        self.assertIn("detached_lifecycle", module_names)

    def test_both_lifecycle_phases_remain_at_the_original_boot_boundaries(self) -> None:
        owned = self.orchestrator.index("detached_lifecycle::run_owned_page_table_lifecycle(")
        owned_checkpoint = self.orchestrator.index('"post_owned_page_table_lifecycle"', owned)
        registered = self.orchestrator.index(
            "detached_lifecycle::run_registered_address_space_destruction(", owned_checkpoint
        )
        registered_checkpoint = self.orchestrator.index(
            '"post_registered_address_space_destruction"', registered
        )
        buddy = self.orchestrator.index("buddy_experiment::run(", registered_checkpoint)
        self.assertLess(owned, owned_checkpoint)
        self.assertLess(owned_checkpoint, registered)
        self.assertLess(registered, registered_checkpoint)
        self.assertLess(registered_checkpoint, buddy)

    def test_phases_borrow_the_original_pmm_and_active_hhdm(self) -> None:
        self.assertIn("frame_allocator: &mut PhysicalFrameAllocator<'allocator, S>", self.phase)
        self.assertEqual(self.phase.count("direct_map: &DirectMapView"), 2)
        self.assertEqual(self.phase.count("S: MemoryRegionSource"), 2)
        self.assertIn("DetachedPageTable::new(", self.phase)
        self.assertIn("into_reclaimable_frames(frame_allocator)", self.phase)
        self.assertIn("begin_backend_destruction(frame_allocator)", self.phase)

    def test_original_lifecycle_invariants_and_fail_closed_markers_remain(self) -> None:
        for marker in (
            "ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED",
            "ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_PASSED",
            "ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED",
            "ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_PASSED",
            "MappingsRemain",
            "UnknownAddressSpace",
            "allocated_frames_before",
            "remaining_frames() != 0",
            "reclaimed_table_frames.release_all()",
        ):
            self.assertIn(marker, self.phase)

    def test_phases_are_non_inlined_and_do_not_add_heap_or_cr3_behavior(self) -> None:
        self.assertEqual(self.phase.count("#[inline(never)]"), 2)
        for forbidden in ("Vec<", "Box<", "alloc::", "write_cr3", 'asm!("mov cr3'):
            self.assertNotIn(forbidden, self.phase)


if __name__ == "__main__":
    unittest.main()
