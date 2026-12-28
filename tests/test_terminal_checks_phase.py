#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression gates for K-04F1 terminal Stack and boot-finalization extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src/boot/orchestrator/mod.rs"
PHASES = ROOT / "src/boot/orchestrator/phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src/boot/orchestrator/terminal_checks.rs"
METADATA_CHECKER = ROOT / "scripts/check-project-metadata.py"


class TerminalChecksPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")

    def test_module_is_private_and_registered_in_canonical_order(self) -> None:
        modules = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(modules, sorted(modules))
        self.assertIn("terminal_checks", modules)
        self.assertIn("mod terminal_checks;", self.orchestrator)

    def test_finalizer_runs_after_the_optional_cr3_rollback_phase(self) -> None:
        rollback_call = self.orchestrator.index("cr3_rollback::run_test(")
        retention_phase = (ROOT / "src/boot/orchestrator/cr3_retention_audit.rs").read_text(
            encoding="utf-8"
        )
        rollback_checkpoint = retention_phase.index('"post_cr3_rollback"')
        finalizer_call = self.orchestrator.index("terminal_checks::finalize_bootstrap(")
        self.assertLess(rollback_call, finalizer_call)
        self.assertIn("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED", retention_phase)
        self.assertLess(
            retention_phase.index("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED"),
            rollback_checkpoint,
        )
        self.assertIn("bootstrap_stack.start()", self.orchestrator[finalizer_call:])
        self.assertIn("bootstrap_stack.end()", self.orchestrator[finalizer_call:])
        self.assertNotIn('"final_runtime_ready"', self.orchestrator)

    def test_final_stack_audit_precedes_terminal_profile_dispatch(self) -> None:
        ordered = (
            "audit_bootstrap_stack(",
            '"[STACK] phase=final_runtime_ready stack_bytes="',
            "ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED",
            "ZYROS_CR3_ROLLBACK_RESUMED",
            'feature = "qemu-ist-test"',
            'feature = "qemu-exception-test"',
            "ZYROS_BOOT_MESSAGE_COMPLETE",
            "arch::x86_64::halt_forever()",
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))

    def test_stack_audit_failure_remains_fail_closed(self) -> None:
        self.assertIn('report_bootstrap_stack_audit_failure("final runtime ready", error)', self.phase)
        self.assertIn("Err(error)", self.phase)
        self.assertIn("audit_bootstrap_stack(", self.phase)

    def test_ist_exception_and_normal_terminal_profiles_are_preserved(self) -> None:
        self.assertIn('feature = "qemu-ist-test"', self.phase)
        self.assertIn('core::arch::asm!("int3")', self.phase)
        self.assertIn('feature = "qemu-exception-test"', self.phase)
        self.assertIn('not(feature = "qemu-cr3-rollback-test")', self.phase)
        self.assertIn('"[ OK ] ZyrOS is alive. CPU halted safely.', self.phase)
        self.assertIn("ZYROS_BOOT_MESSAGE_COMPLETE", self.phase)

    def test_phase_does_not_switch_cr3_or_change_allocator_ownership(self) -> None:
        for forbidden in (
            "write_cr3",
            "switch_to_candidate_then_raise_ud",
            "arm_transition_rollback",
            "PhysicalFrameAllocator",
            "BuddyZoneManager",
            "restore_pmm_after_capacity_failure",
            "alloc::",
            "Vec<",
            "Box<",
            "std::",
        ):
            self.assertNotIn(forbidden, self.phase)

    def test_project_metadata_guard_tracks_the_extracted_phase(self) -> None:
        checker = METADATA_CHECKER.read_text(encoding="utf-8")
        self.assertIn(
            'terminal_checks = read("src/boot/orchestrator/terminal_checks.rs")',
            checker,
        )
        self.assertIn('"terminal_checks::finalize_bootstrap(" in main', checker)
        self.assertIn(r"finalize_bootstrap\s*\(", checker)
        self.assertNotIn('"stack_start," in terminal_checks', checker)
        self.assertIn('"ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED" in terminal_checks', checker)
        self.assertIn('"ZYROS_BOOT_MESSAGE_COMPLETE" in terminal_checks', checker)


if __name__ == "__main__":
    unittest.main()
