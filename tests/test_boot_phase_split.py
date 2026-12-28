#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Source-level regression tests for the early/post-BootInfo frame split."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
CANDIDATE_PAGE_TABLE = ROOT / "src" / "boot" / "orchestrator" / "candidate_page_table.rs"


class BootPhaseSplitTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.source = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        cls.candidate_phase = CANDIDATE_PAGE_TABLE.read_text(encoding="utf-8")
        cls.run_start = cls.source.index("pub(crate) fn run() -> ! {")
        handoff = re.search(
            r"(?m)^[ \t]*phases::run_after_boot_info\(\s*captured_boot_state\s*\)[ \t]*$",
            cls.source[cls.run_start :],
        )
        if handoff is None:
            raise AssertionError("typed CapturedBootState handoff call was not found")
        cls.handoff_call = cls.run_start + handoff.start()
        cls.helper_marker = "#[inline(never)]\npub(super) fn run_after_boot_info("
        cls.helper_start = cls.source.index(cls.helper_marker)

    def test_early_run_frame_does_not_own_late_page_table_pool(self) -> None:
        early_body = self.source[self.run_start : self.handoff_call]
        self.assertNotIn("CRITICAL_TABLE_FRAME_CAPACITY", early_body)
        self.assertNotIn("critical_table_frames", early_body)
        self.assertNotIn("critical_table_frame_active", early_body)

    def test_post_boot_info_helper_is_a_non_inlined_frame(self) -> None:
        self.assertGreater(self.helper_start, self.handoff_call)
        helper_body = self.source[self.helper_start :]
        # The post-BootInfo frame delegates the bounded table-pool work to its
        # own non-inlined typed phase; the implementation now lives there.
        candidate_call = helper_body.index("candidate_page_table::initialize(")
        self.assertNotIn("BootWorkspaces::initialize_critical_table_frame_storage(", helper_body)
        # The later reset belongs to the independent table-frame reclamation path.
        self.assertNotIn("critical_table_frame_active.fill(false)", helper_body[:candidate_call])
        self.assertIn("#[inline(never)]", self.candidate_phase)
        self.assertIn("BootWorkspaces::initialize_critical_table_frame_storage(", self.candidate_phase)
        self.assertIn("table_frame_active.fill(false)", self.candidate_phase)
        self.assertNotIn("let mut critical_table_frames: [Option<memory::PhysicalFrame", helper_body)

    def test_phase_handoff_occurs_after_boot_info_capture(self) -> None:
        early_body = self.source[self.run_start : self.handoff_call]
        capture = early_body.index("boot::capture::capture_and_validate(")
        checkpoint = early_body.index('"post_boot_info_capture"')
        self.assertLess(capture, checkpoint)
        helper_body = self.source[self.helper_start :]
        self.assertIn('"post_boot_info_phase_handoff"', helper_body)

    def test_workspace_ownership_bundle_is_moved_to_late_phase(self) -> None:
        early_body = self.source[self.run_start : self.handoff_call]
        self.assertIn("let boot_workspaces = match BootWorkspaces::acquire()", early_body)
        self.assertNotIn("let BootWorkspaces {", early_body)
        helper_body = self.source[self.helper_start :]
        self.assertIn("let BootWorkspaces {", helper_body)
        self.assertIn("} = boot_workspaces;", helper_body)


if __name__ == "__main__":
    unittest.main()
