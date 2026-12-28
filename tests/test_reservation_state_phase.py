#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04B2B1 typed reservation/reclaim audit phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
RESERVATION_STATE = (
    ROOT / "src" / "boot" / "orchestrator" / "reservation_state.rs"
)


class ReservationStatePhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = RESERVATION_STATE.read_text(encoding="utf-8")

    def test_reservation_state_module_is_registered_in_canonical_order(self) -> None:
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("reservation_state", module_names)

    def test_reservation_coverage_uses_typed_read_only_evidence(self) -> None:
        self.assertIn("reservation_state::audit_coverage(", self.orchestrator)
        self.assertIn("ReservationCoverageEvidence", self.phase)
        self.assertIn(
            "memory_inventory::audit_reservation_coverage(boot_info, reservations)",
            self.phase,
        )
        self.assertIn(
            "reservations: &MemoryReservationRegistry<'_>",
            self.phase,
        )
        self.assertLess(
            self.orchestrator.index("reservation_state::audit_coverage("),
            self.orchestrator.index('"post_reservation_coverage_audit"'),
        )
        self.assertLess(
            self.orchestrator.index('"post_reservation_coverage_audit"'),
            self.orchestrator.index("reservation_evidence.report()"),
        )

    def test_reclaim_readiness_inputs_retain_all_original_audit_contracts(self) -> None:
        for field in (
            "inspector: &'a PageTableInspector<'inspector>",
            "page_table_frames: &'a [PageTableFrameRecord]",
            "page_table_report: PageTableOwnershipReport",
            "direct_map_report: DirectMapAuditReport",
            "reservations: &'a MemoryReservationRegistry<'registry>",
            "hhdm_offset: u64",
            "idtr_base: u64",
            "idtr_limit: u16",
            "gdtr_base: u64",
            "gdtr_limit: u16",
            "task_state_segment: Option<(u64, u64)>",
            "ldtr_selector: u16",
            "interrupts_enabled: bool",
            "bootstrap_stack: KernelImageSegment",
            "current_rsp: u64",
        ):
            self.assertIn(field, self.phase)

    def test_reclaim_audit_forwards_every_input_in_original_argument_order(self) -> None:
        start = self.phase.index(
            "memory_inventory::audit_bootloader_reclaim_readiness("
        )
        end = self.phase.index(")?;", start)
        call = self.phase[start:end]
        forwarded = (
            "inputs.inspector",
            "boot_info",
            "inputs.page_table_frames",
            "inputs.page_table_report",
            "inputs.direct_map_report",
            "inputs.reservations",
            "inputs.hhdm_offset",
            "inputs.idtr_base",
            "inputs.idtr_limit",
            "inputs.gdtr_base",
            "inputs.gdtr_limit",
            "inputs.task_state_segment",
            "inputs.ldtr_selector",
            "inputs.interrupts_enabled",
            "inputs.bootstrap_stack",
            "inputs.current_rsp",
        )
        positions = [call.index(value) for value in forwarded]
        self.assertEqual(positions, sorted(positions))

    def test_one_shot_snapshot_and_reclaim_token_are_returned_together(self) -> None:
        self.assertIn("pub(super) boot_info: BootInfoSnapshot", self.phase)
        self.assertIn("pub(super) reclaim: BootloaderReclaimEvidence", self.phase)
        self.assertIn(
            "audit_bootloader_reclaim_readiness(\n        inputs.inspector,\n        boot_info,",
            self.phase,
        )
        self.assertIn("Ok(ReclaimReadinessEvidence { boot_info, reclaim })", self.phase)
        self.assertIn("let reservation_state::ReclaimReadinessEvidence", self.orchestrator)

    def test_stack_checkpoints_and_fail_closed_markers_remain_in_orchestrator(self) -> None:
        for marker in (
            '"post_reservation_coverage_audit"',
            '"pre_reclaim_contract_test"',
            '"post_reclaim_contract"',
            "ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED",
            "ZYROS_BOOTLOADER_RECLAIM_READINESS_PASSED",
        ):
            self.assertIn(marker, self.orchestrator)
        self.assertLess(
            self.orchestrator.index('"post_reservation_coverage_audit"'),
            self.orchestrator.index('"pre_reclaim_contract_test"'),
        )
        self.assertLess(
            self.orchestrator.index('"post_reclaim_contract"'),
            self.orchestrator.index("reservation_state::audit_reclaim_readiness("),
        )
        self.assertLess(
            self.orchestrator.index("reservation_state::audit_reclaim_readiness("),
            self.orchestrator.index("pmm_preparation::prepare_reclaim_map("),
        )

    def test_phase_does_not_construct_reservations_or_mutate_memory(self) -> None:
        for forbidden in (
            "MemoryReservationRegistry::new_uninit",
            ".reserve(",
            "reserve_virtual_range(",
            "reserve_runtime_object_range(",
            "write_page_table",
            "set_page_table",
            "PhysicalFrameAllocator",
            "BootloaderReclaimMap::prepare",
            "Vec<",
            "Box<",
        ):
            self.assertNotIn(forbidden, self.phase)

    def test_phase_helpers_keep_separate_stack_frames(self) -> None:
        self.assertGreaterEqual(self.phase.count("#[inline(never)]"), 2)


if __name__ == "__main__":
    unittest.main()
