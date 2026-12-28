#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression gates for K-04F2 test-only CR3 transition extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src/boot/orchestrator/mod.rs"
PHASES = ROOT / "src/boot/orchestrator/phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src/boot/orchestrator/cr3_rollback.rs"
RETENTION = ROOT / "src/boot/orchestrator/cr3_retention_audit.rs"
TERMINAL = ROOT / "src/boot/orchestrator/terminal_checks.rs"
METADATA_CHECKER = ROOT / "scripts/check-project-metadata.py"


class Cr3RollbackPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")
        self.retention = RETENTION.read_text(encoding="utf-8")
        self.terminal = TERMINAL.read_text(encoding="utf-8")

    def test_transition_modules_and_call_are_gated_by_the_dedicated_qemu_feature(self) -> None:
        gate = '#[cfg(feature = "qemu-cr3-rollback-test")]'
        self.assertIn(f"{gate}\nmod cr3_retention_audit;", self.orchestrator)
        self.assertIn(f"{gate}\nmod cr3_rollback;", self.orchestrator)
        self.assertIn(
            f'{gate}\n    cr3_rollback::run_test(',
            self.orchestrator,
        )
        self.assertNotIn("switch_to_candidate_then_raise_ud", self.orchestrator)
        self.assertNotIn("post_resume_pmm_accounting", self.orchestrator)

    def test_context_carries_the_exact_validated_rollback_inputs(self) -> None:
        fields = (
            "frame_allocator",
            "handoff_claim_words",
            "candidate_table_capacity",
            "candidate_table_used",
            "candidate_table_available",
            "candidate_table_mapping_count",
            "candidate_root_physical_address",
            "cpu_paging_state",
            "readiness",
            "critical_page_table",
            "page_table_inspector",
            "kernel_entry_address",
            "kernel_image_layout",
            "handoff_summary",
            "bootstrap_stack",
        )
        call_start = self.orchestrator.index("cr3_rollback::run_test(")
        call_block = self.orchestrator[call_start:call_start + 1_200]
        for field in fields:
            self.assertIn(f"{field}:", self.phase)
            self.assertIn(field, call_block)

    def test_transition_resumes_before_dispatching_the_read_only_retention_audit(self) -> None:
        ordered = (
            "arm_transition_rollback(old_cr3)",
            "rollback_resumed",
            "switch_to_candidate_then_raise_ud(candidate_cr3)",
            "old_root_restored",
            "audit_after_resume(",
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("Cr3PostResumeRetentionInputs", self.phase)
        self.assertNotIn("post_resume_failure_mask", self.phase)
        self.assertNotIn("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED", self.phase)

    def test_old_root_and_interrupt_preconditions_are_checked_before_transition(self) -> None:
        ordered = (
            "rollback_interrupts_disabled",
            "old_cr3 = cpu_paging_state.raw_cr3()",
            "candidate_cr3 = readiness.report.candidate_cr3_value()",
            "arm_transition_rollback(old_cr3)",
            "switch_to_candidate_then_raise_ud(candidate_cr3)",
            "old_root_restored",
            "audit_after_resume(",
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))

    def test_transition_failure_remains_fail_closed(self) -> None:
        for item in (
            "rollback_resumed",
            "cr3_rollback_probe_recovered()",
            "old_root_restored",
            "interrupts_enabled()",
            "ZYROS_CR3_ROLLBACK_RESUME_FAILED",
            "arch::x86_64::halt_forever()",
        ):
            self.assertIn(item, self.phase)

    def test_candidate_frame_retention_and_production_activation_boundary_are_preserved(self) -> None:
        self.assertIn("candidate_frames=", self.phase)
        self.assertIn("retained=1 quiescence=deferred", self.phase)
        self.assertIn("candidate frames", self.phase)
        for forbidden in (
            "free_frame(",
            "into_detached_frame_workspaces(",
            "restore_pmm_after_capacity_failure",
            "BuddyZoneManager",
            "write_cr3",
            "Vec<",
            "Box<",
            "std::",
        ):
            self.assertNotIn(forbidden, self.phase)
            self.assertNotIn(forbidden, self.retention)

    def test_terminal_finalizer_runs_after_the_retention_audit_and_final_stack_audit(self) -> None:
        rollback_call = self.orchestrator.index("cr3_rollback::run_test(")
        finalizer_call = self.orchestrator.index("terminal_checks::finalize_bootstrap(")
        audit_marker = self.retention.index("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED")
        rollback_checkpoint = self.retention.index('"post_cr3_rollback"')
        self.assertLess(rollback_call, finalizer_call)
        self.assertLess(audit_marker, rollback_checkpoint)
        audit = self.terminal.index("ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED")
        resumed = self.terminal.index("ZYROS_CR3_ROLLBACK_RESUMED")
        self.assertLess(audit, resumed)

    def test_metadata_guard_tracks_both_extracted_phases(self) -> None:
        checker = METADATA_CHECKER.read_text(encoding="utf-8")
        self.assertIn(
            'cr3_rollback = read("src/boot/orchestrator/cr3_rollback.rs")',
            checker,
        )
        self.assertIn(
            'cr3_retention_audit = read("src/boot/orchestrator/cr3_retention_audit.rs")',
            checker,
        )
        self.assertIn('"cr3_rollback::run_test(" in main', checker)
        self.assertIn('"audit_after_resume(" in cr3_rollback', checker)
        self.assertIn('"ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED" in cr3_retention_audit', checker)

    def test_debugcon_writer_is_imported_from_the_parent_module(self) -> None:
        self.assertIn("use super::debugcon_write_str;", self.phase)
        self.assertIn("use super::debugcon_write_str;", self.retention)
        self.assertNotIn("report_bootstrap_stack_checkpoint", self.phase)

    def test_pre_transition_checkpoint_is_owned_by_unconditional_orchestrator(self) -> None:
        marker = '"post_allocator_pre_transition"'
        self.assertEqual(self.orchestrator.count(marker), 1)
        self.assertEqual(self.phase.count(marker), 0)
        self.assertEqual(self.retention.count(marker), 0)
        self.assertLess(
            self.orchestrator.index(marker),
            self.orchestrator.index("cr3_rollback::run_test("),
        )

    def test_transition_function_ends_after_retention_audit_dispatch(self) -> None:
        tail = self.phase[self.phase.rfind("audit_after_resume("):]
        self.assertRegex(tail, r"audit_after_resume\([\s\S]*?\);\s*}\s*}\s*$")


if __name__ == "__main__":
    unittest.main()
