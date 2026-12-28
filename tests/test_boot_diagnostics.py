#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for CR3 rollback serial diagnostics."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
CR3_ROLLBACK = ROOT / "src" / "boot" / "orchestrator" / "cr3_rollback.rs"
CR3_RETENTION_AUDIT = ROOT / "src" / "boot" / "orchestrator" / "cr3_retention_audit.rs"
BUDDY_PAGE_TABLE = ROOT / "src" / "arch" / "x86_64" / "buddy_page_table.rs"
CPU_INIT = ROOT / "src" / "boot" / "cpu_init.rs"
BOOT_CAPTURE = ROOT / "src" / "boot" / "capture.rs"
BOOT_INFO = ROOT / "src" / "boot" / "info.rs"
BOOT_ACPI = ROOT / "src" / "boot" / "acpi.rs"
QEMU_TEST_SCRIPT = ROOT / "scripts" / "test-qemu.sh"
MACHINE_INVENTORY = ROOT / "src" / "boot" / "orchestrator" / "machine_inventory.rs"


class BootDiagnosticTests(unittest.TestCase):
    def test_cr3_resume_diagnostics_use_real_line_terminators(self) -> None:
        source = CR3_RETENTION_AUDIT.read_text(encoding="utf-8")
        start = source.index("root_verified=1 kernel_translation_verified=1")
        end = source.index("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED", start)
        diagnostic_block = source[start:end]
        self.assertEqual(diagnostic_block.count(r"status=verified\r\n"), 2)
        self.assertNotIn(r"status=verified\\r\\n", diagnostic_block)

    def test_cr3_retention_failure_marker_is_emitted_once(self) -> None:
        source = CR3_RETENTION_AUDIT.read_text(encoding="utf-8")
        marker = "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED"
        self.assertEqual(source.count(marker), 1)

    def test_early_orchestrator_stack_checkpoints_are_emitted_in_boot_order(self) -> None:
        source = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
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
            "bootstrap_stack_bounds()",
            "boot::cpu_init::initialize(early_stack_start, early_stack_end)",
            "boot::capture::capture_and_validate(",
            "machine_inventory::initialize_direct_map_view(",
            "PageTableInspector::current(&direct_map)",
            "machine_inventory::audit_active_descriptor_mappings(&page_table_inspector)",
            "exceptions::initialize()",
            "machine_inventory::audit_kernel_image_layout(&page_table_inspector)",
        )
        anchor_positions = [source.index(anchor) for anchor in anchors]
        expected_positions = [
            source.index('"post_cpu_init"'),
            source.index('"post_cpu_init"'),
            source.index('"post_boot_info_capture"'),
            source.index('"post_page_table_inspector"'),
            source.index('"post_page_table_inspector"'),
            source.index('"post_descriptor_tables_init"'),
            source.index('"post_descriptor_tables_init"'),
            source.index('"post_kernel_image_audit"'),
        ]
        self.assertTrue(
            all(anchor < phase for anchor, phase in zip(anchor_positions, expected_positions))
        )
        machine_inventory = MACHINE_INVENTORY.read_text(encoding="utf-8")
        full_layout_validation = machine_inventory.index(
            "KernelImageLayout::from_linker_symbols()"
        )
        descriptor_audit = machine_inventory.index(
            "pub(super) fn audit_active_descriptor_mappings("
        )
        self.assertGreater(full_layout_validation, descriptor_audit)

    def test_cpu_initialization_subphase_checkpoints_are_ordered(self) -> None:
        source = CPU_INIT.read_text(encoding="utf-8")
        phases = (
            "post_cpu_serial_init",
            "post_cpu_discovery",
            "post_cpu_contract_tests",
            "post_cpu_descriptor_setup",
        )
        positions = []
        for phase in phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))

    def test_acpi_catalog_is_bss_backed_and_boot_snapshot_stays_small(self) -> None:
        info = BOOT_INFO.read_text(encoding="utf-8")
        orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        reservation_build = (
            ROOT / "src" / "boot" / "orchestrator" / "reservation_build.rs"
        ).read_text(encoding="utf-8")
        self.assertIn("struct BootInfoStorage", info)
        self.assertIn(
            "memory_regions: [MaybeUninit<MemoryRegion>; MAX_BOOT_MEMORY_REGIONS]",
            info,
        )
        self.assertIn("acpi: MaybeUninit<AcpiDiscovery>", info)
        self.assertIn(
            "static mut BOOT_INFO_STORAGE: MaybeUninit<BootInfoStorage>",
            info,
        )
        self.assertIn("acpi: &'static AcpiDiscovery", info)
        self.assertIn(
            "const _: [(); 32] = [(); core::mem::size_of::<BootInfoSnapshot>()];",
            info,
        )
        self.assertIn(
            "ptr::addr_of_mut!((*storage_ptr).acpi).write(MaybeUninit::new(acpi))",
            info,
        )
        self.assertIn("size_of::<BootInfoStorage>()", info)
        self.assertIn("BootInfoSnapshot::storage_virtual_range()", reservation_build)
        self.assertIn("MemoryReservationKind::BootInfoSnapshot", reservation_build)
        response_clear = info.index("clear_consumed_response_pointers()")
        acpi_bss_write = info.index(
            "ptr::addr_of_mut!((*storage_ptr).acpi).write(MaybeUninit::new(acpi))"
        )
        snapshot_publish = info.index("BOOT_INFO_CAPTURED).write_volatile(true)")
        self.assertLess(response_clear, acpi_bss_write)
        self.assertLess(acpi_bss_write, snapshot_publish)

    def test_boot_info_and_acpi_subphase_checkpoints_are_ordered(self) -> None:
        capture = BOOT_CAPTURE.read_text(encoding="utf-8")
        info = BOOT_INFO.read_text(encoding="utf-8")
        acpi = BOOT_ACPI.read_text(encoding="utf-8")
        self.assertEqual(capture.count('"boot_info_capture_entry"'), 1)
        phases = (
            "boot_info_memory_map_validated",
            "boot_info_hhdm_validated",
            "boot_info_regions_copied",
            "boot_info_acpi_snapshot_captured",
            "boot_info_response_pointers_cleared",
            "boot_info_snapshot_published",
        )
        positions = []
        for phase in phases:
            marker = f'"{phase}"'
            self.assertEqual(info.count(marker), 1, phase)
            positions.append(info.index(marker))
        self.assertEqual(positions, sorted(positions))
        self.assertEqual(acpi.count('"boot_info_acpi_root_table_captured"'), 1)
        self.assertEqual(acpi.count('"boot_info_acpi_platform_tables_captured"'), 1)
        self.assertLess(
            acpi.index('"boot_info_acpi_root_table_captured"'),
            acpi.index('"boot_info_acpi_platform_tables_captured"'),
        )

    def test_pre_reclaim_subphase_checkpoints_are_ordered(self) -> None:
        source = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        reservation_build = (
            ROOT / "src" / "boot" / "orchestrator" / "reservation_build.rs"
        ).read_text(encoding="utf-8")
        orchestrator_phases = (
            "post_active_page_table_inventory",
            "post_page_table_ownership_and_hhdm_audit",
            "post_descriptor_state_capture",
        )
        positions = []
        for phase in orchestrator_phases:
            marker = f'"{phase}"'
            self.assertEqual(source.count(marker), 1, phase)
            positions.append(source.index(marker))
        self.assertEqual(positions, sorted(positions))
        build_phases = (
            "post_kernel_reservation_set",
            "post_runtime_object_reservations",
            "post_allocator_metadata_reservations",
        )
        build_positions = []
        for phase in build_phases:
            marker = f'"{phase}"'
            self.assertEqual(reservation_build.count(marker), 1, phase)
            build_positions.append(reservation_build.index(marker))
        self.assertEqual(build_positions, sorted(build_positions))
        build_call = source.index("reservation_build::build(")
        coverage = source.index("reservation_state::audit_coverage(")
        self.assertLess(positions[-1], build_call)
        self.assertLess(build_call, coverage)
        self.assertLess(
            source.index('"post_reservation_coverage_audit"'),
            source.index('"pre_reclaim_contract_test"'),
        )
        self.assertLess(
            source.index('"post_reclaim_contract"'),
            source.index('phase=pre_reclaim'),
        )

    def test_stage_local_stack_checkpoints_are_emitted_in_boot_order(self) -> None:
        orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        cr3_rollback = CR3_ROLLBACK.read_text(encoding="utf-8")
        retention_audit = CR3_RETENTION_AUDIT.read_text(encoding="utf-8")
        source = orchestrator + cr3_rollback + retention_audit
        self.assertEqual(orchestrator.count('"post_allocator_pre_transition"'), 1)
        self.assertEqual(cr3_rollback.count('"post_allocator_pre_transition"'), 0)
        self.assertLess(
            orchestrator.index('"post_allocator_pre_transition"'),
            orchestrator.index("cr3_rollback::run_test("),
        )
        candidate_hhdm = (
            ROOT / "src" / "boot" / "orchestrator" / "candidate_hhdm.rs"
        ).read_text(encoding="utf-8")
        orchestrator_before_hhdm = (
            "post_candidate_table_pool_init",
            "candidate_hhdm::prepare(",
        )
        before_positions = [source.index(item) for item in orchestrator_before_hhdm]
        self.assertEqual(before_positions, sorted(before_positions))
        self.assertEqual(source.count('"post_candidate_table_pool_init"'), 1)

        hhdm_phases = (
            "post_candidate_mapping_build",
            "post_hhdm_admission",
        )
        hhdm_positions = []
        for phase in hhdm_phases:
            marker = f'"{phase}"'
            self.assertEqual(candidate_hhdm.count(marker), 1, phase)
            hhdm_positions.append(candidate_hhdm.index(marker))
        self.assertEqual(hhdm_positions, sorted(hhdm_positions))

        buddy_commit = (
            ROOT / "src" / "boot" / "orchestrator" / "buddy_commit.rs"
        ).read_text(encoding="utf-8")
        caller_phases = (
            '"post_activation_readiness"',
            "cr3_gate::run_and_retain(",
            "buddy_commit::commit_and_validate_runtime(",
            '"post_allocator_pre_transition"',
            '"post_cr3_rollback"',
        )
        caller_positions = [source.index(item) for item in caller_phases]
        self.assertEqual(caller_positions, sorted(caller_positions))
        committed_phases = (
            '"post_buddy_ownership_commit"',
            '"post_buddy_runtime"',
        )
        committed_positions = []
        for marker in committed_phases:
            self.assertEqual(buddy_commit.count(marker), 1, marker)
            committed_positions.append(buddy_commit.index(marker))
        self.assertEqual(committed_positions, sorted(committed_positions))
        self.assertLess(
            source.index("candidate_hhdm::prepare("),
            source.index('"post_activation_readiness"'),
        )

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

        orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        experiment = (ROOT / "src" / "boot" / "orchestrator" / "buddy_experiment.rs").read_text(
            encoding="utf-8"
        )
        call_start = experiment.index("arch::x86_64::buddy_page_table::run(")
        call_end = experiment.index(") {", call_start)
        call = experiment[call_start:call_end]
        self.assertIn("stack_start", call)
        self.assertIn("stack_end", call)
        self.assertIn("report_bootstrap_stack_checkpoint", call)
        buddy_call = orchestrator.index("buddy_experiment::run(")
        buddy_gate = orchestrator.rfind(
            '#[cfg(feature = "qemu-buddy-page-table-test")]', 0, buddy_call
        )
        self.assertGreaterEqual(buddy_gate, 0)
        self.assertIn(
            '#[cfg(feature = "qemu-buddy-page-table-test")]\nmod buddy_experiment;',
            orchestrator,
        )

    def test_buddy_page_table_module_is_validation_only(self) -> None:
        module = (ROOT / "src" / "arch" / "x86_64" / "mod.rs").read_text(
            encoding="utf-8"
        )
        self.assertIn(
            '#[cfg(feature = "qemu-buddy-page-table-test")]\npub mod buddy_page_table;',
            module,
        )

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
