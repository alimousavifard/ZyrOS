#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression gates for K-04E2 one-way Buddy commit extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "buddy_commit.rs"


class BuddyCommitPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")

    def test_phase_is_private_and_rustfmt_ordered(self) -> None:
        modules = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(modules, sorted(modules))
        self.assertIn("buddy_commit", modules)
        self.assertIn("mod buddy_commit;", self.orchestrator)

    def test_typed_boundary_consumes_prepared_batch_and_returns_claimed_manager(self) -> None:
        self.assertIn("pub(crate) fn commit_and_validate_runtime<", self.phase)
        self.assertIn("memory::PreparedClaimedBuddyZoneManager<", self.phase)
        self.assertIn("memory::ClaimedBuddyZoneManager<", self.phase)
        self.assertIn("expected_zone_count: usize", self.phase)
        self.assertIn("expected_frames: u64", self.phase)
        self.assertIn("frame_size: memory::FrameSize", self.phase)
        self.assertIn("#[inline(never)]", self.phase)

    def test_one_way_commit_is_unique_and_pmm_restoration_is_forbidden(self) -> None:
        self.assertEqual(self.phase.count("prepared_manager.commit()"), 1)
        self.assertIn("pmm_restoration=forbidden", self.phase)
        self.assertIn("No PMM restoration is permitted beyond here.", self.phase)
        self.assertNotIn("into_domain_parts()", self.phase)
        self.assertNotIn("PhysicalFrameAllocator::new_with_reservations", self.phase)
        self.assertNotIn("final_prepared_manager.commit()", self.orchestrator)
        self.assertIn("buddy_commit::commit_and_validate_runtime(", self.orchestrator)

    def test_post_commit_audit_precedes_all_runtime_probes(self) -> None:
        positions = [
            self.phase.index("prepared_manager.commit()"),
            self.phase.index("boot_buddy_manager.audit()"),
            self.phase.index("boot_buddy_manager.allocate_frame(None)"),
            self.phase.index("stress_orders = [0u8, 1, 2, 3]"),
            self.phase.index("ZYROS_BUDDY_RUNTIME_STRESS_PASSED"),
            self.phase.index("ZYROS_BUDDY_COMMITTED_ZONE_INVENTORY_PASSED"),
        ]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("committed_accounting.free_frames() + retained_count != expected_frames", self.phase)
        self.assertIn("committed_accounting.allocated_frames() != retained_count", self.phase)
        self.assertIn("[BUDDY-RETAINED-TABLES] retained=", self.phase)

    def test_mult_order_stress_preserves_alignment_disjointness_and_coalescing(self) -> None:
        for evidence in (
            "allocation.order() != order",
            "allocation.frame_count() != expected_frames",
            "allocation.physical_start() % alignment != 0",
            "stress_allocated_frames != 15",
            "stress_final_accounting.allocated_frames() != retained_count",
            "stress_final_accounting.free_frames() + retained_count != expected_frames",
            "stress_final_accounting.largest_free_order()",
            "coalesced=1 committed=1",
        ):
            self.assertIn(evidence, self.phase)

    def test_committed_zone_inventory_and_telemetry_remain_in_the_phase(self) -> None:
        for evidence in (
            "[BUDDY-COMMITTED-ZONE]",
            "boot_buddy_manager.zone_count()",
            "boot_buddy_manager.zone_base_address(index)",
            "boot_buddy_manager\n            .zone_free_frames(index)",
            "boot_buddy_manager\n            .zone_allocated_frames(index)",
            "report_buddy_runtime_telemetry(",
            '"post_buddy_ownership_commit"',
            '"post_buddy_runtime"',
        ):
            self.assertIn(evidence, self.phase)

    def test_phase_does_not_add_heap_cr3_or_pmm_fallback_behavior(self) -> None:
        for forbidden in (
            "Vec<",
            "Box<",
            "alloc::",
            "write_cr3",
            'asm!("mov cr3',
            "into_domain_parts()",
            "new_with_reservations(",
        ):
            self.assertNotIn(forbidden, self.phase)

    def test_capacity_fallback_remains_outside_the_one_way_commit_phase(self) -> None:
        fallback = self.orchestrator.index("Err(BuddyBatchPreflightError::WorkspaceCapacity) =>")
        commit_call = self.orchestrator.index("buddy_commit::commit_and_validate_runtime(")
        self.assertLess(commit_call, fallback)
        fallback = (
            ROOT / "src/boot/orchestrator/buddy_capacity_fallback.rs"
        ).read_text(encoding="utf-8")
        self.assertIn("final_handoff_domain.into_domain_parts()", fallback)
        self.assertIn("PhysicalFrameAllocator::new_with_reservations(", fallback)
        self.assertNotIn("WorkspaceCapacity", self.phase)


if __name__ == "__main__":
    unittest.main()
