#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Validate ordered bootstrap-stack watermark records from a QEMU log."""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

STACK_PREFIX = re.compile(r"^\[(STACK|STACK-CHECKPOINT)\]\s+")
KEY_VALUE = re.compile(r"([a-z_]+)=([^\s]+)")
DEFAULT_STACK_BYTES = 81920
DEFAULT_MINIMUM_HEADROOM_BYTES = 2048
DEFAULT_CANARY_BYTES = 256
PHASE_ORDER = (
    "post_cpu_serial_init",
    "post_cpu_discovery",
    "post_cpu_contract_tests",
    "post_cpu_descriptor_setup",
    "post_cpu_init",
    "boot_info_capture_entry",
    "boot_info_memory_map_validated",
    "boot_info_hhdm_validated",
    "boot_info_regions_copied",
    "boot_info_acpi_root_table_captured",
    "boot_info_acpi_platform_tables_captured",
    "boot_info_acpi_snapshot_captured",
    "boot_info_response_pointers_cleared",
    "boot_info_snapshot_published",
    "post_boot_info_capture",
    "post_boot_info_phase_handoff",
    "post_page_table_inspector",
    "post_descriptor_tables_init",
    "post_kernel_image_audit",
    "post_active_page_table_inventory",
    "post_page_table_ownership_and_hhdm_audit",
    "post_descriptor_state_capture",
    "post_kernel_reservation_set",
    "post_runtime_object_reservations",
    "post_allocator_metadata_reservations",
    "post_reservation_coverage_audit",
    "pre_reclaim_contract_test",
    "post_reclaim_contract",
    "pre_reclaim",
    "pre_cr3_transition",
    "post_candidate_table_pool_init",
    "post_candidate_mapping_build",
    "post_hhdm_admission",
    "post_activation_readiness",
    "post_owned_page_table_lifecycle",
    "post_registered_address_space_destruction",
    "pre_buddy_page_table_experiment",
    "buddy_run_entry",
    "buddy_backing_hhdm_verified",
    "buddy_reservation_verified",
    "buddy_alias_audit_complete",
    "buddy_nx_preflight_complete",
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
    "buddy_nx_rollback_verified",
    "buddy_nx_commit_entry",
    "buddy_nx_commit_snapshots_collected",
    "buddy_nx_commit_plans_built",
    "buddy_nx_commit_prewrite_revalidated",
    "buddy_nx_commit_ptes_published",
    "buddy_nx_commit_tlb_invalidations_complete",
    "buddy_nx_commit_ptes_verified",
    "buddy_nx_commit_alias_audit_complete",
    "buddy_nx_commit_complete",
    "buddy_nx_transition_complete",
    "buddy_domain_claimed",
    "buddy_pmm_handoff_complete",
    "buddy_allocator_initialized",
    "buddy_table_frames_allocated",
    "buddy_table_frames_zeroed",
    "buddy_detached_table_constructed",
    "buddy_mapping_verified",
    "buddy_mapping_unmapped",
    "buddy_mmio_mapping_unmapped",
    "buddy_workspace_released",
    "buddy_active_table_alias_topology_complete",
    "buddy_active_table_nx_probe_entry",
    "buddy_active_table_nx_probe_snapshots_collected",
    "buddy_active_table_nx_probe_plans_built",
    "buddy_active_table_nx_probe_prewrite_revalidated",
    "buddy_active_table_nx_probe_ptes_published",
    "buddy_active_table_nx_probe_fault_injected",
    "buddy_active_table_nx_probe_rollback_ptes_validated",
    "buddy_active_table_nx_probe_rollback_ptes_restored",
    "buddy_active_table_nx_probe_rollback_tlb_invalidated",
    "buddy_active_table_nx_probe_rollback_translations_verified",
    "buddy_active_table_nx_probe_rollback_alias_audit_verified",
    "buddy_active_table_nx_rollback_verified",
    "buddy_active_table_nx_commit_entry",
    "buddy_active_table_nx_commit_snapshots_collected",
    "buddy_active_table_nx_commit_plans_built",
    "buddy_active_table_nx_commit_prewrite_revalidated",
    "buddy_active_table_nx_commit_ptes_published",
    "buddy_active_table_nx_commit_tlb_invalidations_complete",
    "buddy_active_table_nx_commit_ptes_verified",
    "buddy_active_table_nx_commit_alias_audit_complete",
    "buddy_active_table_nx_commit_complete",
    "buddy_active_table_nx_transition_complete",
    "buddy_apic_active_plan_prepared",
    "buddy_apic_active_plan_frames_allocated",
    "buddy_apic_active_plan_frames_zeroed",
    "buddy_apic_offline_subtree_build_attempted",
    "buddy_apic_published",
    "buddy_apic_offline_subtree_frames_cleared",
    "buddy_apic_active_plan_frames_released",
    "buddy_final_audit_complete",
    "post_buddy_page_table_experiment",
    "post_page_table_experiments",
    "post_hhdm_nx_audit",
    "post_critical_table_reclaim",
    "post_buddy_ownership_commit",
    "post_buddy_runtime",
    "post_pmm_capacity_fallback",
    "post_allocator_pre_transition",
    "post_cr3_rollback",
    "final_runtime_ready",
)
REQUIRED_PHASES = (
    "post_cpu_serial_init",
    "post_cpu_discovery",
    "post_cpu_contract_tests",
    "post_cpu_descriptor_setup",
    "post_cpu_init",
    "boot_info_capture_entry",
    "boot_info_memory_map_validated",
    "boot_info_hhdm_validated",
    "boot_info_regions_copied",
    "boot_info_acpi_root_table_captured",
    "boot_info_acpi_platform_tables_captured",
    "boot_info_acpi_snapshot_captured",
    "boot_info_response_pointers_cleared",
    "boot_info_snapshot_published",
    "post_boot_info_capture",
    "post_boot_info_phase_handoff",
    "post_page_table_inspector",
    "post_descriptor_tables_init",
    "post_kernel_image_audit",
    "post_active_page_table_inventory",
    "post_page_table_ownership_and_hhdm_audit",
    "post_descriptor_state_capture",
    "post_kernel_reservation_set",
    "post_runtime_object_reservations",
    "post_allocator_metadata_reservations",
    "post_reservation_coverage_audit",
    "pre_reclaim_contract_test",
    "post_reclaim_contract",
    "pre_reclaim",
    "pre_cr3_transition",
    "post_candidate_table_pool_init",
    "post_candidate_mapping_build",
    "post_hhdm_admission",
    "post_activation_readiness",
    "post_owned_page_table_lifecycle",
    "post_registered_address_space_destruction",
    "post_allocator_pre_transition",
    "final_runtime_ready",
)
BUDDY_EXPERIMENT_REQUIRED_PHASES = (
    "pre_buddy_page_table_experiment",
    "buddy_run_entry",
    "buddy_backing_hhdm_verified",
    "buddy_reservation_verified",
    "buddy_alias_audit_complete",
    "buddy_nx_preflight_complete",
    "buddy_nx_commit_entry",
    "buddy_nx_commit_snapshots_collected",
    "buddy_nx_commit_plans_built",
    "buddy_nx_commit_prewrite_revalidated",
    "buddy_nx_commit_ptes_published",
    "buddy_nx_commit_tlb_invalidations_complete",
    "buddy_nx_commit_ptes_verified",
    "buddy_nx_commit_alias_audit_complete",
    "buddy_nx_commit_complete",
    "buddy_nx_transition_complete",
    "buddy_domain_claimed",
    "buddy_pmm_handoff_complete",
    "buddy_allocator_initialized",
    "buddy_table_frames_allocated",
    "buddy_table_frames_zeroed",
    "buddy_detached_table_constructed",
    "buddy_mapping_verified",
    "buddy_mapping_unmapped",
    "buddy_mmio_mapping_unmapped",
    "buddy_workspace_released",
    "buddy_active_table_alias_topology_complete",
    "buddy_active_table_nx_commit_entry",
    "buddy_active_table_nx_commit_snapshots_collected",
    "buddy_active_table_nx_commit_plans_built",
    "buddy_active_table_nx_commit_prewrite_revalidated",
    "buddy_active_table_nx_commit_ptes_published",
    "buddy_active_table_nx_commit_tlb_invalidations_complete",
    "buddy_active_table_nx_commit_ptes_verified",
    "buddy_active_table_nx_commit_alias_audit_complete",
    "buddy_active_table_nx_commit_complete",
    "buddy_active_table_nx_transition_complete",
    "buddy_apic_active_plan_prepared",
    "buddy_apic_active_plan_frames_allocated",
    "buddy_apic_active_plan_frames_zeroed",
    "buddy_apic_offline_subtree_build_attempted",
    "buddy_apic_published",
    "buddy_apic_offline_subtree_frames_cleared",
    "buddy_apic_active_plan_frames_released",
    "buddy_final_audit_complete",
    "post_buddy_page_table_experiment",
    "post_page_table_experiments",
    "post_hhdm_nx_audit",
)
LEGACY_PHASES = {"pre_reclaim", "pre_cr3_transition", "final_runtime_ready"}
NX_PROBE_PHASES = (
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
ACTIVE_TABLE_NX_PROBE_PHASES = (
    "buddy_active_table_nx_probe_entry",
    "buddy_active_table_nx_probe_snapshots_collected",
    "buddy_active_table_nx_probe_plans_built",
    "buddy_active_table_nx_probe_prewrite_revalidated",
    "buddy_active_table_nx_probe_ptes_published",
    "buddy_active_table_nx_probe_fault_injected",
    "buddy_active_table_nx_probe_rollback_ptes_validated",
    "buddy_active_table_nx_probe_rollback_ptes_restored",
    "buddy_active_table_nx_probe_rollback_tlb_invalidated",
    "buddy_active_table_nx_probe_rollback_translations_verified",
    "buddy_active_table_nx_probe_rollback_alias_audit_verified",
)
BUDDY_EXPERIMENT_MARKERS = (
    set(BUDDY_EXPERIMENT_REQUIRED_PHASES)
    | set(NX_PROBE_PHASES)
    | set(ACTIVE_TABLE_NX_PROBE_PHASES)
    | {"buddy_nx_rollback_verified", "buddy_active_table_nx_rollback_verified"}
)


def _parse_integer(value: str, field: str, phase: str) -> int:
    try:
        hexadecimal_fields = {"start", "end", "current_rsp"}
        return int(
            value,
            16 if field in hexadecimal_fields and value.lower().startswith("0x") else 10,
        )
    except ValueError as error:
        raise ValueError(f"{phase}: invalid {field} value {value!r}") from error


def parse_records(text: str) -> dict[str, dict[str, int]]:
    records: dict[str, dict[str, int]] = {}
    observed_order: list[str] = []

    for line_number, line in enumerate(text.splitlines(), start=1):
        prefix = STACK_PREFIX.match(line)
        if prefix is None:
            continue

        record_kind = prefix.group(1)
        fields = dict(KEY_VALUE.findall(line))
        phase = fields.get("phase")
        if phase is None:
            raise ValueError(f"stack record at line {line_number} has no phase")
        if phase not in PHASE_ORDER:
            raise ValueError(f"unknown stack telemetry phase {phase!r} at line {line_number}")
        if phase in records:
            raise ValueError(f"duplicate {phase} stack record at line {line_number}")
        expected_kind = "STACK" if phase in LEGACY_PHASES else "STACK-CHECKPOINT"
        if record_kind != expected_kind:
            raise ValueError(
                f"{phase}: expected [{expected_kind}] record, observed [{record_kind}]"
            )

        required_fields = (
            "stack_bytes",
            "high_water_bytes",
            "headroom_bytes",
            "canary_bytes",
        )
        missing_fields = [field for field in required_fields if field not in fields]
        if missing_fields:
            raise ValueError(
                f"{phase}: missing telemetry field(s): {', '.join(missing_fields)}"
            )

        record = {
            field: _parse_integer(fields[field], field, phase)
            for field in required_fields
        }
        for optional_field in ("start", "end", "current_rsp", "current_depth_bytes"):
            if optional_field in fields:
                record[optional_field] = _parse_integer(
                    fields[optional_field], optional_field, phase
                )
        if "current_depth_bytes" in record and "current_rsp" not in record:
            raise ValueError(f"{phase}: current_depth_bytes requires current_rsp")
        if record_kind == "STACK-CHECKPOINT" and not {
            "start",
            "end",
            "current_rsp",
            "current_depth_bytes",
        }.issubset(record):
            raise ValueError(
                f"{phase}: checkpoint requires start, end, current_rsp and current_depth_bytes"
            )

        records[phase] = record
        observed_order.append(phase)

    missing = [phase for phase in REQUIRED_PHASES if phase not in records]
    if missing:
        raise ValueError(f"missing stack telemetry phase(s): {', '.join(missing)}")

    experiment_present = BUDDY_EXPERIMENT_MARKERS.intersection(records)
    if experiment_present:
        missing_experiment = [
            phase for phase in BUDDY_EXPERIMENT_REQUIRED_PHASES if phase not in records
        ]
        if missing_experiment:
            raise ValueError(
                "incomplete Buddy page-table validation checkpoint sequence: "
                + ", ".join(missing_experiment)
            )

    expected_order = [phase for phase in PHASE_ORDER if phase in records]
    if observed_order != expected_order:
        raise ValueError(
            "stack telemetry phases are out of order: " + ", ".join(observed_order)
        )

    buddy_phases = (
        "post_critical_table_reclaim",
        "post_buddy_ownership_commit",
        "post_buddy_runtime",
    )
    buddy_presence = [phase in records for phase in buddy_phases]
    fallback_present = "post_pmm_capacity_fallback" in records
    if not fallback_present and any(buddy_presence) and not all(buddy_presence):
        raise ValueError("incomplete non-CR3 Buddy checkpoint sequence")
    if fallback_present and (buddy_presence[1] or buddy_presence[2] or "post_cr3_rollback" in records):
        raise ValueError("PMM capacity fallback cannot coexist with Buddy commit or CR3 rollback checkpoints")
    if fallback_present and not buddy_presence[0]:
        raise ValueError("PMM capacity fallback checkpoint requires critical-table reclamation")
    if "post_cr3_rollback" in records and any(buddy_presence):
        raise ValueError("CR3 rollback and non-CR3 Buddy checkpoint groups cannot coexist")
    if not any(buddy_presence) and "post_cr3_rollback" not in records and not fallback_present:
        raise ValueError("missing profile-specific Buddy, PMM fallback, or CR3 rollback checkpoints")

    if "buddy_nx_rollback_verified" in records and (
        "buddy_nx_preflight_complete" not in records
        or "buddy_nx_transition_complete" not in records
    ):
        raise ValueError("HHDM NX rollback checkpoint is outside the Buddy NX transaction")

    nx_probe_presence = [phase in records for phase in NX_PROBE_PHASES]
    if any(nx_probe_presence) and not all(nx_probe_presence):
        missing_probe = [
            phase for phase in NX_PROBE_PHASES if phase not in records
        ]
        raise ValueError(
            "incomplete HHDM NX rollback-probe checkpoint sequence: "
            + ", ".join(missing_probe)
        )
    if bool("buddy_nx_rollback_verified" in records) != all(nx_probe_presence):
        raise ValueError(
            "HHDM NX rollback marker and internal rollback-probe checkpoints disagree"
        )

    active_nx_probe_presence = [phase in records for phase in ACTIVE_TABLE_NX_PROBE_PHASES]
    if any(active_nx_probe_presence) and not all(active_nx_probe_presence):
        missing_probe = [
            phase for phase in ACTIVE_TABLE_NX_PROBE_PHASES if phase not in records
        ]
        raise ValueError(
            "incomplete active-table HHDM NX rollback-probe checkpoint sequence: "
            + ", ".join(missing_probe)
        )
    if bool("buddy_active_table_nx_rollback_verified" in records) != all(active_nx_probe_presence):
        raise ValueError(
            "active-table NX rollback marker and internal rollback-probe checkpoints disagree"
        )

    return records


def validate_records(
    records: dict[str, dict[str, int]],
    expected_stack_bytes: int,
    minimum_headroom_bytes: int,
    expected_canary_bytes: int,
) -> None:
    present_phases = [phase for phase in PHASE_ORDER if phase in records]
    for phase in present_phases:
        record = records[phase]
        if record["stack_bytes"] != expected_stack_bytes:
            raise ValueError(
                f"{phase}: expected stack_bytes={expected_stack_bytes}, "
                f"observed {record['stack_bytes']}"
            )
        if record["canary_bytes"] != expected_canary_bytes:
            raise ValueError(
                f"{phase}: expected canary_bytes={expected_canary_bytes}, "
                f"observed {record['canary_bytes']}"
            )
        if record["headroom_bytes"] < minimum_headroom_bytes:
            raise ValueError(
                f"{phase}: headroom {record['headroom_bytes']} is below "
                f"minimum {minimum_headroom_bytes}"
            )
        accounted = (
            record["high_water_bytes"]
            + record["headroom_bytes"]
            + record["canary_bytes"]
        )
        if accounted != record["stack_bytes"]:
            raise ValueError(
                f"{phase}: high-water + headroom + canary = {accounted}, "
                f"expected {record['stack_bytes']}"
            )
        if {"start", "end", "current_rsp"}.issubset(record):
            if record["end"] <= record["start"]:
                raise ValueError(f"{phase}: stack end must be above stack start")
            if record["end"] - record["start"] != record["stack_bytes"]:
                raise ValueError(f"{phase}: stack bounds do not match stack_bytes")
            rsp_in_usable_range = (
                record["start"] + record["canary_bytes"]
                < record["current_rsp"]
                < record["end"]
            )
            if not rsp_in_usable_range:
                raise ValueError(f"{phase}: current RSP is outside the usable stack range")
        if "current_depth_bytes" in record:
            expected_depth = record["end"] - record["current_rsp"]
            if record["current_depth_bytes"] != expected_depth:
                raise ValueError(f"{phase}: current depth does not match stack bounds and RSP")
            if record["current_depth_bytes"] > record["high_water_bytes"]:
                raise ValueError(
                    f"{phase}: current stack depth exceeds observed high-water depth"
                )

    previous_phase = present_phases[0]
    for phase in present_phases[1:]:
        previous = records[previous_phase]
        current = records[phase]
        if current["high_water_bytes"] < previous["high_water_bytes"]:
            raise ValueError(f"{phase} high-water regressed below {previous_phase}")
        if current["headroom_bytes"] > previous["headroom_bytes"]:
            raise ValueError(f"{phase} headroom increased above {previous_phase}")
        previous_phase = phase


def main() -> int:
    argument_parser = argparse.ArgumentParser(description=__doc__)
    argument_parser.add_argument("--serial-log", required=True, type=Path)
    argument_parser.add_argument(
        "--expected-stack-bytes", type=int, default=DEFAULT_STACK_BYTES
    )
    argument_parser.add_argument(
        "--minimum-headroom-bytes", type=int, default=DEFAULT_MINIMUM_HEADROOM_BYTES
    )
    argument_parser.add_argument(
        "--expected-canary-bytes", type=int, default=DEFAULT_CANARY_BYTES
    )
    args = argument_parser.parse_args()

    try:
        text = args.serial_log.read_text(encoding="utf-8", errors="replace")
        records = parse_records(text)
        validate_records(
            records,
            expected_stack_bytes=args.expected_stack_bytes,
            minimum_headroom_bytes=args.minimum_headroom_bytes,
            expected_canary_bytes=args.expected_canary_bytes,
        )
    except (OSError, ValueError) as error:
        print(f"BOOT DIAGNOSIS: {error}", file=sys.stderr)
        return 1

    for phase in PHASE_ORDER:
        if phase not in records:
            continue
        record = records[phase]
        print(
            "\t".join(
                (
                    phase,
                    str(record["stack_bytes"]),
                    str(record["high_water_bytes"]),
                    str(record["headroom_bytes"]),
                    str(record["canary_bytes"]),
                )
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
