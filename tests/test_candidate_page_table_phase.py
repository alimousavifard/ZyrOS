#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04D1 detached candidate-table phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASE = ROOT / "src" / "boot" / "orchestrator" / "candidate_page_table.rs"
WORKSPACES = ROOT / "src" / "boot" / "workspaces.rs"


class CandidatePageTablePhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = ORCHESTRATOR.read_text(encoding="utf-8")
        self.phase = PHASE.read_text(encoding="utf-8")
        self.workspaces = WORKSPACES.read_text(encoding="utf-8")

    def test_phase_is_registered_in_canonical_module_order(self) -> None:
        expected = (
            "mod buddy_planning;\nmod buddy_rehearsal;\nmod candidate_page_table;\n"
            "mod descriptor_state;\nmod frame_smoke_test;\nmod machine_inventory;\n"
            "mod pmm_preparation;\nmod reservation_build;\nmod reservation_state;"
        )
        self.assertIn(expected, self.orchestrator)

    def test_orchestrator_calls_the_phase_at_the_original_stack_checkpoint(self) -> None:
        call = self.orchestrator.index("candidate_page_table::initialize(")
        error_report = self.orchestrator.index(
            '"[FAIL] Complete kernel-image detached page-table initialization: "'
        )
        checkpoint = self.orchestrator.index('"post_candidate_table_pool_init"')
        mapping_inventory = self.orchestrator.index("let empty_mapping")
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

    def test_final_buddy_handoff_and_mapping_work_remain_in_orchestrator(self) -> None:
        self.assertIn("let final_handoff_domain", self.orchestrator)
        self.assertIn("prepare_buddy_batch_preflight(", self.orchestrator)
        self.assertIn("ZYROS_BUDDY_OWNERSHIP_COMMITTED", self.orchestrator)
        self.assertIn("populate_allocatable_hhdm(", self.orchestrator)
        self.assertIn("audit_buddy_hhdm_admission(", self.orchestrator)


if __name__ == "__main__":
    unittest.main()
