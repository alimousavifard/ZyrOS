#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04B2A typed descriptor-state capture phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
DESCRIPTOR_STATE = ROOT / "src" / "boot" / "orchestrator" / "descriptor_state.rs"


class DescriptorStatePhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.capture = DESCRIPTOR_STATE.read_text(encoding="utf-8")

    def test_descriptor_state_phase_is_registered_and_called_after_inventory(self) -> None:
        self.assertIn("mod descriptor_state;", self.orchestrator)
        inventory = self.orchestrator.index(
            "machine_inventory::audit_active_page_table_ownership_and_hhdm("
        )
        capture = self.orchestrator.index(
            "descriptor_state::capture(&page_table_inspector)"
        )
        checkpoint = self.orchestrator.index('"post_descriptor_state_capture"')
        reservation_setup = self.orchestrator.index(
            "reservation_build::build("
        )
        self.assertLess(inventory, capture)
        self.assertLess(capture, checkpoint)
        self.assertLess(checkpoint, reservation_setup)

    def test_capture_preserves_descriptor_contract_and_register_reads(self) -> None:
        for token in (
            "test_task_state_segment_descriptor_contract()",
            "read_current_idtr()",
            "read_current_gdtr()",
            "read_current_cs_selector()",
            "read_current_ss_selector()",
            "read_current_tr_selector()",
            "read_current_ldtr_selector()",
            "inspect_active_task_state_segment(page_table_inspector, gdtr)",
        ):
            self.assertIn(token, self.capture)

    def test_capture_fails_closed_for_active_ldt_and_invalid_tss(self) -> None:
        self.assertIn("if ldtr_selector != 0", self.capture)
        self.assertIn("ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED", self.capture)
        self.assertIn("ZYROS_TSS_INSPECTION_FAILED", self.capture)
        self.assertIn("no active kernel-owned TSS backing range", self.capture)
        self.assertIn("halt_forever()", self.capture)

    def test_typed_evidence_retains_all_later_activation_inputs(self) -> None:
        for field in (
            "idtr: DescriptorTableRegister",
            "gdtr: DescriptorTableRegister",
            "cs_selector: u16",
            "ss_selector: u16",
            "tr_selector: u16",
            "ldtr_selector: u16",
            "current_tss: Option<TaskStateSegment>",
        ):
            self.assertIn(field, self.capture)
        for field in (
            "idtr,",
            "gdtr,",
            "cs_selector,",
            "ss_selector,",
            "tr_selector,",
            "ldtr_selector,",
            "current_tss,",
        ):
            self.assertIn(field, self.orchestrator)

    def test_capture_is_read_only_and_keeps_a_separate_stack_frame(self) -> None:
        self.assertIn("#[inline(never)]", self.capture)
        self.assertNotIn("MemoryReservationRegistry", self.capture)
        self.assertNotIn("PhysicalFrameAllocator", self.capture)
        self.assertNotIn("write_page_table", self.capture)
        self.assertNotIn("set_page_table", self.capture)
        self.assertNotIn("Vec<", self.capture)
        self.assertNotIn("Box<", self.capture)

    def test_descriptor_checkpoint_remains_at_original_phase_boundary(self) -> None:
        capture = self.orchestrator.index(
            "descriptor_state::capture(&page_table_inspector)"
        )
        checkpoint = self.orchestrator.index('"post_descriptor_state_capture"')
        self.assertLess(capture, checkpoint)
        self.assertIn("let task_state_segment_range = current_tss.map(", self.orchestrator)


if __name__ == "__main__":
    unittest.main()
