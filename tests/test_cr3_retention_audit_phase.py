#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression gates for K-04F3 post-resume CR3 retention-audit extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src/boot/orchestrator/mod.rs"
PHASES = ROOT / "src/boot/orchestrator/phases.rs"  # REF-01 ADR-128
ROLLBACK = ROOT / "src/boot/orchestrator/cr3_rollback.rs"
PHASE = ROOT / "src/boot/orchestrator/cr3_retention_audit.rs"
INSPECTOR = ROOT / "src/arch/x86_64/paging_inspect.rs"
QEMU_TEST = ROOT / "scripts/test-qemu.sh"
METADATA_CHECKER = ROOT / "scripts/check-project-metadata.py"


class Cr3RetentionAuditPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.rollback = ROLLBACK.read_text(encoding="utf-8")
        self.phase = PHASE.read_text(encoding="utf-8")
        self.qemu_test = QEMU_TEST.read_text(encoding="utf-8")

    def test_module_is_private_and_gated_by_cr3_rollback_test(self) -> None:
        gate = '#[cfg(feature = "qemu-cr3-rollback-test")]'
        self.assertIn(f"{gate}\nmod cr3_retention_audit;", self.orchestrator)
        self.assertLess(
            self.orchestrator.index("mod cr3_retention_audit;"),
            self.orchestrator.index("mod cr3_rollback;"),
        )
        self.assertIn("pub(super) fn audit_after_resume", self.phase)
        self.assertIn("#[inline(never)]", self.phase)

    def test_audit_is_called_only_after_iretq_resume_and_old_root_verification(self) -> None:
        ordered = (
            "rollback_resumed",
            "switch_to_candidate_then_raise_ud(candidate_cr3)",
            "old_root_restored",
            "audit_after_resume(",
        )
        positions = [self.rollback.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))

    def test_typed_context_borrows_candidate_hierarchy_read_only(self) -> None:
        self.assertIn("pub(super) struct Cr3PostResumeRetentionInputs", self.phase)
        self.assertIn("&'ctx DetachedPageTable", self.phase)
        self.assertIn("&'ctx PageTableInspector", self.phase)
        self.assertIn("&'ctx PhysicalFrameAllocator", self.phase)
        self.assertIn("&'ctx [AtomicUsize]", self.phase)
        self.assertNotIn("&'ctx mut DetachedPageTable", self.phase)
        self.assertIn("use crate::memory::{", self.phase)
        self.assertIn("self, MemoryRegionSource", self.phase)

    def test_candidate_translation_uses_a_read_only_inspector_for_the_retained_root(self) -> None:
        inspector = INSPECTOR.read_text(encoding="utf-8")
        self.assertIn(
            '#[cfg(feature = "qemu-cr3-rollback-test")]\n    pub unsafe fn for_root(',
            inspector,
        )
        self.assertIn("mapped_page_entries(root_physical_address)", inspector)
        self.assertIn(
            "page_table_inspector.for_root(candidate_root_physical_address)",
            self.phase,
        )
        self.assertNotIn("critical_page_table.translate(", self.phase)
        self.assertIn("candidate.permissions().is_executable()", self.phase)
        self.assertIn("candidate.permissions().is_writable()", self.phase)

    def test_page_translation_permission_diagnostics_use_public_accessor(self) -> None:
        for method in ("is_writable", "is_executable", "is_user_accessible"):
            expression = f"translation.permissions().{method}()"
            self.assertEqual(self.phase.count(expression), 4)
            self.assertNotIn(f"translation.{method}()", self.phase)

    def test_all_ten_independent_failure_mask_predicates_are_preserved(self) -> None:
        for bit in range(10):
            self.assertIn(f"post_resume_failure_mask |= 1 << {bit}", self.phase)

    def test_root_workspace_translation_stack_and_pmm_audits_remain_present(self) -> None:
        for item in (
            "post_resume_root_verified",
            "post_resume_workspace_verified",
            "post_resume_kernel_translation_verified",
            "post_resume_stack_in_range",
            "post_resume_stack_translation_verified",
            "post_resume_pmm_verified",
            "post_resume_claims_clear",
            "post_resume_interrupts_disabled",
            "post_resume_unique_frame_addresses",
            "post_resume_root_slot_verified",
            "post_resume_workspace_arithmetic_matches",
        ):
            self.assertIn(item, self.phase)

    def test_per_condition_diagnostics_and_success_failure_markers_are_preserved(self) -> None:
        for marker in (
            "[CR3-POST-RESUME-ROOT]",
            "[CR3-POST-RESUME-WORKSPACE]",
            "[CR3-POST-RESUME-KERNEL]",
            "[CR3-POST-RESUME-STACK]",
            "[CR3-POST-RESUME-PMM]",
            "[CR3-POST-RESUME-CHECKS]",
            "ZYROS_CR3_POST_RESUME_RETENTION_DIAGNOSTICS_EMITTED",
            "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED",
            "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED",
            "[TRANSITION-ROLLBACK-RESUME]",
        ):
            self.assertIn(marker, self.phase)
        self.assertIn("Per-condition diagnostics follow", self.qemu_test)

    def test_failure_remains_fail_closed_and_candidate_frames_are_never_reclaimed(self) -> None:
        self.assertIn("arch::x86_64::halt_forever()", self.phase)
        self.assertIn("candidate_frames_retained=1", self.phase)
        self.assertIn("quiescence=deferred", self.phase)
        for forbidden in (
            "free_frame(",
            "write_cr3",
            "switch_to_candidate_then_raise_ud",
            "arm_transition_rollback",
            "restore_pmm_after_capacity_failure",
            "BuddyZoneManager",
            "Vec<",
            "Box<",
            "alloc::",
            "std::",
        ):
            self.assertNotIn(forbidden, self.phase)

    def test_post_cr3_stack_checkpoint_is_last_audit_action(self) -> None:
        tail = self.phase[self.phase.rfind("report_bootstrap_stack_checkpoint("):]
        self.assertRegex(
            tail,
            r'"post_cr3_rollback",[\s\S]*?\);\s*}\s*$',
        )

    def test_metadata_guard_tracks_the_retention_phase(self) -> None:
        checker = METADATA_CHECKER.read_text(encoding="utf-8")
        self.assertIn(
            'cr3_retention_audit = read("src/boot/orchestrator/cr3_retention_audit.rs")',
            checker,
        )
        self.assertIn('"post_resume_failure_mask" in cr3_retention_audit', checker)
        self.assertIn('"ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED" in cr3_retention_audit', checker)


if __name__ == "__main__":
    unittest.main()
