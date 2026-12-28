#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for K-04E1 typed final allocator handoff preflight."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "final_allocator_handoff.rs"
BUDDY_COMMIT = ROOT / "src" / "boot" / "orchestrator" / "buddy_commit.rs"


class FinalAllocatorHandoffPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")
        self.buddy_commit = BUDDY_COMMIT.read_text(encoding="utf-8")

    def test_phase_module_is_private_and_rustfmt_ordered(self) -> None:
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("final_allocator_handoff", module_names)

    def test_typed_quiescence_audit_preserves_all_six_diagnostic_bits(self) -> None:
        for field in (
            "accounting: memory::PhysicalFrameAccounting",
            "expected_frames: u64",
            "consistent: bool",
            "quiescent: bool",
            "allocated_frames: u64",
            "total_frames: u64",
            "issued_frames: u64",
            "reusable_frames: usize",
            "buddy_claims_clear: bool",
            "interrupts_disabled: bool",
        ):
            self.assertIn(field, self.phase)
        # Bit 0 is the unshifted term (QUAL-01 removed
        # the identity `<< 0`); bits 1..5 stay explicit.
        self.assertIn("((!self.consistent) as u32)", self.phase)
        for bit in range(1, 6):
            self.assertIn(f"<< {bit}", self.phase)
        self.assertIn("word.load(Ordering::Acquire) == 0", self.phase)
        self.assertIn("!crate::arch::x86_64::activation::interrupts_enabled()", self.phase)

    def test_handoff_domain_checks_accounting_frame_size_and_reservations(self) -> None:
        for check in (
            "accounting == audit.accounting",
            "accounting.is_consistent()",
            "accounting.is_quiescent()",
            "domain.total_frames() == audit.expected_frames",
            "domain.frame_size().bytes() == expected_frame_size.bytes()",
            "domain.reservation_count() == expected_reservation_count",
        ):
            self.assertIn(check, self.phase)

    def test_final_inventory_is_source_derived_and_claim_workspace_must_be_clear(self) -> None:
        self.assertIn(".validate_zone_plans(max_order, classes, plans)", self.phase)
        self.assertIn("summary != expected_summary", self.phase)
        self.assertIn("summary.zone_count() != expected_plan_count", self.phase)
        self.assertIn("summary.frame_count() != expected_frames", self.phase)
        self.assertIn("word.load(Ordering::Acquire) != 0", self.phase)
        self.assertIn("validate_final_buddy_inventory_or_halt", self.phase)
        self.assertIn("Final Buddy source-plan validation", self.phase)
        self.assertIn(
            "[FAIL] Final Buddy plan, inventory, or claim workspace differs from preflight.",
            self.phase,
        )

    def test_orchestrator_keeps_transfer_and_claim_lifetimes_explicit(self) -> None:
        audit = self.orchestrator.index("final_allocator_handoff::audit_late_pmm_quiescence(")
        transfer = self.orchestrator.index("unsafe { frame_allocator.into_handoff_domain() }")
        domain_audit = self.orchestrator.index(
            "final_allocator_handoff::require_handoff_domain_matches("
        )
        plan_audit = self.orchestrator.index(
            "final_allocator_handoff::validate_final_buddy_inventory_or_halt("
        )
        claim = self.orchestrator.index("final_handoff_domain.claim_zone_plans(")
        preparation = self.orchestrator.index("prepare_buddy_batch_preflight(", claim)
        commit = self.orchestrator.index("buddy_commit::commit_and_validate_runtime(", preparation)
        positions = [audit, transfer, domain_audit, plan_audit, claim, preparation, commit]
        self.assertNotIn("final_prepared_manager.commit()", self.orchestrator)
        self.assertIn("prepared_manager.commit()", self.buddy_commit)
        self.assertEqual(positions, sorted(positions))
        self.assertIn("pmm_restoration=forbidden", self.buddy_commit)
        self.assertIn("Err(BuddyBatchPreflightError::WorkspaceCapacity) =>", self.orchestrator)

    def test_boot_diagnostics_and_fail_closed_contract_are_preserved(self) -> None:
        for marker in (
            "ZYROS_LATE_BOOT_PMM_QUIESCENCE_DIAGNOSTIC",
            "ZYROS_LATE_BOOT_PMM_QUIESCENCE_FAILED",
            "ZYROS_LATE_BOOT_PMM_QUIESCENCE_PASSED",
        ):
            self.assertIn(marker, self.phase)
        fallback = (
            ROOT / "src/boot/orchestrator/buddy_capacity_fallback.rs"
        ).read_text(encoding="utf-8")
        self.assertIn("ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED", self.orchestrator)
        self.assertIn("ZYROS_BUDDY_CAPACITY_FALLBACK_PASSED", fallback)
        for marker in (
            "ZYROS_BUDDY_OWNERSHIP_COMMITTED",
            "ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED",
            "ZYROS_BUDDY_RUNTIME_SELFTEST_PASSED",
            "ZYROS_BUDDY_RUNTIME_STRESS_PASSED",
            "ZYROS_BUDDY_COMMITTED_ZONE_INVENTORY_PASSED",
        ):
            self.assertIn(marker, self.buddy_commit)
        self.assertIn("no pmm token, dma client", self.orchestrator.lower())
        self.assertIn("interrupt handler", self.orchestrator.lower())
        self.assertIn("SAFETY: this is still the single-BSP bootstrap path", self.orchestrator)
        self.assertIn("active HHDM is", self.orchestrator)
        self.assertIn("frame test removed both aliases", self.orchestrator)
        self.assertIn("registry is empty", self.orchestrator)
        self.assertIn("candidate root has", self.orchestrator)
        self.assertIn("not been loaded into CR3", self.orchestrator)
        self.assertLess(
            self.phase.index("[PMM-LATE-CHECK]"),
            self.phase.index("ZYROS_LATE_BOOT_PMM_QUIESCENCE_PASSED"),
        )
        self.assertIn("report_late_pmm_quiescence(", self.orchestrator)

    def test_one_way_commit_and_post_commit_runtime_are_isolated(self) -> None:
        self.assertIn("mod buddy_commit;", self.orchestrator)
        self.assertIn("buddy_commit::commit_and_validate_runtime(", self.orchestrator)
        self.assertEqual(self.buddy_commit.count("prepared_manager.commit()"), 1)
        for marker in (
            "[BUDDY-OWNERSHIP-COMMIT]",
            "ZYROS_BUDDY_OWNERSHIP_COMMITTED",
            "ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED",
            "ZYROS_BUDDY_RUNTIME_SELFTEST_PASSED",
            "ZYROS_BUDDY_RUNTIME_STRESS_PASSED",
            "ZYROS_BUDDY_COMMITTED_ZONE_INVENTORY_PASSED",
        ):
            self.assertIn(marker, self.buddy_commit)
        self.assertNotIn("into_domain_parts()", self.buddy_commit)
        self.assertNotIn("PhysicalFrameAllocator::new_with_reservations", self.buddy_commit)
        self.assertNotIn("write_cr3", self.buddy_commit)
        self.assertNotIn('asm!("mov cr3', self.buddy_commit)

    def test_project_metadata_guard_tracks_the_extracted_phase(self) -> None:
        metadata = (ROOT / "scripts" / "check-project-metadata.py").read_text(
            encoding="utf-8"
        )
        self.assertIn('final_allocator_handoff = read(', metadata)
        self.assertIn("final_allocator_handoff::audit_late_pmm_quiescence(", metadata)
        self.assertIn("accounting.is_quiescent()", metadata)

    def test_validation_module_is_read_only_and_does_not_activate_cr3(self) -> None:
        for forbidden in (
            "Vec<",
            "Box<",
            "alloc::",
            "write_cr3",
            'asm!("mov cr3',
            "claim_zone_plans(",
            ".commit()",
            "allocate_frame(",
            "free_frame(",
        ):
            self.assertNotIn(forbidden, self.phase)


if __name__ == "__main__":
    unittest.main()
