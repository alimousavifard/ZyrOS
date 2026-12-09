#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Source-level guards for NX transaction macro binding order."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "src" / "arch" / "x86_64" / "buddy_page_table.rs"


class NxTransactionSourceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.source = SOURCE.read_text(encoding="utf-8")
        start = cls.source.index("fn commit_hhdm_nx_transition(")
        end = cls.source.index("\n/// Validate every precondition", start)
        cls.function = cls.source[start:end]

    def test_rollback_macro_is_defined_after_captured_local_state(self) -> None:
        snapshots = self.function.index("let mut snapshots =")
        cpu = self.function.index("let cpu = unsafe { TlbCpuState::capture() };")
        macro = self.function.index("macro_rules! rollback_and_verify")
        self.assertLess(snapshots, macro)
        self.assertLess(cpu, macro)

    def test_all_rollback_macro_invocations_follow_its_definition(self) -> None:
        macro = self.function.index("macro_rules! rollback_and_verify")
        invocations = [
            index
            for index in range(len(self.function))
            if self.function.startswith("rollback_and_verify!()", index)
        ]
        self.assertGreaterEqual(len(invocations), 5)
        self.assertTrue(all(index > macro for index in invocations))

    def test_macro_keeps_the_original_rollback_contract(self) -> None:
        macro_start = self.function.index("macro_rules! rollback_and_verify")
        macro_end = self.function.index("// Retain every local", macro_start)
        macro = self.function[macro_start:macro_end]
        for required in (
            "rollback_and_verify_hhdm_nx_transaction(",
            "&snapshots",
            "cpu,",
            "checkpoint_namespace",
            "&mut stack_checkpoint",
        ):
            self.assertIn(required, macro)


if __name__ == "__main__":
    unittest.main()
