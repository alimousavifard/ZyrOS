#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression gates for K-04E3 capacity-only PMM reconstruction extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src/boot/orchestrator/mod.rs"
PHASES = ROOT / "src/boot/orchestrator/phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src/boot/orchestrator/buddy_capacity_fallback.rs"
COMMIT_PHASE = ROOT / "src/boot/orchestrator/buddy_commit.rs"


class BuddyCapacityFallbackPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")
        self.commit_phase = COMMIT_PHASE.read_text(encoding="utf-8")

    def test_phase_is_private_and_registered_in_canonical_module_order(self) -> None:
        modules = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(modules, sorted(modules))
        self.assertIn("buddy_capacity_fallback", modules)
        self.assertIn("mod buddy_capacity_fallback;", self.orchestrator)

    def test_claim_set_is_consumed_before_post_drop_atomic_audit(self) -> None:
        release_start = self.phase.index("pub(crate) fn release_and_audit_claim_set")
        audit_start = self.phase.index("pub(crate) fn audit_released_claim_words_or_halt")
        restore_start = self.phase.index("pub(crate) fn restore_pmm_after_capacity_failure")
        release = self.phase[release_start:audit_start]
        audit = self.phase[audit_start:restore_start]
        self.assertIn("final_claim_set.claimed_count() != 0", release)
        self.assertIn("drop(final_claim_set)", release)
        self.assertNotIn("claim_words:", release)
        self.assertIn("word.load(Ordering::Acquire) != 0", audit)
        self.assertIn("ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED", audit)

        start = self.orchestrator.index(
            "Err(BuddyBatchPreflightError::WorkspaceCapacity) =>"
        )
        end = self.orchestrator.index(
            "Err(error) => {\n                // Corruption, invalid plans/layout, ownership failures, and",
            start,
        )
        branch = self.orchestrator[start:end]
        release_call = branch.index("buddy_capacity_fallback::release_and_audit_claim_set(")
        audit_call = branch.index("buddy_capacity_fallback::audit_released_claim_words_or_halt(")
        restore_call = branch.index("buddy_capacity_fallback::restore_pmm_after_capacity_failure(")
        self.assertLess(release_call, audit_call)
        self.assertLess(audit_call, restore_call)
        self.assertIn("&handoff_claim_words[..]", branch[audit_call:restore_call])

    def test_only_workspace_capacity_branch_calls_recovery_helpers(self) -> None:
        start = self.orchestrator.index(
            "Err(BuddyBatchPreflightError::WorkspaceCapacity) =>"
        )
        end = self.orchestrator.index(
            "Err(error) => {\n                // Corruption, invalid plans/layout, ownership failures, and",
            start,
        )
        branch = self.orchestrator[start:end]
        self.assertIn("buddy_capacity_fallback::release_and_audit_claim_set(", branch)
        self.assertIn("buddy_capacity_fallback::restore_pmm_after_capacity_failure(", branch)
        self.assertLess(
            branch.index("release_and_audit_claim_set("),
            branch.index("restore_pmm_after_capacity_failure("),
        )
        self.assertNotIn("restore_pmm_after_capacity_failure(", self.orchestrator[end:])

    def test_domain_recovery_requires_exact_late_pmm_snapshot(self) -> None:
        self.assertIn("final_handoff_domain.into_domain_parts()", self.phase)
        self.assertIn("restored_accounting.total_frames() != late_pmm_accounting.total_frames()", self.phase)
        self.assertIn("restored_accounting.retained_frames() != late_pmm_accounting.retained_frames()", self.phase)
        self.assertIn("late_pmm_accounting.retained_frames() != retained_addresses.len() as u64", self.phase)
        self.assertIn("!restored_accounting.is_consistent()", self.phase)
        self.assertIn("!restored_accounting.is_quiescent()", self.phase)
        self.assertIn("restored_accounting.total_frames() != late_expected_frames", self.phase)
        self.assertIn("restored_frame_size.bytes() != frame_size.bytes()", self.phase)

    def test_reservation_identity_and_inventory_are_preserved(self) -> None:
        self.assertIn("Some(reservations)", self.phase)
        self.assertIn("reservations.reservation_count() != handoff_reservation_count", self.phase)
        self.assertIn("PhysicalFrameAllocator::new_with_reservations(", self.phase)
        self.assertIn("fallback_storage,", self.phase)

    def test_reconstructed_pmm_must_be_empty_and_reconcile_full_inventory(self) -> None:
        for evidence in (
            "restored_pmm_accounting.is_consistent()",
            "restored_pmm_accounting.is_quiescent()",
            "restored_pmm_accounting.total_frames() != late_expected_frames",
            "restored_pmm_accounting.allocated_frames() != 0",
            "restored_pmm_accounting.issued_frames() != 0",
            "restored_pmm_accounting.reusable_frames() != 0",
            "restored_pmm_accounting.never_issued_frames() != Some(late_expected_frames)",
            "restored_pmm.reservation_count() != handoff_reservation_count",
        ):
            self.assertIn(evidence, self.phase)

    def test_pmm_probe_must_allocate_release_and_restore_accounting(self) -> None:
        for evidence in (
            "restored_pmm.allocate_frame()",
            "pmm_probe_frame.start_address() % restored_frame_size.bytes() != 0",
            "restored_pmm.free_frame(pmm_probe_frame)",
            "pmm_probe_accounting.issued_frames() != 1",
            "pmm_probe_accounting.reusable_frames() != 1",
            "pmm_probe_accounting.allocated_frames() != 0",
        ):
            self.assertIn(evidence, self.phase)

    def test_fallback_diagnostics_and_stack_checkpoint_remain_at_caller(self) -> None:
        self.assertIn("[BUDDY-CAPACITY-FALLBACK] workspace=", self.phase)
        self.assertIn("committed=0 restored=1", self.phase)
        self.assertIn("ZYROS_BUDDY_CAPACITY_FALLBACK_PASSED", self.phase)
        self.assertIn("report_pmm_runtime_telemetry(", self.orchestrator)
        self.assertIn('"post_pmm_capacity_fallback"', self.orchestrator)

    def test_fallback_phase_cannot_commit_buddy_or_activate_cr3(self) -> None:
        for forbidden in (
            "PreparedClaimedBuddyZoneManager",
            "prepared_manager.commit()",
            "BuddyZoneManager::commit",
            "write_cr3",
            'asm!("mov cr3',
            "into_handoff_domain(",
        ):
            self.assertNotIn(forbidden, self.phase)
        self.assertIn("pmm_restoration=forbidden", self.commit_phase)

    def test_non_capacity_errors_remain_fail_closed_outside_recovery_phase(self) -> None:
        fallback = self.orchestrator.index(
            "Err(BuddyBatchPreflightError::WorkspaceCapacity) =>"
        )
        fail_closed = self.orchestrator.index(
            "Err(error) => {\n                // Corruption, invalid plans/layout, ownership failures, and",
            fallback,
        )
        branch = self.orchestrator[fail_closed:]
        self.assertIn("ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED", branch)
        self.assertNotIn("buddy_capacity_fallback::restore_pmm_after_capacity_failure(", branch)


if __name__ == "__main__":
    unittest.main()
