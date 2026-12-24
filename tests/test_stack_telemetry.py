#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Tests for ordered, phase-specific bootstrap stack telemetry."""

from __future__ import annotations

import contextlib
import importlib.util
import io
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
PARSER = ROOT / "scripts" / "check-stack-telemetry.py"
PARSER_SPEC = importlib.util.spec_from_file_location("zyros_stack_telemetry_parser", PARSER)
if PARSER_SPEC is None or PARSER_SPEC.loader is None:
    raise RuntimeError(f"cannot load stack telemetry parser: {PARSER}")
PARSER_MODULE = importlib.util.module_from_spec(PARSER_SPEC)
PARSER_SPEC.loader.exec_module(PARSER_MODULE)
STACK_BYTES = 81920
CANARY_BYTES = 256

COMMON = (
    ("post_cpu_serial_init", 6500, "STACK-CHECKPOINT"),
    ("post_cpu_discovery", 6450, "STACK-CHECKPOINT"),
    ("post_cpu_contract_tests", 6400, "STACK-CHECKPOINT"),
    ("post_cpu_descriptor_setup", 6400, "STACK-CHECKPOINT"),
    ("post_cpu_init", 6400, "STACK-CHECKPOINT"),
    ("boot_info_capture_entry", 6400, "STACK-CHECKPOINT"),
    ("boot_info_memory_map_validated", 6400, "STACK-CHECKPOINT"),
    ("boot_info_hhdm_validated", 6400, "STACK-CHECKPOINT"),
    ("boot_info_regions_copied", 6400, "STACK-CHECKPOINT"),
    ("boot_info_acpi_root_table_captured", 6300, "STACK-CHECKPOINT"),
    ("boot_info_acpi_platform_tables_captured", 6300, "STACK-CHECKPOINT"),
    ("boot_info_acpi_snapshot_captured", 6250, "STACK-CHECKPOINT"),
    ("boot_info_response_pointers_cleared", 6250, "STACK-CHECKPOINT"),
    ("boot_info_snapshot_published", 6250, "STACK-CHECKPOINT"),
    ("post_boot_info_capture", 6250, "STACK-CHECKPOINT"),
    ("post_boot_info_phase_handoff", 6250, "STACK-CHECKPOINT"),
    ("post_page_table_inspector", 6250, "STACK-CHECKPOINT"),
    ("post_descriptor_tables_init", 6200, "STACK-CHECKPOINT"),
    ("post_kernel_image_audit", 6184, "STACK-CHECKPOINT"),
    ("post_active_page_table_inventory", 6184, "STACK-CHECKPOINT"),
    ("post_page_table_ownership_and_hhdm_audit", 6184, "STACK-CHECKPOINT"),
    ("post_descriptor_state_capture", 6184, "STACK-CHECKPOINT"),
    ("post_kernel_reservation_set", 6184, "STACK-CHECKPOINT"),
    ("post_runtime_object_reservations", 6184, "STACK-CHECKPOINT"),
    ("post_allocator_metadata_reservations", 6184, "STACK-CHECKPOINT"),
    ("post_reservation_coverage_audit", 6184, "STACK-CHECKPOINT"),
    ("pre_reclaim_contract_test", 6184, "STACK-CHECKPOINT"),
    ("post_reclaim_contract", 6184, "STACK-CHECKPOINT"),
    ("pre_reclaim", 6184, "STACK"),
    ("pre_cr3_transition", 6184, "STACK"),
    ("post_candidate_table_pool_init", 6000, "STACK-CHECKPOINT"),
    ("post_candidate_mapping_build", 5500, "STACK-CHECKPOINT"),
    ("post_hhdm_admission", 5200, "STACK-CHECKPOINT"),
    ("post_activation_readiness", 4800, "STACK-CHECKPOINT"),
    ("post_owned_page_table_lifecycle", 4700, "STACK-CHECKPOINT"),
    ("post_registered_address_space_destruction", 4500, "STACK-CHECKPOINT"),
)
BUDDY_EXPERIMENT = (
    ("pre_buddy_page_table_experiment", 4500, "STACK-CHECKPOINT"),
    ("buddy_run_entry", 4400, "STACK-CHECKPOINT"),
    ("buddy_backing_hhdm_verified", 4350, "STACK-CHECKPOINT"),
    ("buddy_reservation_verified", 4350, "STACK-CHECKPOINT"),
    ("buddy_alias_audit_complete", 4200, "STACK-CHECKPOINT"),
    ("buddy_nx_preflight_complete", 4150, "STACK-CHECKPOINT"),
    ("buddy_nx_transition_complete", 3950, "STACK-CHECKPOINT"),
    ("buddy_domain_claimed", 3900, "STACK-CHECKPOINT"),
    ("buddy_pmm_handoff_complete", 3850, "STACK-CHECKPOINT"),
    ("buddy_allocator_initialized", 3800, "STACK-CHECKPOINT"),
    ("buddy_table_frames_allocated", 3750, "STACK-CHECKPOINT"),
    ("buddy_table_frames_zeroed", 3700, "STACK-CHECKPOINT"),
    ("buddy_detached_table_constructed", 3600, "STACK-CHECKPOINT"),
    ("buddy_mapping_verified", 3500, "STACK-CHECKPOINT"),
    ("buddy_mapping_unmapped", 3450, "STACK-CHECKPOINT"),
    ("buddy_mmio_mapping_unmapped", 3440, "STACK-CHECKPOINT"),
    ("buddy_workspace_released", 3400, "STACK-CHECKPOINT"),
    ("buddy_active_table_alias_topology_complete", 3330, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_entry", 3265, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_snapshots_collected", 3255, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_plans_built", 3245, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_prewrite_revalidated", 3235, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_ptes_published", 3225, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_tlb_invalidations_complete", 3215, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_ptes_verified", 3205, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_alias_audit_complete", 3195, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_commit_complete", 3185, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_transition_complete", 3180, "STACK-CHECKPOINT"),
    ("buddy_apic_active_plan_prepared", 3178, "STACK-CHECKPOINT"),
    ("buddy_apic_active_plan_frames_allocated", 3176, "STACK-CHECKPOINT"),
    ("buddy_apic_active_plan_frames_zeroed", 3174, "STACK-CHECKPOINT"),
    ("buddy_apic_offline_subtree_build_attempted", 3174, "STACK-CHECKPOINT"),
    ("buddy_apic_published", 3174, "STACK-CHECKPOINT"),
    ("buddy_apic_offline_subtree_frames_cleared", 3174, "STACK-CHECKPOINT"),
    ("buddy_apic_active_plan_frames_released", 3172, "STACK-CHECKPOINT"),
    ("buddy_final_audit_complete", 3170, "STACK-CHECKPOINT"),
)
BUDDY_ROLLBACK = ("buddy_nx_rollback_verified", 4050, "STACK-CHECKPOINT")
NX_PROBE = (
    ("buddy_nx_probe_entry", 4100, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_snapshots_collected", 4080, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_plans_built", 4060, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_prewrite_revalidated", 4060, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_ptes_published", 4055, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_fault_injected", 4055, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_rollback_ptes_validated", 4050, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_rollback_ptes_restored", 4050, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_rollback_tlb_invalidated", 4050, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_rollback_translations_verified", 4050, "STACK-CHECKPOINT"),
    ("buddy_nx_probe_rollback_alias_audit_verified", 4050, "STACK-CHECKPOINT"),
)
ACTIVE_TABLE_NX_PROBE = (
    ("buddy_active_table_nx_probe_entry", 3325, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_snapshots_collected", 3320, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_plans_built", 3315, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_prewrite_revalidated", 3310, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_ptes_published", 3305, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_fault_injected", 3300, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_rollback_ptes_validated", 3295, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_rollback_ptes_restored", 3290, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_rollback_tlb_invalidated", 3285, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_rollback_translations_verified", 3280, "STACK-CHECKPOINT"),
    ("buddy_active_table_nx_probe_rollback_alias_audit_verified", 3275, "STACK-CHECKPOINT"),
)
ACTIVE_TABLE_NX_ROLLBACK = ("buddy_active_table_nx_rollback_verified", 3270, "STACK-CHECKPOINT")
NX_COMMIT = (
    ("buddy_nx_commit_entry", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_snapshots_collected", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_plans_built", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_prewrite_revalidated", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_ptes_published", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_tlb_invalidations_complete", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_ptes_verified", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_alias_audit_complete", 3950, "STACK-CHECKPOINT"),
    ("buddy_nx_commit_complete", 3950, "STACK-CHECKPOINT"),
)
POST_BUDDY_EXPERIMENT = ("post_buddy_page_table_experiment", 3170, "STACK-CHECKPOINT")
POST_EXPERIMENTS = (
    ("post_page_table_experiments", 3165, "STACK-CHECKPOINT"),
    ("post_hhdm_nx_audit", 3160, "STACK-CHECKPOINT"),
)
BUDDY = (
    ("post_critical_table_reclaim", 3155, "STACK-CHECKPOINT"),
    ("post_buddy_ownership_commit", 3150, "STACK-CHECKPOINT"),
    ("post_buddy_runtime", 3145, "STACK-CHECKPOINT"),
)
ALLOCATOR = ("post_allocator_pre_transition", 3140, "STACK-CHECKPOINT")
CR3 = ("post_cr3_rollback", 3140, "STACK-CHECKPOINT")
PMM_FALLBACK = ("post_pmm_capacity_fallback", 3140, "STACK-CHECKPOINT")
FINAL = ("final_runtime_ready", 3135, "STACK")


def make_record(phase: str, headroom: int, kind: str) -> str:
    high_water = STACK_BYTES - headroom - CANARY_BYTES
    fields = (
        f"phase={phase} stack_bytes={STACK_BYTES} "
        f"high_water_bytes={high_water} headroom_bytes={headroom} "
        f"canary_bytes={CANARY_BYTES}"
    )
    if kind == "STACK-CHECKPOINT":
        stack_start = 0xFFFFFFFF80249000
        stack_end = stack_start + STACK_BYTES
        current_depth = max(1024, high_water - 512)
        current_rsp = stack_end - current_depth
        fields += (
            f" start=0x{stack_start:016x} end=0x{stack_end:016x}"
            f" current_rsp=0x{current_rsp:016x} current_depth_bytes={current_depth}"
        )
    elif phase == "pre_cr3_transition":
        stack_start = 0xFFFFFFFF80249000
        stack_end = stack_start + STACK_BYTES
        current_rsp = 0xFFFFFFFF8024B808
        fields += (
            f" start=0x{stack_start:016x} end=0x{stack_end:016x}"
            f" current_rsp=0x{current_rsp:016x}"
        )
    return f"[{kind}] {fields}\n"


def build_log(profile: str = "normal") -> str:
    if profile not in ("normal", "validation", "cr3", "hhdm", "fallback"):
        raise ValueError(profile)
    records = list(COMMON)
    if profile != "normal":
        records.extend(BUDDY_EXPERIMENT[:6])
        if profile == "hhdm":
            records.extend(NX_PROBE)
            records.append(BUDDY_ROLLBACK)
        records.extend(NX_COMMIT)
        records.extend(BUDDY_EXPERIMENT[6:18])
        if profile == "hhdm":
            records.extend(ACTIVE_TABLE_NX_PROBE)
            records.append(ACTIVE_TABLE_NX_ROLLBACK)
        records.extend(BUDDY_EXPERIMENT[18:])
        records.append(POST_BUDDY_EXPERIMENT)
        records.extend(POST_EXPERIMENTS)
    if profile == "cr3":
        records.append(ALLOCATOR)
        records.append(CR3)
    elif profile == "fallback":
        records.append(BUDDY[0])
        records.append(PMM_FALLBACK)
        records.append(ALLOCATOR)
    else:
        records.extend(BUDDY)
        records.append(ALLOCATOR)
    records.append(FINAL)
    return "".join(make_record(phase, headroom, kind) for phase, headroom, kind in records)


class StackTelemetryTests(unittest.TestCase):
    def run_parser(self, text: str) -> subprocess.CompletedProcess[str]:
        """Exercise the real CLI entry point without starting a Python process."""
        with tempfile.TemporaryDirectory() as directory:
            serial_log = Path(directory) / "serial.log"
            serial_log.write_text(text, encoding="utf-8")
            stdout = io.StringIO()
            stderr = io.StringIO()
            arguments = [str(PARSER), "--serial-log", str(serial_log)]
            with patch.object(sys, "argv", arguments):
                with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                    returncode = PARSER_MODULE.main()
            return subprocess.CompletedProcess(
                args=arguments,
                returncode=returncode,
                stdout=stdout.getvalue(),
                stderr=stderr.getvalue(),
            )

    def test_cli_process_accepts_valid_normal_profile(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            serial_log = Path(directory) / "serial.log"
            serial_log.write_text(build_log("normal"), encoding="utf-8")
            result = subprocess.run(
                [sys.executable, str(PARSER), "--serial-log", str(serial_log)],
                cwd=ROOT,
                text=True,
                capture_output=True,
                check=False,
            )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("final_runtime_ready", result.stdout)

    def test_cli_process_returns_nonzero_for_invalid_profile(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            serial_log = Path(directory) / "serial.log"
            serial_log.write_text("[STACK] phase=unknown\n", encoding="utf-8")
            result = subprocess.run(
                [sys.executable, str(PARSER), "--serial-log", str(serial_log)],
                cwd=ROOT,
                text=True,
                capture_output=True,
                check=False,
            )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unknown stack telemetry phase", result.stderr)

    def test_requires_early_orchestrator_stack_checkpoints(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_boot_info_capture" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase(s): post_boot_info_capture", result.stderr)

    def test_requires_post_boot_info_phase_handoff_checkpoint(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_boot_info_phase_handoff" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "missing stack telemetry phase(s): post_boot_info_phase_handoff",
            result.stderr,
        )

    def test_requires_cpu_initialization_subphase_checkpoints(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_cpu_discovery" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "missing stack telemetry phase(s): post_cpu_discovery",
            result.stderr,
        )

    def test_requires_acpi_root_table_capture_checkpoint(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=boot_info_acpi_root_table_captured" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "missing stack telemetry phase(s): boot_info_acpi_root_table_captured",
            result.stderr,
        )

    def test_requires_acpi_platform_table_capture_checkpoint(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=boot_info_acpi_platform_tables_captured" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "missing stack telemetry phase(s): boot_info_acpi_platform_tables_captured",
            result.stderr,
        )

    def test_requires_pre_reclaim_contract_test_checkpoint(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=pre_reclaim_contract_test" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "missing stack telemetry phase(s): pre_reclaim_contract_test",
            result.stderr,
        )

    def test_requires_pre_reclaim_localization_checkpoints(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_reservation_coverage_audit" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "missing stack telemetry phase(s): post_reservation_coverage_audit",
            result.stderr,
        )

    def test_rejects_out_of_order_early_orchestrator_checkpoints(self) -> None:
        lines = build_log("normal").splitlines(keepends=True)
        first = next(i for i, line in enumerate(lines) if "phase=post_cpu_init" in line)
        second = next(i for i, line in enumerate(lines) if "phase=post_boot_info_capture" in line)
        lines[first], lines[second] = lines[second], lines[first]
        result = self.run_parser("".join(lines))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("out of order", result.stderr)

    def test_accepts_production_normal_profile_without_buddy_experiment(self) -> None:
        result = self.run_parser(build_log("normal"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("post_candidate_table_pool_init\t81920", result.stdout)
        self.assertIn("post_buddy_runtime\t81920", result.stdout)
        self.assertIn("final_runtime_ready\t81920", result.stdout)

    def test_reports_page_table_experiment_boundaries(self) -> None:
        result = self.run_parser(build_log("validation"))
        self.assertEqual(result.returncode, 0, result.stderr)
        phases = [
            "post_owned_page_table_lifecycle",
            "post_registered_address_space_destruction",
            "pre_buddy_page_table_experiment",
            "post_buddy_page_table_experiment",
            "post_page_table_experiments",
        ]
        positions = [result.stdout.index(phase) for phase in phases]
        self.assertEqual(positions, sorted(positions))

    def test_rejects_missing_buddy_experiment_boundary(self) -> None:
        text = build_log("validation")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_buddy_page_table_experiment" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete Buddy page-table validation checkpoint sequence", result.stderr)

    def test_accepts_pmm_capacity_fallback_profile_without_buddy_commit(self) -> None:
        result = self.run_parser(build_log("fallback"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("post_pmm_capacity_fallback\t81920", result.stdout)
        self.assertNotIn("post_buddy_ownership_commit", result.stdout)
        self.assertNotIn("post_buddy_runtime", result.stdout)

    def test_accepts_cr3_profile_with_profile_specific_checkpoint(self) -> None:
        result = self.run_parser(build_log("cr3"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("post_cr3_rollback\t81920", result.stdout)
        self.assertNotIn("post_buddy_runtime", result.stdout)

    def test_rejects_stack_marker_embedded_in_another_diagnostic_line(self) -> None:
        text = build_log("normal")
        text = text.replace("[STACK] phase=pre_reclaim", "prior text [STACK] phase=pre_reclaim", 1)
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase", result.stderr)

    def test_rejects_missing_stage_checkpoint(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_hhdm_admission" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase", result.stderr)

    def test_rejects_duplicate_stage_checkpoint(self) -> None:
        text = build_log("normal")
        line = next(
            line
            for line in text.splitlines(keepends=True)
            if "phase=post_hhdm_admission" in line
        )
        result = self.run_parser(text + line)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("duplicate post_hhdm_admission", result.stderr)

    def test_rejects_out_of_order_stage_checkpoint(self) -> None:
        lines = build_log("normal").splitlines(keepends=True)
        first = next(
            i for i, line in enumerate(lines)
            if "phase=post_candidate_table_pool_init" in line
        )
        second = next(
            i for i, line in enumerate(lines)
            if "phase=post_candidate_mapping_build" in line
        )
        lines[first], lines[second] = lines[second], lines[first]
        result = self.run_parser("".join(lines))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("out of order", result.stderr)

    def test_accepts_internal_buddy_experiment_checkpoints(self) -> None:
        result = self.run_parser(build_log("validation"))
        self.assertEqual(result.returncode, 0, result.stderr)
        phases = (
            "buddy_run_entry",
            "buddy_alias_audit_complete",
            "buddy_nx_transition_complete",
            "buddy_mapping_unmapped",
            "buddy_mmio_mapping_unmapped",
            "buddy_workspace_released",
            "buddy_active_table_alias_topology_complete",
            "buddy_active_table_nx_transition_complete",
            "buddy_apic_active_plan_prepared",
            "buddy_apic_active_plan_frames_allocated",
            "buddy_apic_active_plan_frames_zeroed",
            "buddy_apic_offline_subtree_build_attempted",
            "buddy_apic_published",
            "buddy_apic_offline_subtree_frames_cleared",
            "buddy_apic_active_plan_frames_released",
            "buddy_final_audit_complete",
        )
        positions = [result.stdout.index(phase) for phase in phases]
        self.assertEqual(positions, sorted(positions))

    def test_accepts_apic_active_plan_stack_checkpoints(self) -> None:
        result = self.run_parser(build_log("validation"))
        self.assertEqual(result.returncode, 0, result.stderr)
        phases = (
            "buddy_apic_active_plan_prepared",
            "buddy_apic_active_plan_frames_allocated",
            "buddy_apic_active_plan_frames_zeroed",
            "buddy_apic_offline_subtree_build_attempted",
            "buddy_apic_published",
            "buddy_apic_offline_subtree_frames_cleared",
            "buddy_apic_active_plan_frames_released",
        )
        positions = [result.stdout.index(phase) for phase in phases]
        self.assertEqual(positions, sorted(positions))

    def test_requires_each_apic_active_plan_stack_checkpoint(self) -> None:
        phases = (
            "buddy_apic_active_plan_prepared",
            "buddy_apic_active_plan_frames_allocated",
            "buddy_apic_active_plan_frames_zeroed",
            "buddy_apic_offline_subtree_build_attempted",
            "buddy_apic_published",
            "buddy_apic_offline_subtree_frames_cleared",
            "buddy_apic_active_plan_frames_released",
        )
        for missing_phase in phases:
            with self.subTest(missing_phase=missing_phase):
                text = build_log("validation")
                text = "".join(
                    line for line in text.splitlines(keepends=True)
                    if f"phase={missing_phase} " not in line
                )
                result = self.run_parser(text)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(
                    f"incomplete Buddy page-table validation checkpoint sequence: {missing_phase}",
                    result.stderr,
                )

    def test_rejects_out_of_order_apic_active_plan_stack_checkpoints(self) -> None:
        records = build_log("validation").splitlines(keepends=True)
        first = next(i for i, line in enumerate(records) if "phase=buddy_apic_active_plan_frames_allocated " in line)
        second = next(i for i, line in enumerate(records) if "phase=buddy_apic_active_plan_frames_zeroed " in line)
        records[first], records[second] = records[second], records[first]
        result = self.run_parser("".join(records))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("out of order", result.stderr)

    def test_requires_mmio_unmap_checkpoint_when_buddy_experiment_runs(self) -> None:
        text = build_log("validation")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=buddy_mmio_mapping_unmapped" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "incomplete Buddy page-table validation checkpoint sequence: buddy_mmio_mapping_unmapped",
            result.stderr,
        )

    def test_accepts_internal_hhdm_nx_commit_checkpoints(self) -> None:
        result = self.run_parser(build_log("validation"))
        self.assertEqual(result.returncode, 0, result.stderr)
        phases = tuple(phase for phase, _, _ in NX_COMMIT)
        positions = [result.stdout.index(phase) for phase in phases]
        self.assertEqual(positions, sorted(positions))

    def test_rejects_missing_hhdm_nx_commit_checkpoint(self) -> None:
        text = build_log("validation")
        text = "".join(
            line
            for line in text.splitlines(keepends=True)
            if "phase=buddy_nx_commit_plans_built" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "incomplete Buddy page-table validation checkpoint sequence: buddy_nx_commit_plans_built",
            result.stderr,
        )

    def test_accepts_complete_hhdm_nx_rollback_probe_checkpoints(self) -> None:
        result = self.run_parser(build_log("hhdm"))
        self.assertEqual(result.returncode, 0, result.stderr)
        phases = tuple(phase for phase, _, _ in NX_PROBE)
        positions = [result.stdout.index(phase) for phase in phases]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("buddy_nx_rollback_verified", result.stdout)

    def test_rejects_incomplete_hhdm_nx_rollback_probe_checkpoints(self) -> None:
        text = build_log("hhdm")
        text = "".join(
            line
            for line in text.splitlines(keepends=True)
            if "phase=buddy_nx_probe_rollback_tlb_invalidated" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete HHDM NX rollback-probe", result.stderr)

    def test_rejects_rollback_marker_without_internal_probe_checkpoints(self) -> None:
        text = build_log("hhdm")
        text = "".join(
            line
            for line in text.splitlines(keepends=True)
            if "phase=buddy_nx_probe_" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("rollback marker and internal rollback-probe", result.stderr)

    def test_rejects_missing_internal_buddy_checkpoint(self) -> None:
        text = build_log("validation")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=buddy_alias_audit_complete" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete Buddy page-table validation checkpoint sequence: buddy_alias_audit_complete", result.stderr)

    def test_accepts_internal_buddy_checkpoints_in_cr3_profile(self) -> None:
        result = self.run_parser(build_log("cr3"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("buddy_alias_audit_complete", result.stdout)
        self.assertIn("post_cr3_rollback", result.stdout)

    def test_accepts_profile_specific_hhdm_rollback_checkpoint(self) -> None:
        result = self.run_parser(build_log("hhdm"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("buddy_nx_rollback_verified", result.stdout)

    def test_qemu_acceptance_requires_32k_headroom_for_active_table_nx(self) -> None:
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn('"$headroom" -lt 32768', script)
        self.assertIn("buddy_active_table_nx_commit_complete", script)
        self.assertIn("buddy_active_table_nx_probe_rollback_alias_audit_verified", script)
        self.assertIn("STACK_ACTIVE_TABLE_NX_COMMIT_MIN_HEADROOM_BYTES", script)
        summary = (ROOT / "scripts/render-qemu-summary.sh").read_text()
        self.assertIn("Active page-table HHDM NX stack headroom", summary)

    def test_qemu_acceptance_requires_32k_headroom_for_apic_active_plan(self) -> None:
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn('"$headroom" -lt 32768', script)
        for phase in (
            "buddy_apic_active_plan_prepared",
            "buddy_apic_active_plan_frames_allocated",
            "buddy_apic_active_plan_frames_zeroed",
            "buddy_apic_offline_subtree_build_attempted",
            "buddy_apic_published",
            "buddy_apic_offline_subtree_frames_cleared",
            "buddy_apic_active_plan_frames_released",
        ):
            self.assertIn(phase, script)

    def test_accepts_active_table_nx_rollback_probe_checkpoints(self) -> None:
        result = self.run_parser(build_log("hhdm"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("buddy_active_table_nx_rollback_verified", result.stdout)

    def test_rejects_incomplete_active_table_nx_rollback_probe(self) -> None:
        text = build_log("hhdm")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=buddy_active_table_nx_probe_rollback_tlb_invalidated" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete active-table HHDM NX rollback-probe", result.stderr)

    def test_rejects_incomplete_buddy_checkpoint_group(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_buddy_runtime" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete non-CR3 Buddy", result.stderr)

    def test_rejects_missing_profile_specific_checkpoint_group(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if not any(
                phase in line
                for phase in (
                    "post_critical_table_reclaim",
                    "post_buddy_ownership_commit",
                    "post_buddy_runtime",
                )
            )
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing profile-specific", result.stderr)

    def test_rejects_cr3_and_buddy_checkpoint_groups_together(self) -> None:
        text = build_log("normal")
        cr3_line = make_record(*CR3)
        text = text.replace(
            make_record(*ALLOCATOR),
            make_record(*ALLOCATOR) + cr3_line,
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cannot coexist", result.stderr)

    def test_rejects_insufficient_headroom(self) -> None:
        lines = build_log("validation").splitlines()
        index = next(i for i, line in enumerate(lines) if "phase=post_hhdm_nx_audit" in line)
        lines[index] = re.sub(r"high_water_bytes=\d+", "high_water_bytes=64000", lines[index])
        lines[index] = re.sub(r"headroom_bytes=\d+", "headroom_bytes=1280", lines[index])
        result = self.run_parser("\n".join(lines) + "\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("below minimum", result.stderr)

    def test_rejects_non_monotonic_high_water(self) -> None:
        lines = build_log("validation").splitlines()
        index = next(i for i, line in enumerate(lines) if "phase=post_hhdm_nx_audit" in line)
        previous_high_water = int(
            re.search(r"high_water_bytes=(\d+)", lines[index - 1]).group(1)
        )
        regressed_high_water = previous_high_water - 1
        headroom = STACK_BYTES - CANARY_BYTES - regressed_high_water
        lines[index] = re.sub(
            r"high_water_bytes=\d+",
            f"high_water_bytes={regressed_high_water}",
            lines[index],
        )
        lines[index] = re.sub(
            r"headroom_bytes=\d+",
            f"headroom_bytes={headroom}",
            lines[index],
        )
        stack_end = int(re.search(r"end=(0x[0-9a-f]+)", lines[index]).group(1), 16)
        current_depth = regressed_high_water - 512
        current_rsp = stack_end - current_depth
        lines[index] = re.sub(
            r"current_rsp=0x[0-9a-f]+",
            f"current_rsp=0x{current_rsp:016x}",
            lines[index],
        )
        lines[index] = re.sub(
            r"current_depth_bytes=\d+",
            f"current_depth_bytes={current_depth}",
            lines[index],
        )
        result = self.run_parser("\n".join(lines) + "\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("high-water regressed", result.stderr)

    def test_rejects_inconsistent_stack_accounting(self) -> None:
        lines = build_log("validation").splitlines()
        index = next(i for i, line in enumerate(lines) if "phase=post_hhdm_nx_audit" in line)
        high_water = int(re.search(r"high_water_bytes=(\d+)", lines[index]).group(1))
        lines[index] = re.sub(
            r"high_water_bytes=\d+",
            f"high_water_bytes={high_water + 1}",
            lines[index],
        )
        result = self.run_parser("\n".join(lines) + "\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("high-water + headroom + canary", result.stderr)

    def test_rejects_current_depth_greater_than_high_water(self) -> None:
        lines = build_log("normal").splitlines()
        index = next(i for i, line in enumerate(lines) if "phase=post_candidate_table_pool_init" in line)
        high_water = int(re.search(r"high_water_bytes=(\d+)", lines[index]).group(1))
        stack_end = int(re.search(r"end=(0x[0-9a-f]+)", lines[index]).group(1), 16)
        current_depth = high_water + 1
        current_rsp = stack_end - current_depth
        lines[index] = re.sub(
            r"current_rsp=0x[0-9a-f]+",
            f"current_rsp=0x{current_rsp:016x}",
            lines[index],
        )
        lines[index] = re.sub(
            r"current_depth_bytes=\d+",
            f"current_depth_bytes={current_depth}",
            lines[index],
        )
        result = self.run_parser("\n".join(lines) + "\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("current stack depth exceeds", result.stderr)

    def test_rejects_current_depth_that_disagrees_with_rsp(self) -> None:
        lines = build_log("normal").splitlines()
        index = next(i for i, line in enumerate(lines) if "phase=post_candidate_table_pool_init" in line)
        lines[index] = re.sub(
            r"current_depth_bytes=(\d+)",
            lambda match: f"current_depth_bytes={int(match.group(1)) + 1}",
            lines[index],
        )
        result = self.run_parser("\n".join(lines) + "\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("current depth does not match", result.stderr)


if __name__ == "__main__":
    unittest.main()
