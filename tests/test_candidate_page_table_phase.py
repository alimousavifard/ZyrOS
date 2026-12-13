#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04D1 detached candidate-table phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASE = ROOT / "src" / "boot" / "orchestrator" / "candidate_page_table.rs"
BUDDY_COMMIT = ROOT / "src" / "boot" / "orchestrator" / "buddy_commit.rs"
WORKSPACES = ROOT / "src" / "boot" / "workspaces.rs"
PAGING_BUILD = ROOT / "src" / "arch" / "x86_64" / "paging_build.rs"


class CandidatePageTablePhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = ORCHESTRATOR.read_text(encoding="utf-8")
        self.phase = PHASE.read_text(encoding="utf-8")
        self.buddy_commit = BUDDY_COMMIT.read_text(encoding="utf-8")
        self.workspaces = WORKSPACES.read_text(encoding="utf-8")
        self.paging_build = PAGING_BUILD.read_text(encoding="utf-8")

    def test_candidate_page_table_module_is_registered_in_canonical_order(self) -> None:
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("candidate_page_table", module_names)

    def test_orchestrator_calls_the_phase_at_the_original_stack_checkpoint(self) -> None:
        call = self.orchestrator.index("candidate_page_table::initialize(")
        error_report = self.orchestrator.index(
            '"[FAIL] Complete kernel-image detached page-table initialization: "'
        )
        checkpoint = self.orchestrator.index('"post_candidate_table_pool_init"')
        mapping_inventory = self.orchestrator.index("critical_mapping_inventory::build(")
        self.assertLess(call, error_report)
        self.assertLess(error_report, checkpoint)
        self.assertLess(checkpoint, mapping_inventory)

    def test_phase_uses_the_existing_one_shot_bss_workspace(self) -> None:
        self.assertIn("BootWorkspaces::initialize_critical_table_frame_storage(", self.phase)
        self.assertIn("table_frame_active.fill(false);", self.phase)
        self.assertIn("CRITICAL_TABLE_FRAME_CAPACITY", self.workspaces)
        self.assertIn("pub(crate) critical_table_frame_storage:", self.workspaces)
        self.assertIn("pub(crate) critical_table_frame_active:", self.workspaces)

    def test_every_table_frame_is_issued_by_the_original_pmm(self) -> None:
        self.assertIn("for slot in table_frames.iter_mut()", self.phase)
        self.assertIn("allocate_frame_or_halt(", self.phase)
        self.assertIn(
            '"Complete kernel address-space page-table frame allocation"',
            self.phase,
        )
        self.assertIn(
            '"[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\\r\\n"',
            self.phase,
        )
        self.assertIn("&mut frame_allocator", self.orchestrator)

    def test_unsafe_builder_contract_is_explicit_and_preserved(self) -> None:
        self.assertIn("pub(super) unsafe fn initialize", self.phase)
        self.assertIn("# Safety", self.phase)
        for requirement in (
            "still-active HHDM",
            "exclusive 4 KiB frame",
            "same validated physical-memory domain",
            "one-shot BSS workspaces",
            "CRITICAL_TABLE_FRAME_CAPACITY",
            "must not create another",
        ):
            self.assertIn(requirement, self.phase)
        self.assertEqual(self.phase.count("unsafe {"), 1)
        self.assertIn("DetachedPageTable::new(", self.phase)
        self.assertIn("page_table_levels", self.orchestrator)
        self.assertIn("physical_address_bits", self.phase)

    def test_constructor_error_and_debug_diagnostics_remain_at_the_caller(self) -> None:
        self.assertIn(
            '"[FAIL] Complete kernel-image detached page-table initialization: "',
            self.orchestrator,
        )
        self.assertIn(
            '"[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\\r\\n"',
            self.orchestrator,
        )
        call_start = self.orchestrator.index("candidate_page_table::initialize(")
        self.assertIn("Err(error) => {", self.orchestrator[call_start:])

    def test_phase_is_non_inlined_and_does_not_change_paging_state(self) -> None:
        self.assertIn("#[inline(never)]", self.phase)
        for forbidden in (
            "mov cr3",
            "write_cr3",
            "invlpg",
            "tlb::",
            ".protect_",
            ".map_",
            ".unmap_",
            ".commit(",
            "Vec<",
            "Box<",
            "alloc::",
            "std::",
        ):
            self.assertNotIn(forbidden, self.phase.lower())

    def test_final_buddy_handoff_remains_in_orchestrator_and_hhdm_has_its_phase(self) -> None:
        self.assertIn("let final_handoff_domain", self.orchestrator)
        self.assertIn("prepare_buddy_batch_preflight(", self.orchestrator)
        self.assertIn("buddy_commit::commit_and_validate_runtime(", self.orchestrator)
        self.assertIn("ZYROS_BUDDY_OWNERSHIP_COMMITTED", self.buddy_commit)
        self.assertIn("candidate_hhdm::prepare(", self.orchestrator)
        self.assertNotIn("populate_allocatable_hhdm(", self.orchestrator)
        self.assertNotIn("audit_buddy_hhdm_admission(", self.orchestrator)


    def test_nonempty_detached_workspace_transfer_is_explicitly_unsafe(self) -> None:
        start = self.paging_build.index("pub unsafe fn into_detached_frame_workspaces(")
        doc_start = self.paging_build.rfind(
            "    /// Consume a detached hierarchy", 0, start
        )
        end = self.paging_build.index(
            "/// Consume an empty detached hierarchy", start
        )
        method = self.paging_build[doc_start:end]
        self.assertIn("Unlike `into_empty_frame_workspace`", method)
        self.assertIn("does not require", method)
        self.assertIn("never been loaded into CR3", method)
        self.assertIn("no CPU or external code retains or uses", method)
        self.assertIn("(self.table_frames, self.table_frame_active)", method)
        self.assertNotIn("validate_empty_workspace", method)
        self.assertNotIn("free_frame(", method)

    def test_nonrollback_reclaim_recovers_the_owned_workspaces_before_release(self) -> None:
        state_capture = self.orchestrator.index(
            "let current_paging_state = unsafe { arch::x86_64::activation::PagingCpuState::capture() }"
        )
        root_guard = self.orchestrator.index(
            "== candidate_root_physical_address", state_capture
        )
        transfer = self.orchestrator.index(
            "critical_page_table.into_detached_frame_workspaces()", root_guard
        )
        frame_loop = self.orchestrator.index(
            "for slot in critical_table_frames.iter_mut()", transfer
        )
        zero = self.orchestrator.index("window.zero_fill();", frame_loop)
        release = self.orchestrator.index("frame_allocator.free_frame(frame)", zero)
        bitmap_reset = self.orchestrator.index(
            "critical_table_frame_active.fill(false);", release
        )
        accounting = self.orchestrator.index(
            "critical_table_frames.iter().any(Option::is_some)", bitmap_reset
        )
        self.assertLess(state_capture, root_guard)
        self.assertLess(root_guard, transfer)
        self.assertLess(transfer, frame_loop)
        self.assertLess(frame_loop, zero)
        self.assertLess(zero, release)
        self.assertLess(release, bitmap_reset)
        self.assertLess(bitmap_reset, accounting)
        self.assertNotIn("drop(critical_page_table);", self.orchestrator[transfer:frame_loop])
        self.assertIn(
            "let (mut critical_table_frames, critical_table_frame_active)",
            self.orchestrator[transfer - 200:transfer + 200],
        )


if __name__ == "__main__":
    unittest.main()
