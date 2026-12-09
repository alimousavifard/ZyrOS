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


class PhysicalAliasAuditWorkspaceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        source = SOURCE.read_text(encoding="utf-8")
        start = source.index("fn audit_physical_aliases(")
        end = source.index("\nfn align_up", start)
        cls.audit = source[start:end]

    def test_alias_audit_does_not_allocate_a_full_table_frame_scratch_array(self) -> None:
        self.assertNotIn("let mut writable_table_frames", self.audit)
        self.assertIn("let mut writable_table_frame_seen = false;", self.audit)

    def test_unique_table_frames_are_counted_from_prior_executable_aliases(self) -> None:
        self.assertIn("other_index < record_index", self.audit)
        self.assertIn("other.permissions().is_executable()", self.audit)
        self.assertIn(
            "other.table_physical_address() == alias.table_physical_address()",
            self.audit,
        )
        self.assertIn("if !writable_table_frame_seen", self.audit)
        self.assertIn("writable_table_frame_count >= storage.len()", self.audit)

    def test_duplicate_leaf_slot_rejection_remains_fail_closed(self) -> None:
        self.assertIn(
            "other.table_physical_address() == alias.table_physical_address()",
            self.audit,
        )
        self.assertIn("other.entry_index() == alias.entry_index()", self.audit)
        self.assertIn(
            "one executable leaf-table slot is reachable through multiple aliases",
            self.audit,
        )


if __name__ == "__main__":
    unittest.main()
