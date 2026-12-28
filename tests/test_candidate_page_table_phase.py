#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04D1 detached candidate-table phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "candidate_page_table.rs"
BUDDY_COMMIT = ROOT / "src" / "boot" / "orchestrator" / "buddy_commit.rs"
WORKSPACES = ROOT / "src" / "boot" / "workspaces.rs"
PAGING_BUILD = ROOT / "src" / "arch" / "x86_64" / "paging_build.rs"
CR3_GATE = ROOT / "src" / "boot" / "orchestrator" / "cr3_gate.rs"


class CandidatePageTablePhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")
        self.buddy_commit = BUDDY_COMMIT.read_text(encoding="utf-8")
        self.workspaces = WORKSPACES.read_text(encoding="utf-8")
        self.paging_build = PAGING_BUILD.read_text(encoding="utf-8")
        self.cr3_gate = CR3_GATE.read_text(encoding="utf-8")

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

    def test_nonrollback_gate_retention_recovers_the_owned_workspaces(self) -> None:
        # GATE-01 commits the candidate root first; only then are the
        # owned workspaces recovered, live (active) table frames
        # retired to the kernel owner, and unused frames zeroed and
        # returned. Live frames are never zeroed or freed.
        gate = self.cr3_gate.index("let gate_outcome = run(GateInputs {")
        transfer = self.cr3_gate.index(
            "critical_page_table.into_detached_frame_workspaces()", gate
        )
        frame_loop = self.cr3_gate.index(
            "for (index, slot) in critical_table_frames.iter_mut().enumerate()",
            transfer,
        )
        active_branch = self.cr3_gate.index(
            "if critical_table_frame_active[index] {", frame_loop
        )
        retire = self.cr3_gate.index(
            "frame_allocator.retire_frame(frame)", active_branch
        )
        retained_membership = self.cr3_gate.index(
            "gate_retained_addresses[..gate_retained_count].contains(&address)",
            retire,
        )
        zero = self.cr3_gate.index("window.zero_fill();", retained_membership)
        release = self.cr3_gate.index("frame_allocator.free_frame(frame)", zero)
        accounting = self.cr3_gate.index(
            "critical_table_frames_retained != candidate_table_used", release
        )
        self.assertLess(gate, transfer)
        self.assertLess(transfer, frame_loop)
        self.assertLess(frame_loop, active_branch)
        self.assertLess(active_branch, retire)
        self.assertLess(retire, retained_membership)
        self.assertLess(retained_membership, zero)
        self.assertLess(zero, release)
        self.assertLess(release, accounting)
        self.assertIn(
            "critical_table_frames_returned + critical_table_frames_retained",
            self.cr3_gate[accounting:accounting + 400],
        )
        self.assertIn(
            "frame_allocator.retained_frames() != critical_table_frames_retained as u64",
            self.cr3_gate[accounting:accounting + 400],
        )
        self.assertNotIn("drop(critical_page_table);", self.cr3_gate[transfer:frame_loop])
        self.assertIn(
            "let (mut critical_table_frames, critical_table_frame_active)",
            self.cr3_gate[transfer - 200:transfer + 200],
        )


if __name__ == "__main__":
    unittest.main()
