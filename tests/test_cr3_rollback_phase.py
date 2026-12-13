#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression gates for K-04F2 test-only CR3 rollback extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src/boot/orchestrator/mod.rs"
PHASE = ROOT / "src/boot/orchestrator/cr3_rollback.rs"
TERMINAL = ROOT / "src/boot/orchestrator/terminal_checks.rs"
METADATA_CHECKER = ROOT / "scripts/check-project-metadata.py"


class Cr3RollbackPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = ORCHESTRATOR.read_text(encoding="utf-8")
        self.phase = PHASE.read_text(encoding="utf-8")
        self.terminal = TERMINAL.read_text(encoding="utf-8")

    def test_module_and_call_are_gated_by_the_dedicated_qemu_feature(self) -> None:
        self.assertIn(
            '#[cfg(feature = "qemu-cr3-rollback-test")]\nmod cr3_rollback;',
            self.orchestrator,
        )
        self.assertIn(
            '#[cfg(feature = "qemu-cr3-rollback-test")]\n    cr3_rollback::run_test(',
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

    def test_transition_and_post_resume_audit_order_is_preserved(self) -> None:
        ordered = (
            "arm_transition_rollback(old_cr3)",
            "switch_to_candidate_then_raise_ud(candidate_cr3)",
            "read_current_stack_pointer()",
            "post_resume_paging_state",
            "post_resume_root_verified",
            "post_resume_workspace_verified",
            "post_resume_kernel_translation_verified",
            "post_resume_stack_translation_verified",
            "post_resume_pmm_verified",
            "ZYROS_CR3_POST_RESUME_RETENTION_DIAGNOSTICS_EMITTED",
            "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED",
            '"post_cr3_rollback"',
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))

    def test_failure_mask_keeps_all_ten_independent_predicates(self) -> None:
        for bit in range(10):
            self.assertIn(f"post_resume_failure_mask |= 1 << {bit}", self.phase)

    def test_old_root_and_interrupt_preconditions_are_checked_before_transition(self) -> None:
        ordered = (
            "rollback_interrupts_disabled",
            "old_cr3 = cpu_paging_state.raw_cr3()",
            "candidate_cr3 = readiness.report.candidate_cr3_value()",
            "arm_transition_rollback(old_cr3)",
            "switch_to_candidate_then_raise_ud(candidate_cr3)",
            "old_root_restored",
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))

    def test_all_fail_closed_retention_predicates_remain_required(self) -> None:
        for item in (
            "post_resume_root_verified",
            "post_resume_workspace_verified",
            "post_resume_kernel_translation_verified",
            "post_resume_stack_translation_verified",
            "post_resume_pmm_verified",
            "post_resume_claims_clear",
            "post_resume_interrupts_disabled",
            "post_resume_failure_mask",
            "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED",
            "arch::x86_64::halt_forever()",
        ):
            self.assertIn(item, self.phase)

    def test_candidate_frames_remain_retained_and_production_activation_is_not_added(self) -> None:
        self.assertIn("candidate_frames_retained=1", self.phase)
        self.assertIn("quiescence=deferred", self.phase)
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

    def test_terminal_finalizer_still_emits_resumed_marker_after_final_stack_audit(self) -> None:
        audit = self.terminal.index("ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED")
        resumed = self.terminal.index("ZYROS_CR3_ROLLBACK_RESUMED")
        self.assertLess(audit, resumed)
        self.assertIn("terminal_checks::finalize_bootstrap(", self.orchestrator)

    def test_metadata_guard_tracks_the_extracted_phase(self) -> None:
        checker = METADATA_CHECKER.read_text(encoding="utf-8")
        self.assertIn(
            'cr3_rollback = read("src/boot/orchestrator/cr3_rollback.rs")',
            checker,
        )
        self.assertIn('"cr3_rollback::run_test(" in main', checker)
        self.assertIn('"ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED" in cr3_rollback', checker)

    def test_debugcon_writer_is_imported_from_the_parent_module(self) -> None:
        self.assertIn("use super::debugcon_write_str;", self.phase)

    def test_pre_transition_checkpoint_is_owned_by_unconditional_orchestrator(self) -> None:
        marker = '"post_allocator_pre_transition"'
        self.assertEqual(self.orchestrator.count(marker), 1)
        self.assertEqual(self.phase.count(marker), 0)
        self.assertLess(
            self.orchestrator.index(marker),
            self.orchestrator.index("cr3_rollback::run_test("),
        )

    def test_run_test_closes_after_the_post_resume_checkpoint(self) -> None:
        tail = self.phase[self.phase.rfind('report_bootstrap_stack_checkpoint('):]
        self.assertRegex(
            tail,
            r'"post_cr3_rollback",[\s\S]*?\);\s*}\s*}\s*$',
        )


if __name__ == "__main__":
    unittest.main()
