#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04C2 typed Buddy-planning phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
BUDDY_PLANNING = ROOT / "src" / "boot" / "orchestrator" / "buddy_planning.rs"


class BuddyPlanningPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = BUDDY_PLANNING.read_text(encoding="utf-8")

    def test_phase_is_registered_and_owns_summary_and_metadata_preflight(self) -> None:
        self.assertIn("mod buddy_planning;", self.orchestrator)
        normalized_orchestrator = "".join(self.orchestrator.split())
        self.assertIn(
            "buddy_planning::prepare(&frame_allocator,&reservation_registry,frame_size,)",
            normalized_orchestrator,
        )
        self.assertIn("MemoryMapZonePlanner::summarize(", self.phase)
        self.assertIn("ZonePlanning(MemoryZonePlanError)", self.phase)
        for variant in (
            "InventoryMismatch",
            "InvalidClaimWorkspaceRequirement",
            "InvalidMetadataWorkspaceSize",
            "IncompleteMetadataCoverage",
        ):
            self.assertIn(variant, self.phase)
        self.assertNotIn("MemoryMapZonePlanner::summarize(", self.orchestrator)
        self.assertNotIn("full_capacity_metadata_bytes()", self.orchestrator)
        self.assertNotIn("buddy_zone_summary.required_claim_words()", self.orchestrator)

    def test_phase_borrows_the_active_pmm_and_existing_reservation_registry(self) -> None:
        self.assertIn(
            "allocator: &PhysicalFrameAllocator<'_, S>", self.phase
        )
        self.assertIn(
            "reservations: &MemoryReservationRegistry<'_>", self.phase
        )
        self.assertIn("allocator.memory_map()", self.phase)
        self.assertIn("Some(reservations)", self.phase)
        self.assertIn("pub(super) struct BuddyPlanningEvidence", self.phase)
        for field in (
            "summary: MemoryZonePlanSummary",
            "required_claim_words: usize",
            "metadata_bytes: usize",
        ):
            self.assertIn(field, self.phase)

    def test_zone_policy_and_inventory_parity_are_unchanged(self) -> None:
        self.assertIn("frame_size,\n        18,", self.phase)
        self.assertIn(
            "MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2))",
            self.phase,
        )
        self.assertIn("summary.zone_count() == 0", self.phase)
        self.assertIn("summary.frame_count() != pmm_frames", self.phase)
        self.assertIn("summary.frame_size_bytes() != frame_size.bytes()", self.phase)

    def test_full_metadata_capacity_is_validated_before_evidence_is_returned(self) -> None:
        self.assertIn("summary.required_claim_words()", self.phase)
        self.assertIn("summary.full_capacity_metadata_bytes()", self.phase)
        self.assertIn("summary.required_bitmap_words() == 0", self.phase)
        self.assertIn(
            "summary.full_capacity_free_block_slots() as u64 != summary.frame_count()",
            self.phase,
        )
        self.assertIn("Ok(BuddyPlanningEvidence {", self.phase)

    def test_fail_closed_diagnostics_preserve_original_messages_and_markers(self) -> None:
        for marker in (
            "ZYROS_BUDDY_ZONE_PLAN_AUDIT_FAILED",
            "ZYROS_BUDDY_ZONE_PLAN_PARITY_FAILED",
            "ZYROS_BUDDY_METADATA_PREFLIGHT_FAILED",
        ):
            self.assertIn(marker, self.orchestrator)
        for message in (
            "Buddy zone planning audit:",
            "Buddy zone plan does not match the active PMM frame inventory.",
            "Buddy zone claim-workspace requirement is invalid.",
            "Buddy metadata workspace size overflowed or is empty.",
            "Buddy metadata workspace does not cover the complete planned inventory.",
        ):
            self.assertIn(message, self.orchestrator)

    def test_diagnostic_order_and_rehearsal_boundary_are_preserved(self) -> None:
        pmm_report = self.orchestrator.index('"[PMM] frame_size="')
        planning = self.orchestrator.index("buddy_planning::prepare(")
        plan_report = self.orchestrator.index('"[BUDDY-PLAN] zones="')
        plan_pass = self.orchestrator.index("ZYROS_BUDDY_ZONE_PLAN_PARITY_PASSED")
        metadata_report = self.orchestrator.index('"[BUDDY-METADATA] zones="')
        metadata_pass = self.orchestrator.index("ZYROS_BUDDY_METADATA_PREFLIGHT_PASSED")
        rehearsal = self.orchestrator.index("let handoff_classes")
        self.assertLess(pmm_report, planning)
        self.assertLess(planning, plan_report)
        self.assertLess(plan_report, plan_pass)
        self.assertLess(plan_pass, metadata_report)
        self.assertLess(metadata_report, metadata_pass)
        self.assertLess(metadata_pass, rehearsal)

    def test_phase_is_read_only_and_keeps_a_separate_stack_frame(self) -> None:
        self.assertIn("#[inline(never)]", self.phase)
        for forbidden in (
            "PhysicalMemoryDomain::claim_exclusive",
            ".into_handoff_domain(",
            ".claim_zone_plans(",
            "prepare_buddy_batch_preflight(",
            ".commit(",
            "Vec<",
            "Box<",
            "alloc::",
            "std::",
            "unsafe",
        ):
            self.assertNotIn(forbidden, self.phase)


if __name__ == "__main__":
    unittest.main()
