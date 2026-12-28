#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for typed boot-phase handoff boundaries."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128


class CapturedBootStateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.source = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))

    def test_captured_state_carries_the_validated_boot_inputs(self) -> None:
        self.assertIn("pub(super) struct CapturedBootState {", self.source)
        for field in (
            "workspaces: BootWorkspaces",
            "boot_info: boot::BootInfoSnapshot",
            "early_stack_start: u64",
            "early_stack_end: u64",
            "limine_base_revision: u64",
        ):
            self.assertIn(field, self.source)

    def test_post_boot_info_phase_remains_non_inlined_and_typed(self) -> None:
        self.assertIn(
            "#[inline(never)]\npub(super) fn run_after_boot_info(captured_boot_state: CapturedBootState) -> !",
            self.source,
        )
        self.assertIn(
            "let CapturedBootState {\n"
            "        workspaces: boot_workspaces,\n"
            "        boot_info,\n"
            "        early_stack_start,\n"
            "        early_stack_end,\n"
            "        limine_base_revision,\n"
            "    } = captured_boot_state;",
            self.source,
        )

    def test_capture_precedes_typed_handoff_and_stack_checkpoints_remain(self) -> None:
        capture = self.source.index(
            "let boot_info = boot::capture::capture_and_validate("
        )
        handoff = self.source.index(
            "let captured_boot_state = CapturedBootState {"
        )
        call = self.source.index("phases::run_after_boot_info(captured_boot_state)")
        self.assertLess(capture, handoff)
        self.assertLess(handoff, call)
        self.assertIn('"post_boot_info_capture"', self.source)
        self.assertIn('"post_boot_info_phase_handoff"', self.source)


if __name__ == "__main__":
    unittest.main()
