#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04D3 detached HHDM population/admission phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PHASE = ROOT / "src" / "boot" / "orchestrator" / "candidate_hhdm.rs"
METADATA_CHECKER = ROOT / "scripts" / "check-project-metadata.py"


class CandidateHhdmPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PHASE.read_text(encoding="utf-8")

    def test_candidate_hhdm_module_is_registered_in_canonical_order(self) -> None:
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in self.orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("candidate_hhdm", module_names)

    def test_phase_call_stays_after_critical_mapping_population_and_before_readiness(self) -> None:
        critical_population = self.orchestrator.index("populate_critical_mappings(")
        phase_call = self.orchestrator.index("candidate_hhdm::prepare(")
        readiness = self.orchestrator.index("activation::preflight(", phase_call)
        self.assertLess(critical_population, phase_call)
        self.assertLess(phase_call, readiness)
        self.assertIn(
            "let direct_map_audit_report = candidate_hhdm.direct_map_audit_report;",
            self.orchestrator,
        )
        self.assertIn(
            "let candidate_table_audit = candidate_hhdm.candidate_table_audit;",
            self.orchestrator,
        )

    def test_typed_inputs_borrow_existing_roots_memory_sources_and_plan(self) -> None:
        for field in (
            "active_page_table: &'a PageTableInspector<'active_view>",
            "candidate_page_table: &'a mut DetachedPageTable<'candidate_view, 'slots, 'allocator>",
            "allocatable_regions: &'a [MemoryRegion]",
            "buddy_memory_regions: &'a dyn MemoryRegionSource",
            "reservations: Option<&'a dyn MemoryReservationSource>",
            "frame_size: FrameSize",
            "expected_buddy_summary: MemoryZonePlanSummary",
            "hhdm_offset: u64",
        ):
            self.assertIn(field, self.phase)
        self.assertIn("CandidateHhdmEvidence", self.phase)
        self.assertIn("direct_map_audit_report: KernelAddressSpaceAuditReport", self.phase)
        self.assertIn("candidate_table_audit: CandidateTableAuditReport", self.phase)

    def test_orchestrator_passes_the_original_validated_inputs(self) -> None:
        call = self.orchestrator.index("candidate_hhdm::prepare(")
        block = self.orchestrator[call:call + 1400]
        for value in (
            "active_page_table: &page_table_inspector",
            "candidate_page_table: &mut critical_page_table",
            "allocatable_regions: boot_memory_regions",
            "buddy_memory_regions: frame_allocator.memory_map()",
            "reservations: Some(&reservation_registry)",
            "frame_size",
            "expected_buddy_summary: buddy_zone_summary",
            "hhdm_offset",
            "bootstrap_stack_start: bootstrap_stack.start()",
            "bootstrap_stack_end: bootstrap_stack.end()",
        ):
            self.assertIn(value, block)

    def test_hhdm_population_remains_unsafe_and_detached_with_documented_preconditions(self) -> None:
        self.assertIn("kernel_address_space::populate_allocatable_hhdm(", self.phase)
        self.assertIn("// SAFETY:", self.phase)
        self.assertIn("active root and source memory map remain stable", self.phase)
        self.assertIn("candidate owns a distinct, detached root", self.phase)
        self.assertIn("allocatable_regions,", self.phase)
        self.assertIn("hhdm_offset,", self.phase)

    def test_two_mib_lifecycle_remains_between_population_and_buddy_admission(self) -> None:
        ordered = (
            "kernel_address_space::populate_allocatable_hhdm(",
            '"post_candidate_mapping_build"',
            "kernel_address_space::verify_2m_mapping_lifecycle(",
            '"[DEBUG] ZYROS_2M_PAGE_LIFECYCLE_PASSED',
            "kernel_address_space::audit_buddy_hhdm_admission(",
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("ZYROS_2M_PAGE_LIFECYCLE_FAILED", self.phase)

    def test_buddy_admission_reuses_exact_plan_and_class_policy(self) -> None:
        call = self.phase.index("kernel_address_space::audit_buddy_hhdm_admission(")
        block = self.phase[call:call + 1000]
        for value in (
            "buddy_memory_regions",
            "reservations",
            "frame_size",
            "18",
            "MemoryZoneClassPolicy::new(",
            "BuddyZoneClass::new(1)",
            "BuddyZoneClass::new(2)",
            "expected_buddy_summary",
            "hhdm_offset",
        ):
            self.assertIn(value, block)
        self.assertIn("ZYROS_BUDDY_HHDM_ADMISSION_FAILED", self.phase)
        self.assertIn("ZYROS_BUDDY_HHDM_ADMISSION_PASSED", self.phase)

    def test_candidate_table_reachability_audit_runs_after_hhdm_admission(self) -> None:
        admission = self.phase.index("kernel_address_space::audit_buddy_hhdm_admission(")
        checkpoint = self.phase.index('"post_hhdm_admission"', admission)
        table_audit = self.phase.index("kernel_address_space::audit_candidate_table_frames(", checkpoint)
        self.assertLess(admission, checkpoint)
        self.assertLess(checkpoint, table_audit)
        self.assertIn("ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_FAILED", self.phase)
        self.assertIn("ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_PASSED", self.phase)

    def test_original_serial_debug_and_stack_checkpoint_contracts_are_preserved(self) -> None:
        ordered = (
            '"[DEBUG] ZYROS_COMPLETE_HHDM_POPULATION_PASSED',
            '"post_candidate_mapping_build"',
            '"[DEBUG] ZYROS_2M_PAGE_LIFECYCLE_PASSED',
            '"[DEBUG] ZYROS_COMPLETE_HHDM_AUDIT_PASSED',
            '"[DEBUG] ZYROS_BUDDY_HHDM_ADMISSION_PASSED',
            '"post_hhdm_admission"',
            '"[DEBUG] ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_PASSED',
        )
        positions = [self.phase.index(item) for item in ordered]
        self.assertEqual(positions, sorted(positions))
        for diagnostic in (
            "[HHDM-CANDIDATE] regions=",
            "[HHDM-AUDIT] regions=",
            "[BUDDY-HHDM] zones=",
            "[TABLE-HHDM] workspace_frames=",
            "Complete allocatable HHDM construction",
            "Detached 2 MiB page mapping lifecycle",
            "Buddy HHDM admission audit",
            "Candidate page-table HHDM reachability",
        ):
            self.assertIn(diagnostic, self.phase)

    def test_project_metadata_guard_tracks_the_extracted_boot_path(self) -> None:
        checker = METADATA_CHECKER.read_text(encoding="utf-8")
        self.assertIn('candidate_hhdm = read("src/boot/orchestrator/candidate_hhdm.rs")', checker)
        self.assertIn('"candidate_hhdm::prepare(" in main', checker)
        self.assertIn('"audit_buddy_hhdm_admission(" in candidate_hhdm', checker)
        self.assertIn('"ZYROS_BUDDY_HHDM_ADMISSION_PASSED" in candidate_hhdm', checker)

    def test_phase_is_non_inlined_and_does_not_activate_or_commit_ownership(self) -> None:
        self.assertIn("#[inline(never)]", self.phase)
        for forbidden in (
            "write_cr3",
            "mov cr3",
            "invlpg",
            "tlb::",
            "commit_buddy",
            "BuddyZoneManager::new",
            "free_frame(",
            "Vec<",
            "Box<",
            "alloc::",
            "std::",
        ):
            self.assertNotIn(forbidden.lower(), self.phase.lower())
        self.assertNotIn("audit_hhdm_alias_policy(", self.phase)


if __name__ == "__main__":
    unittest.main()
