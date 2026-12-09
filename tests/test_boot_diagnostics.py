#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for CR3 rollback serial diagnostics."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
BUDDY_PAGE_TABLE = ROOT / "src" / "arch" / "x86_64" / "buddy_page_table.rs"
QEMU_TEST_SCRIPT = ROOT / "scripts" / "test-qemu.sh"


class BootDiagnosticTests(unittest.TestCase):
    def test_cr3_resume_diagnostics_use_real_line_terminators(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        start = source.index("root_verified=1 kernel_translation_verified=1")
        end = source.index("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED", start)
        diagnostic_block = source[start:end]
        self.assertEqual(diagnostic_block.count(r"status=verified\r\n"), 2)
        self.assertNotIn(r"status=verified\\r\\n", diagnostic_block)

    def test_cr3_retention_failure_marker_is_emitted_once(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        marker = "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED"
        self.assertEqual(source.count(marker), 1)

    def test_early_orchestrator_stack_checkpoints_are_emitted_in_boot_order(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        phases = (
            "post_cpu_init",
            "post_boot_info_capture",
            "post_page_table_inspector",
            "post_descriptor_tables_init",
            "post_kernel_image_audit",
        )
        positions = []
        for phase in phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))
        anchors = (
            "boot::cpu_init::initialize()",
            "bootstrap_stack_bounds()",
            "boot::capture::capture_and_validate(limine_base_revision)",
            "PageTableInspector::current(&direct_map)",
            "exceptions::initialize()",
            "kernel_image_layout.audit_active(&page_table_inspector)",
        )
        anchor_positions = [source.index(anchor) for anchor in anchors]
        expected_positions = [
            source.index('"post_cpu_init"'),
            source.index('"post_cpu_init"'),
            source.index('"post_boot_info_capture"'),
            source.index('"post_page_table_inspector"'),
            source.index('"post_descriptor_tables_init"'),
            source.index('"post_kernel_image_audit"'),
        ]
        self.assertTrue(
            all(anchor < phase for anchor, phase in zip(anchor_positions, expected_positions))
        )
        full_layout_validation = source.index("KernelImageLayout::from_linker_symbols()")
        self.assertGreater(
            full_layout_validation,
            source.index('"post_descriptor_tables_init"'),
        )

    def test_stage_local_stack_checkpoints_are_emitted_in_boot_order(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        phases = (
            "post_candidate_table_pool_init",
            "post_candidate_mapping_build",
            "post_hhdm_admission",
            "post_activation_readiness",
            "post_page_table_experiments",
            "post_hhdm_nx_audit",
            "post_critical_table_reclaim",
            "post_buddy_ownership_commit",
            "post_buddy_runtime",
            "post_allocator_pre_transition",
            "post_cr3_rollback",
        )
        positions = []
        for phase in phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))

    def test_buddy_page_table_internal_stack_checkpoints_are_ordered(self) -> None:
        source = BUDDY_PAGE_TABLE.read_text(encoding="utf-8")
        phases = (
            "buddy_run_entry",
            "buddy_backing_hhdm_verified",
            "buddy_reservation_verified",
            "buddy_alias_audit_complete",
            "buddy_nx_preflight_complete",
            "buddy_nx_transition_complete",
            "buddy_domain_claimed",
            "buddy_pmm_handoff_complete",
            "buddy_allocator_initialized",
            "buddy_table_frames_allocated",
            "buddy_table_frames_zeroed",
            "buddy_detached_table_constructed",
            "buddy_mapping_verified",
            "buddy_mapping_unmapped",
            "buddy_workspace_released",
            "buddy_final_audit_complete",
        )
        positions = []
        for phase in phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))

        orchestrator = ORCHESTRATOR.read_text(encoding="utf-8")
        call_start = orchestrator.index("arch::x86_64::buddy_page_table::run(")
        call_end = orchestrator.index(") {", call_start)
        call = orchestrator[call_start:call_end]
        self.assertIn("bootstrap_stack.start()", call)
        self.assertIn("bootstrap_stack.end()", call)
        self.assertIn("report_bootstrap_stack_checkpoint", call)

    def test_hhdm_nx_transaction_stack_checkpoints_are_ordered(self) -> None:
        source = BUDDY_PAGE_TABLE.read_text(encoding="utf-8")
        commit_phases = (
            "buddy_nx_commit_entry",
            "buddy_nx_commit_snapshots_collected",
            "buddy_nx_commit_plans_built",
            "buddy_nx_commit_prewrite_revalidated",
            "buddy_nx_commit_ptes_published",
            "buddy_nx_commit_tlb_invalidations_complete",
            "buddy_nx_commit_ptes_verified",
            "buddy_nx_commit_alias_audit_complete",
            "buddy_nx_commit_complete",
        )
        positions = []
        for phase in commit_phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))

        probe_phases = (
            "buddy_nx_probe_entry",
            "buddy_nx_probe_snapshots_collected",
            "buddy_nx_probe_plans_built",
            "buddy_nx_probe_prewrite_revalidated",
            "buddy_nx_probe_ptes_published",
            "buddy_nx_probe_fault_injected",
            "buddy_nx_probe_rollback_ptes_validated",
            "buddy_nx_probe_rollback_ptes_restored",
            "buddy_nx_probe_rollback_tlb_invalidated",
            "buddy_nx_probe_rollback_translations_verified",
            "buddy_nx_probe_rollback_alias_audit_verified",
        )
        positions = []
        for phase in probe_phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))

        self.assertIn("stack_start", source[source.index("fn commit_hhdm_nx_transition"):])
        self.assertIn("stack_end", source[source.index("fn commit_hhdm_nx_transition"):])
        self.assertIn("&mut stack_checkpoint", source[source.index("pub fn run("):])

    def test_qemu_acceptance_requires_the_matching_profile_checkpoint(self) -> None:
        source = QEMU_TEST_SCRIPT.read_text(encoding="utf-8")
        self.assertIn('EXPECTED_STACK_PROFILE_CHECKPOINT="post_cr3_rollback"', source)
        self.assertIn('EXPECTED_STACK_PROFILE_CHECKPOINT="post_buddy_runtime"', source)
        self.assertIn('"[STACK-CHECKPOINT] phase=$EXPECTED_STACK_PROFILE_CHECKPOINT "', source)


if __name__ == "__main__":
    unittest.main()
