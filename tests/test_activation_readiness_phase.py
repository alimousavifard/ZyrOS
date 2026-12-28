#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04D4 read-only activation-readiness phase.

The phase still audits the pre-gate NO-GO (blocker 19 only); GATE-01
then runs the production rollback probe and activation at the gate
point in every non-rollback profile, while the rollback profile
keeps the terminal NO-GO line.
"""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "activation_readiness.rs"
CR3_ROLLBACK = ROOT / "src" / "boot" / "orchestrator" / "cr3_rollback.rs"
METADATA_CHECKER = ROOT / "scripts" / "check-project-metadata.py"


class ActivationReadinessPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")
        self.cr3_rollback = CR3_ROLLBACK.read_text(encoding="utf-8")

    def test_activation_readiness_module_is_registered_in_canonical_order(self) -> None:
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("activation_readiness", module_names)

    def test_phase_runs_after_candidate_hhdm_and_populated_preflight(self) -> None:
        candidate_hhdm = self.orchestrator.index("candidate_hhdm::prepare(")
        preflight = self.orchestrator.index("activation::preflight(", candidate_hhdm)
        readiness = self.orchestrator.index("activation_readiness::prepare(", preflight)
        diagnostics = self.orchestrator.index('"[READINESS] exception_gates="', readiness)
        self.assertLess(candidate_hhdm, preflight)
        self.assertLess(preflight, readiness)
        self.assertLess(readiness, diagnostics)

    def test_typed_inputs_borrow_existing_tables_and_inventory(self) -> None:
        for field in (
            "cpu_paging_state: PagingCpuState",
            "active_page_table: &'a PageTableInspector<'active_view>",
            "candidate_page_table:",
            "preflight_verified_mappings: usize",
            "critical_mappings: &'a [CriticalMapping]",
            "active_page_table_records: &'a [PageTableFrameRecord]",
            "direct_map_audit_report: KernelAddressSpaceAuditReport",
            "candidate_table_audit: CandidateTableAuditReport",
            "task_state_segment_range: Option<(u64, u64)>",
        ):
            self.assertIn(field, self.phase)
        self.assertIn("ActivationReadinessPhaseEvidence", self.phase)
        self.assertIn("pub(super) report: ActivationReadinessReport", self.phase)

    def test_phase_performs_all_readiness_audits(self) -> None:
        for audit in (
            "PagingCpuState::capture()",
            "activation::read_current_stack_pointer()",
            "activation::read_current_idtr()",
            "activation::read_current_gdtr()",
            "candidate_range_matches_active(",
            "audit_kernel_code_segment_descriptor(",
            "audit_candidate_exception_path(",
            "descriptor_tables::active_contract_valid()",
            "candidate_hhdm_frame_is_safe(",
            "ActivationReadinessEvidence {",
            "ActivationReadinessContext {",
            "readiness::evaluate(readiness_context, evidence)",
        ):
            self.assertIn(audit, self.phase)

    def test_expected_pre_gate_no_go_is_exactly_the_unverified_rollback_blocker(self) -> None:
        check = self.phase.index("pub(super) fn expected_no_go")
        body = self.phase[check:check + 650]
        self.assertNotIn("pub(super) const fn expected_no_go", self.phase)
        self.assertIn("self.report.decision() == readiness::ActivationDecision::NoGo", body)
        self.assertIn("ActivationDecision::NoGo", body)
        self.assertIn("blocker_count() == 1", body)
        self.assertIn("ActivationBlocker::RollbackMechanismNotVerified", body)
        self.assertIn("rollback_mechanism_verified: false", self.phase)

    def test_original_diagnostics_and_stack_checkpoint_remain_ordered(self) -> None:
        ordered = (
            '"[READINESS] exception_gates="',
            '"[READINESS-CHECKS] cpu_stable="',
            '"[ACTIVATION-READINESS] decision="',
            "ActivationBlocker::ALL",
            "readiness.expected_no_go()",
            '"[ OK ] Read-only activation rehearsal passed;',
            '"[TLB-PLAN] non_global="',
            '"[NO-GO] Normal boot keeps address-space activation disabled;',
            '"[GATE-PENDING] Pre-gate readiness is NO-GO with blocker 19 only;',
            '"post_activation_readiness"',
        )
        positions = [self.orchestrator.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))
        for marker in (
            "ZYROS_ACTIVATION_READINESS_FAILED",
            "ZYROS_ACTIVATION_REHEARSAL_PASSED",
            "ZYROS_ACTIVATION_READINESS_NO_GO_EXPECTED",
        ):
            self.assertIn(marker, self.orchestrator)
        # The terminal NO-GO line and its marker are rollback-profile
        # only; gate boots print GATE-PENDING instead.
        no_go = self.orchestrator.index(
            '"[NO-GO] Normal boot keeps address-space activation disabled;')
        self.assertIn('#[cfg(feature = "qemu-cr3-rollback-test")]',
                      self.orchestrator[no_go - 200:no_go])
        pending = self.orchestrator.index('"[GATE-PENDING] Pre-gate readiness')
        self.assertIn('#[cfg(not(feature = "qemu-cr3-rollback-test"))]',
                      self.orchestrator[pending - 200:pending])
        marker = self.orchestrator.index(
            "ZYROS_ACTIVATION_READINESS_NO_GO_EXPECTED")
        self.assertIn('#[cfg(feature = "qemu-cr3-rollback-test")]',
                      self.orchestrator[marker - 200:marker])

    def test_cr3_rollback_reads_candidate_from_typed_readiness_phase(self) -> None:
        marker = "// Bit 63 is the write-only CR3 no-flush control"
        rollback = self.cr3_rollback.index(marker)
        candidate_cr3 = self.cr3_rollback.index("let candidate_cr3 =", rollback)
        candidate_line = self.cr3_rollback[candidate_cr3:].splitlines()[0]
        self.assertEqual(
            candidate_line,
            "let candidate_cr3 = readiness.report.candidate_cr3_value();",
        )
        self.assertNotIn("readiness_report", self.cr3_rollback[rollback:])

    def test_audit_failure_diagnostics_are_preserved_in_phase(self) -> None:
        self.assertIn("[READINESS] GDT code descriptor audit: ", self.phase)
        self.assertIn("[READINESS] exception path audit: ", self.phase)

    def test_phase_is_non_inlined_read_only_and_does_not_commit_ownership(self) -> None:
        self.assertIn("#[inline(never)]", self.phase)
        for forbidden in (
            "write_cr3",
            "invlpg",
            "tlb::",
            "free_frame(",
            "commit_buddy",
            "BuddyZoneManager::new",
            "Vec<",
            "Box<",
            "alloc::",
            "std::",
            "asm!(",
        ):
            self.assertNotIn(forbidden.lower(), self.phase.lower())

    def test_orchestrator_no_longer_owns_architectural_readiness_audits(self) -> None:
        for moved in (
            "audit_kernel_code_segment_descriptor(",
            "audit_candidate_exception_path(",
            "candidate_hhdm_frame_is_safe(",
            "candidate_range_matches_active(",
            "ActivationReadinessEvidence {",
            "activation_readiness::evaluate(",
        ):
            self.assertNotIn(moved, self.orchestrator)

    def test_project_metadata_guard_tracks_the_extracted_phase(self) -> None:
        checker = METADATA_CHECKER.read_text(encoding="utf-8")
        self.assertIn(
            'activation_readiness = read("src/boot/orchestrator/activation_readiness.rs")',
            checker,
        )
        self.assertIn('"activation_readiness::prepare(" in main', checker)
        self.assertIn('"audit_candidate_exception_path(" in activation_readiness', checker)
        self.assertIn('"RollbackMechanismNotVerified" in activation_readiness', checker)
        self.assertIn('"pub(super) fn expected_no_go" in activation_readiness', checker)
        self.assertIn('"readiness.expected_no_go()" in main', checker)
        self.assertIn('"cr3_gate::run_and_retain(" in main', checker)


if __name__ == "__main__":
    unittest.main()
