#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Source-level regression checks for the BSS-backed critical table-token pool."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKSPACES = (ROOT / "src/boot/workspaces.rs").read_text(encoding="utf-8")
ORCHESTRATOR = ((ROOT / "src/boot/orchestrator/mod.rs").read_text(encoding="utf-8") + (ROOT / "src/boot/orchestrator/phases.rs").read_text(encoding="utf-8"))
CANDIDATE_PAGE_TABLE = (ROOT / "src/boot/orchestrator/candidate_page_table.rs").read_text(encoding="utf-8")
WORKFLOW = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")


class CriticalTableWorkspaceTests(unittest.TestCase):
    def test_token_storage_is_raw_bss_backing_not_static_lifetime_tokens(self) -> None:
        self.assertIn('.bss.zyros_critical_table_frame_tokens', WORKSPACES)
        self.assertRegex(
            WORKSPACES,
            re.escape("[MaybeUninit<u64>;") + r"\s*CRITICAL_TABLE_FRAME_TOKEN_STORAGE_WORDS\s*]",
        )
        self.assertIn("size_of::<Option<PhysicalFrame<'static>>>()", WORKSPACES)
        self.assertNotIn(
            "static mut ZYROS_CRITICAL_TABLE_FRAME_TOKEN_STORAGE: [MaybeUninit<Option<PhysicalFrame<'static>>>",
            WORKSPACES,
        )

    def test_typed_token_view_is_bound_to_the_live_allocator_lifetime(self) -> None:
        self.assertIn("_allocator: &PhysicalFrameAllocator<'allocator, S>", WORKSPACES)
        self.assertIn("&'slots mut [Option<PhysicalFrame<'allocator>>]", WORKSPACES)
        self.assertIn("'allocator: 'slots", WORKSPACES)
        self.assertIn("pointer.add(index).write(None)", WORKSPACES)

    def test_orchestrator_uses_workspace_instead_of_local_512_token_array(self) -> None:
        # The orchestrator passes the paired BSS slices into the extracted
        # phase; that phase owns initialization and token-view construction.
        self.assertIn("critical_table_frame_storage,", ORCHESTRATOR)
        self.assertIn("critical_table_frame_active,", ORCHESTRATOR)
        candidate_call = ORCHESTRATOR.index("candidate_page_table::initialize(")
        self.assertNotIn("BootWorkspaces::initialize_critical_table_frame_storage(", ORCHESTRATOR)
        # A later bitmap reset is intentionally retained by the table-frame reclaim path.
        self.assertNotIn("critical_table_frame_active.fill(false)", ORCHESTRATOR[:candidate_call])
        self.assertIn("BootWorkspaces::initialize_critical_table_frame_storage(", CANDIDATE_PAGE_TABLE)
        self.assertIn("table_frame_active.fill(false)", CANDIDATE_PAGE_TABLE)
        self.assertNotIn(
            "let mut critical_table_frames: [Option<memory::PhysicalFrame<'_>>;",
            ORCHESTRATOR,
        )

    def test_ci_inspects_the_bss_workspace_symbols(self) -> None:
        self.assertIn("nm -S -n \"$ELF\"", WORKFLOW)
        self.assertIn("ZYROS_CRITICAL_TABLE_FRAME_TOKEN_STORAGE", WORKFLOW)
        self.assertIn("ZYROS_CRITICAL_TABLE_FRAME_ACTIVE_STORAGE", WORKFLOW)

    def test_reclaim_contract_test_has_before_and_after_stack_checkpoints(self) -> None:
        before = ORCHESTRATOR.index('"pre_reclaim_contract_test"')
        test = ORCHESTRATOR.index("test_bootloader_reclaim_contract()")
        after = ORCHESTRATOR.index('"post_reclaim_contract"')
        self.assertLess(before, test)
        self.assertLess(test, after)


if __name__ == "__main__":
    unittest.main()
