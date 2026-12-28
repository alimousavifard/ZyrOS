#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04C3 reversible Buddy-rehearsal phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
REHEARSAL = ROOT / "src" / "boot" / "orchestrator" / "buddy_rehearsal.rs"


class BuddyRehearsalPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = REHEARSAL.read_text(encoding="utf-8")

    def test_phase_is_registered_and_called_at_the_original_boundary(self) -> None:
        self.assertIn("mod buddy_rehearsal;", self.orchestrator)
        self.assertIn("buddy_rehearsal::rehearse(", self.orchestrator)
        call = self.orchestrator.index("buddy_rehearsal::rehearse(")
        batch_report = self.orchestrator.index('"[BUDDY-BATCH-PREFLIGHT] zones="')
        handoff_report = self.orchestrator.index('"[PMM-BUDDY-HANDOFF] zones="')
        smoke_test = self.orchestrator.index("frame_smoke_test::run(")
        self.assertLess(call, batch_report)
        self.assertLess(batch_report, handoff_report)
        self.assertLess(handoff_report, smoke_test)

    def test_phase_owns_the_temporary_domain_and_restoration_operations(self) -> None:
        for operation in (
            "into_handoff_domain(",
            ".plan_zones(",
            ".validate_zone_plans(",
            ".claim_zone_plans(",
            "prepare_buddy_batch_preflight(",
            ".into_domain_parts()",
            "PhysicalFrameAllocator::new_with_reservations(",
        ):
            self.assertIn(operation, self.phase)
        call_start = self.orchestrator.index("buddy_rehearsal::rehearse(")
        call_end = self.orchestrator.index("frame_smoke_test::run(", call_start)
        call_region = self.orchestrator[call_start:call_end]
        for operation in (
            "into_handoff_domain(",
            ".plan_zones(",
            ".validate_zone_plans(",
            ".claim_zone_plans(",
            "prepare_buddy_batch_preflight(",
            ".into_domain_parts()",
        ):
            self.assertNotIn(operation, call_region)

    def test_typed_evidence_returns_every_value_needed_by_later_boot_phases(self) -> None:
        for field in (
            "allocator: PhysicalFrameAllocator<'allocator, S>",
            "summary: MemoryZonePlanSummary",
            "plan_count: usize",
            "reservation_count: usize",
            "batch_outcome: BuddyBatchOutcome",
        ):
            self.assertIn(field, self.phase)
        for binding in (
            "let mut frame_allocator = rehearsal.allocator;",
            "let handoff_summary = rehearsal.summary;",
            "let handoff_plan_count = rehearsal.plan_count;",
            "let handoff_reservation_count = rehearsal.reservation_count;",
        ):
            self.assertIn(binding, self.orchestrator)
        self.assertIn("handoff_classes", self.orchestrator)

    def test_handoff_requires_the_original_quiescent_single_bsp_conditions(self) -> None:
        for condition in (
            "interrupts_enabled()",
            "!pmm_handoff_before.is_quiescent()",
            "pmm_handoff_before.issued_frames() != 0",
            "pmm_handoff_before.reusable_frames() != 0",
            "pmm_handoff_before.total_frames() != expected_summary.frame_count()",
        ):
            self.assertIn(condition, self.phase)
        self.assertIn("unsafe { frame_allocator.into_handoff_domain() }", self.phase)
        self.assertIn("no device/DMA clients or competing allocators", self.phase)
        self.assertIn("The domain is restored before allocation.", self.phase)

    def test_source_derived_plans_match_the_pmm_preflight_exactly(self) -> None:
        self.assertIn("plan_zones(18, handoff_classes, handoff_plans_storage)", self.phase)
        self.assertIn("validate_zone_plans(18, handoff_classes, handoff_plans)", self.phase)
        self.assertIn("handoff_summary != expected_summary", self.phase)
        self.assertIn("handoff_summary.zone_count() != handoff_plan_count", self.phase)
        self.assertIn(
            "handoff_summary.required_claim_words() != Some(expected_claim_words)",
            self.phase,
        )
        self.assertIn("handoff_summary.max_order().map_or(true, |order| order < 3)", self.phase)

    def test_zone_inventory_serial_diagnostics_remain_in_the_same_order(self) -> None:
        inventory = self.phase.index('"[BUDDY-ZONE-INVENTORY] zones="')
        plan = self.phase.index('"[BUDDY-ZONE-PLAN] index="')
        reported = self.phase.index("ZYROS_BUDDY_ZONE_INVENTORY_REPORTED")
        claims = self.phase.index(".claim_zone_plans(")
        self.assertLess(inventory, plan)
        self.assertLess(plan, reported)
        self.assertLess(reported, claims)

    def test_exclusive_claim_duplicate_rejection_and_cleanup_are_preserved(self) -> None:
        self.assertIn("claim_set.claimed_count() != 1 || claim_set.claim(0).is_ok()", self.phase)
        self.assertIn("drop(first_handoff_claim);", self.phase)
        self.assertIn("claim_set.claimed_count() != 0", self.phase)
        self.assertIn("claim_set.claimed_count() != 0", self.phase)
        self.assertIn("drop(claim_set);", self.phase)
        self.assertIn("word.load(Ordering::Acquire) != 0", self.phase)
        self.assertIn("BuddyRehearsalError::DuplicateClaimNotRejected", self.phase)
        self.assertIn("BuddyRehearsalError::ClaimWorkspaceNotCleared", self.phase)

    def test_prepared_batch_is_reversible_and_only_capacity_is_a_supported_skip(self) -> None:
        self.assertIn("retain_prepared_batch is false", self.phase)
        self.assertIn("committed_descriptor_storage,", self.phase)
        self.assertIn("false,", self.phase)
        self.assertIn("drop(prepared_manager);", self.phase)
        self.assertIn(
            "Err(BuddyBatchPreflightError::WorkspaceCapacity) => BuddyBatchOutcome::WorkspaceCapacity",
            self.phase,
        )
        self.assertIn("Err(error) => return Err(BuddyRehearsalError::BatchPreflight(error))", self.phase)
        self.assertIn("BuddyBatchOutcome::WorkspaceCapacity", self.orchestrator)
        self.assertIn("ZYROS_BUDDY_BATCH_PREFLIGHT_SKIPPED_CAPACITY", self.orchestrator)

    def test_pmm_restoration_uses_the_distinct_workspace_and_exact_accounting(self) -> None:
        self.assertIn("restored_free_storage: &'allocator mut [u64]", self.phase)
        self.assertIn("restored_free_storage,", self.phase)
        self.assertIn("restored_accounting != pmm_handoff_before", self.phase)
        self.assertIn("restored_pmm_accounting != pmm_handoff_before", self.phase)
        self.assertIn("frame_allocator.total_frames() != expected_summary.frame_count()", self.phase)
        self.assertIn("frame_allocator.reservation_count() != handoff_reservation_count", self.phase)
        self.assertIn("handoff_domain.into_domain_parts()", self.phase)
        self.assertIn("Some(reservations) => reservations", self.phase)

    def test_original_failure_contexts_and_debug_markers_remain_fail_closed(self) -> None:
        for message in (
            "PMM-to-Buddy handoff rehearsal requires disabled interrupts and a quiescent, parity-checked PMM.",
            "Handoff domain accounting or reservation identity is inconsistent.",
            "Handoff domain produced an empty or oversized Buddy plan set.",
            "Replayed handoff plan differs from the PMM-derived Buddy preflight.",
            "Buddy inventory cannot satisfy the required order-3 runtime hardening test.",
            "Duplicate Buddy zone claim was not rejected.",
            "Buddy claim workspace was not cleared after the reversible rehearsal.",
            "Reversible Buddy rehearsal committed or retained a domain claim unexpectedly.",
            "Restored PMM inventory differs from the pre-handoff accounting.",
        ):
            self.assertIn(message, self.phase)
        for marker in (
            "ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED",
            "ZYROS_BUDDY_RUNTIME_STRESS_UNAVAILABLE",
            "ZYROS_BUDDY_BATCH_PREFLIGHT_FAILED",
        ):
            self.assertIn(marker, self.phase)

    def test_phase_has_a_separate_stack_frame_without_heap_or_ownership_commit(self) -> None:
        self.assertIn("#[inline(never)]", self.phase)
        for forbidden in ("Vec<", "Box<", "alloc::", "std::", ".commit("):
            self.assertNotIn(forbidden, self.phase)
        self.assertEqual(self.phase.count("unsafe {"), 1)
        self.assertNotIn("PhysicalMemoryDomain::claim_exclusive(", self.phase)

    def test_orchestrator_keeps_the_later_final_handoff_and_reuses_the_same_workspaces(self) -> None:
        final_handoff = self.orchestrator.index("let final_handoff_domain")
        self.assertGreater(self.orchestrator.index("prepare_buddy_batch_preflight("), final_handoff)
        self.assertGreater(self.orchestrator.index(".into_handoff_domain()", final_handoff), final_handoff)
        for name in (
            "handoff_plans",
            "handoff_claim_words",
            "free_blocks_storage",
            "bitmap_storage",
            "prepared_descriptor_storage",
            "committed_descriptor_storage",
        ):
            self.assertIn(name, self.orchestrator[final_handoff:])


if __name__ == "__main__":
    unittest.main()
