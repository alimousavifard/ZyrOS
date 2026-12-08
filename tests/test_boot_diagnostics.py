#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for CR3 rollback serial diagnostics."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
QEMU_TEST_SCRIPT = ROOT / "scripts" / "test-qemu.sh"


class BootDiagnosticTests(unittest.TestCase):
    def test_cr3_resume_diagnostics_use_real_line_terminators(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        start = source.index("root_verified=1 kernel_translation_verified=1")
        end = source.index("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED", start)
        diagnostic_block = source[start:end]
        self.assertEqual(diagnostic_block.count(r"status=verified\r\n"), 2)
        self.assertNotIn(r"status=verified\\r\\n", diagnostic_block)

    def test_cr3_retention_failure_marker_is_emitted_once(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        marker = "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED"
        self.assertEqual(source.count(marker), 1)

    def test_stage_local_stack_checkpoints_are_emitted_in_boot_order(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        phases = (
            "post_candidate_table_pool_init",
            "post_candidate_mapping_build",
            "post_hhdm_admission",
            "post_activation_readiness",
            "post_page_table_experiments",
            "post_hhdm_nx_audit",
            "post_critical_table_reclaim",
            "post_buddy_ownership_commit",
            "post_buddy_runtime",
            "post_allocator_pre_transition",
            "post_cr3_rollback",
        )
        positions = []
        for phase in phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))

    def test_qemu_acceptance_requires_the_matching_profile_checkpoint(self) -> None:
        source = QEMU_TEST_SCRIPT.read_text(encoding="utf-8")
        self.assertIn('EXPECTED_STACK_PROFILE_CHECKPOINT="post_cr3_rollback"', source)
        self.assertIn('EXPECTED_STACK_PROFILE_CHECKPOINT="post_buddy_runtime"', source)
        self.assertIn('"[STACK-CHECKPOINT] phase=$EXPECTED_STACK_PROFILE_CHECKPOINT "', source)


if __name__ == "__main__":
    unittest.main()
