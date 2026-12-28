#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for K-04D5 Buddy experiment orchestration extraction."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "buddy_experiment.rs"


class BuddyExperimentPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")

    def test_phase_and_call_are_gated_by_the_existing_qemu_feature(self) -> None:
        gate = '#[cfg(feature = "qemu-buddy-page-table-test")]'
        self.assertIn(gate + "\nmod buddy_experiment;", self.orchestrator)
        call = self.orchestrator.index("buddy_experiment::run(")
        call_gate = self.orchestrator.rfind(gate, 0, call)
        self.assertGreaterEqual(call_gate, 0)

    def test_phase_borrows_existing_validated_inputs(self) -> None:
        for item in (
            "active_page_table: &PageTableInspector<'_>",
            "direct_map: &DirectMapView",
            "reservations: &dyn MemoryReservationSource",
            "levels: u8",
            "physical_address_bits: u8",
            "stack_start: u64",
            "stack_end: u64",
        ):
            self.assertIn(item, self.phase)
        self.assertIn("#[inline(never)]", self.phase)

    def test_architecture_experiment_is_called_once_without_reimplementing_nx(self) -> None:
        self.assertEqual(self.phase.count("arch::x86_64::buddy_page_table::run("), 1)
        self.assertIn("report_bootstrap_stack_checkpoint,", self.phase)
        self.assertNotIn("protect_4k(", self.phase)
        self.assertNotIn("write_cr3", self.phase)
        self.assertNotIn('asm!("mov cr3', self.phase)

    def test_ordered_experiment_and_nx_diagnostics_are_preserved(self) -> None:
        markers = (
            "pre_buddy_page_table_experiment",
            "post_buddy_page_table_experiment",
            "post_page_table_experiments",
            "post_hhdm_nx_audit",
        )
        positions = []
        for marker in markers:
            self.assertEqual(self.phase.count(f'"{marker}"'), 1, marker)
            positions.append(self.phase.index(f'"{marker}"'))
        self.assertEqual(positions, sorted(positions))
        for diagnostic in (
            "[BUDDY-HHDM-NX-PREFLIGHT]",
            "[BUDDY-HHDM-NX-ROLLBACK-TEST]",
            "[BUDDY-HHDM-NX-COMMIT]",
            "ZYROS_BUDDY_HHDM_NX_ROLLBACK_TEST_PASSED",
            "ZYROS_BUDDY_HHDM_NX_PREFLIGHT_PASSED",
            "ZYROS_BUDDY_HHDM_NX_COMMIT_PASSED",
            "ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED",
        ):
            self.assertIn(diagnostic, self.phase)


if __name__ == "__main__":
    unittest.main()
