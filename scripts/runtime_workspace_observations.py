#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Report cross-profile runtime workspace observations from existing QEMU logs.

This is a host-side, read-only collector. It does not add Kernel counters or
reinterpret source-derived requirements and quiescent snapshots as peaks.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

from physical_memory_accounting import (
    PhysicalMemoryAccountingError,
    load_workspace_capacities,
    number,
    one_line,
    optional_one_line,
    parse_fields,
)

SCHEMA_VERSION = 1
PROFILE_ORDER = (
    "normal",
    "exception",
    "ist",
    "cr3-rollback",
    "hhdm-nx-rollback",
    "buddy-capacity-free-blocks",
    "buddy-capacity-bitmap",
    "buddy-capacity-prepared-descriptors",
    "buddy-capacity-committed-descriptors",
)
COMMITTED_PROFILES = {
    "normal",
    "exception",
    "ist",
    "hhdm-nx-rollback",
}
FALLBACK_PROFILES = {
    "buddy-capacity-free-blocks": "free-blocks",
    "buddy-capacity-bitmap": "bitmap",
    "buddy-capacity-prepared-descriptors": "prepared-descriptors",
    "buddy-capacity-committed-descriptors": "committed-descriptors",
}
CR3_PROFILE = "cr3-rollback"


def fail(message: str) -> None:
    raise PhysicalMemoryAccountingError(message)


def required_fields(
    lines: list[str],
    prefix: str,
    *,
    field_prefix: str | None = None,
) -> dict[str, str]:
    return parse_fields(one_line(lines, prefix), field_prefix or prefix)


def optional_fields(lines: list[str], prefix: str) -> dict[str, str] | None:
    line = optional_one_line(lines, prefix)
    return parse_fields(line, prefix) if line is not None else None


def require_value(fields: dict[str, str], key: str, expected: int, context: str) -> None:
    actual = number(fields, key)
    if actual != expected:
        fail(f"{context}: {key} is {actual}, expected {expected}")


def require_flag(fields: dict[str, str], key: str, expected: str, context: str) -> None:
    actual = fields.get(key)
    if actual != expected:
        fail(f"{context}: {key} is {actual!r}, expected {expected!r}")


def collect_profile(
    profile: str,
    serial_text: str,
    capacities: dict[str, dict[str, int]],
) -> dict[str, Any]:
    if profile not in PROFILE_ORDER:
        fail(f"unknown QEMU profile {profile!r}")
    lines = [line.strip() for line in serial_text.splitlines() if line.strip()]
    if not lines:
        fail(f"QEMU profile {profile!r} has an empty serial log")

    boot = required_fields(lines, "[BOOT] memory_regions=", field_prefix="[BOOT] ")
    acpi = required_fields(lines, "[ACPI-ROOT] ")
    reservation = required_fields(lines, "[RESERVATION] ")
    memory = required_fields(lines, "[MEMORY] active_page_table_frames=", field_prefix="[MEMORY] ")
    pmm = required_fields(lines, "[PMM] frame_size=", field_prefix="[PMM] ")
    plan = required_fields(lines, "[BUDDY-PLAN] ")
    metadata = required_fields(lines, "[BUDDY-METADATA] ")
    batch = required_fields(lines, "[BUDDY-BATCH-PREFLIGHT] ")
    paging = required_fields(lines, "[PAGING] critical_pages_mapped=", field_prefix="[PAGING] ")
    paging_tables = required_fields(lines, "[PAGING] detached_root=", field_prefix="[PAGING] ")
    late = required_fields(lines, "[PMM-LATE-CHECK] ")
    aliases = optional_fields(lines, "[BUDDY-PHYSICAL-ALIASES] ")
    aliases_post = optional_fields(lines, "[BUDDY-PHYSICAL-ALIASES-POST] ")
    if (aliases is None) != (aliases_post is None):
        fail(f"{profile}: physical-alias validation emitted only one side of its audit")
    if profile == "normal" and aliases is not None:
        fail("normal production profile unexpectedly includes the Buddy validation experiment")
    if profile != "normal" and aliases is None:
        fail(f"{profile}: QEMU validation profile is missing the Buddy physical-alias experiment")

    memory_regions = number(boot, "memory_regions")
    mem_entries = required_fields(lines, "[MEM] entries=", field_prefix="[MEM] ")
    require_value(mem_entries, "entries", memory_regions, f"{profile}: BootInfo map")
    if number(acpi, "available") != 1 or acpi.get("checksum") != "valid":
        fail(f"{profile}: ACPI root table is not available with a valid checksum")
    acpi_entries = number(acpi, "entries")

    reservation_records = number(reservation, "records")
    owner_fields = (
        "kernel_owned_records",
        "bootloader_owned_records",
        "firmware_owned_records",
        "device_owned_records",
        "unknown_owned_records",
    )
    if sum(number(reservation, field) for field in owner_fields) != reservation_records:
        fail(f"{profile}: reservation owner counts do not sum to the record count")
    if number(pmm, "reservation_records") != reservation_records:
        fail(f"{profile}: PMM and reservation ledger record counts differ")

    active_page_tables = number(memory, "active_page_table_frames")
    if number(reservation, "active_table_frames") != active_page_tables:
        fail(f"{profile}: reservation and active page-table inventories differ")
    if active_page_tables != (
        number(memory, "bootloader_reclaimable")
        + number(memory, "other_protected")
    ):
        fail(f"{profile}: active page-table ownership categories do not reconcile")

    frame_size = number(pmm, "frame_size", hexadecimal=True)
    if frame_size <= 0 or frame_size & (frame_size - 1):
        fail(f"{profile}: PMM frame size is not a non-zero power of two")
    total_frames = number(pmm, "total_frames")
    usable_frames = number(pmm, "usable_frames")
    reclaimed_frames = number(pmm, "reclaimed_bootloader_frames")
    if usable_frames + reclaimed_frames != total_frames:
        fail(f"{profile}: PMM usable and reclaimed frame counts do not sum to the total")
    if number(pmm, "free_storage_capacity") != capacities["pmm-free"]["capacity_units"]:
        fail(f"{profile}: PMM free-storage capacity differs from the workspace registry")
    plan_zones = number(plan, "zones")
    if number(plan, "frames") != total_frames:
        fail(f"{profile}: Buddy plan does not match the PMM frame inventory")
    if number(metadata, "zones") != plan_zones or number(metadata, "frames") != total_frames:
        fail(f"{profile}: Buddy metadata and plan inventories differ")
    free_block_slots = number(metadata, "free_block_slots")
    bitmap_words = number(metadata, "bitmap_words")
    claim_words = number(metadata, "claim_words")
    if free_block_slots != total_frames:
        fail(f"{profile}: Buddy free-block requirement does not cover every PMM frame")

    if number(batch, "zones") != plan_zones or number(batch, "frames") != total_frames:
        fail(f"{profile}: Buddy batch preflight does not match the source-derived plan")
    if number(batch, "prepared") != plan_zones or number(batch, "audited") != plan_zones:
        fail(f"{profile}: Buddy batch did not prepare and audit every zone")
    prepared_required = number(batch, "prepared_required_bytes")
    committed_required = number(batch, "committed_required_bytes")
    if prepared_required != number(batch, "prepared_slot_bytes") * number(batch, "prepared"):
        fail(f"{profile}: prepared descriptor byte accounting is inconsistent")
    if committed_required != number(batch, "committed_slot_bytes") * number(batch, "audited"):
        fail(f"{profile}: committed descriptor byte accounting is inconsistent")
    if number(batch, "prepared_capacity_bytes") != capacities["buddy-prepared-descriptors"]["capacity_bytes"]:
        fail(f"{profile}: prepared descriptor capacity differs from the static workspace registry")
    if number(batch, "committed_capacity_bytes") != capacities["buddy-committed-descriptors"]["capacity_bytes"]:
        fail(f"{profile}: committed descriptor capacity differs from the static workspace registry")
    if number(batch, "manager_preflight") != 1 or number(batch, "committed") != 0:
        fail(f"{profile}: reversible Buddy batch preflight markers are invalid")
    if number(batch, "restored") != 1:
        fail(f"{profile}: reversible Buddy batch preflight did not restore PMM")

    buddy_metadata_bytes = (
        free_block_slots * capacities["buddy-free-blocks"]["element_size_bytes"]
        + bitmap_words * capacities["buddy-bitmap"]["element_size_bytes"]
        + plan_zones * capacities["buddy-zone-plans"]["element_size_bytes"]
        + claim_words * capacities["buddy-zone-claims"]["element_size_bytes"]
    )
    if buddy_metadata_bytes != number(metadata, "raw_bytes"):
        fail(f"{profile}: Buddy raw metadata bytes do not match the workspace registry")

    # Validate fixed-capacity bounds without treating requirements as live
    # occupancy. The values are retained with their evidence semantics below.
    bounds = (
        ("memory-reservations", reservation_records, False),
        ("active-page-table-frames", active_page_tables, False),
        ("buddy-zone-plans", plan_zones, False),
        ("buddy-free-blocks", free_block_slots, False),
        ("buddy-bitmap", bitmap_words, False),
        ("buddy-prepared-descriptors", prepared_required, True),
        ("buddy-committed-descriptors", committed_required, True),
    )
    for workspace_id, observed, byte_based in bounds:
        capacity = capacities[workspace_id]
        limit = capacity["capacity_bytes"] if byte_based else capacity["capacity_units"]
        if limit <= 0 or observed > limit:
            fail(
                f"{profile}: {workspace_id} requirement {observed} exceeds "
                f"declared capacity {limit}"
            )

    critical_pages = number(paging, "critical_pages_mapped")
    critical_mappings = number(paging, "critical_mappings_verified")
    if critical_pages > capacities["critical-page-workspace"]["capacity_units"]:
        fail(f"{profile}: critical-page workspace capacity exceeded")
    if critical_mappings > capacities["critical-mapping-workspace"]["capacity_units"]:
        fail(f"{profile}: critical-mapping workspace capacity exceeded")
    if critical_mappings < critical_pages:
        fail(f"{profile}: verified critical mappings are fewer than mapped critical pages")

    alias_entries = None
    if aliases is not None and aliases_post is not None:
        if "buddy-alias-inventory" not in capacities:
            fail(f"{profile}: workspace registry is missing the validation-only alias inventory")
        alias_entries = number(aliases, "entries")
        if alias_entries > capacities["buddy-alias-inventory"]["capacity_units"]:
            fail(f"{profile}: physical-alias inventory capacity exceeded")
        if alias_entries != number(aliases, "hhdm_pages") + number(aliases, "kernel_image_pages"):
            fail(f"{profile}: physical-alias entries do not reconcile with HHDM and kernel-image pages")
        require_value(aliases_post, "entries", alias_entries, f"{profile}: post-mutation alias audit")
        require_value(aliases_post, "executable_entries", 0, f"{profile}: post-mutation alias audit")
        require_value(aliases_post, "wx_entries", 0, f"{profile}: post-mutation alias audit")
        require_value(aliases_post, "writable_table_pages", 0, f"{profile}: post-mutation alias audit")
        require_flag(aliases_post, "status", "verified", f"{profile}: post-mutation alias audit")

    late_mode = late.get("mode")
    candidate_capacity = number(late, "candidate_table_capacity") if "candidate_table_capacity" in late else None
    candidate_used_key = "candidate_table_used" if "candidate_table_used" in late else "candidate_used"
    candidate_available_key = (
        "candidate_table_available" if "candidate_table_available" in late else "candidate_available"
    )
    candidate_used = number(late, candidate_used_key)
    candidate_available = number(late, candidate_available_key)
    if candidate_capacity is None:
        # The CR3 rollback profile reports the same fixed candidate-table
        # capacity through its post-resume workspace audit.
        candidate_capacity = capacities["critical-table-frame-tokens"]["capacity_units"]
    if candidate_capacity != capacities["critical-table-frame-tokens"]["capacity_units"]:
        fail(f"{profile}: candidate table-token capacity differs from the static registry")
    if candidate_used + candidate_available != candidate_capacity:
        fail(f"{profile}: candidate table-token used/available counts do not reconcile")
    require_value(paging_tables, "table_frames_used", candidate_used, f"{profile}: page-table token inventory")
    require_value(paging_tables, "table_frames_capacity", candidate_capacity, f"{profile}: page-table token inventory")
    require_value(paging_tables, "table_frames_available", candidate_available, f"{profile}: page-table token inventory")

    late_quiescence = optional_fields(lines, "[PMM-LATE-QUIESCENCE] ")
    token_retained = optional_fields(lines, "[PMM-CRITICAL-TABLES-RETAINED] ")
    ownership_commit = optional_fields(lines, "[BUDDY-OWNERSHIP-COMMIT] ")
    capacity_fault = optional_fields(lines, "[BUDDY-CAPACITY-FAULT-INJECTION] ")
    fallback = optional_fields(lines, "[BUDDY-CAPACITY-FALLBACK] ")
    committed_zone_lines = [line for line in lines if line.startswith("[BUDDY-COMMITTED-ZONE] ")]

    if profile == CR3_PROFILE:
        require_flag(late, "mode", "cr3-rollback-test", f"{profile}: retained candidate")
        require_flag(late, "quiescence", "deferred", f"{profile}: retained candidate")
        require_value(late, "consistent", 1, f"{profile}: retained candidate")
        require_value(late, "allocated", 512, f"{profile}: retained candidate")
        require_value(late, "candidate_frames", 512, f"{profile}: retained candidate")
        require_value(late, "claims_clear", 1, f"{profile}: retained candidate")
        require_value(late, "interrupts_disabled", 1, f"{profile}: retained candidate")
        if (
            late_quiescence is not None
            or token_retained is not None
            or ownership_commit is not None
            or capacity_fault is not None
        ):
            fail(f"{profile}: retained candidate must not be reported as quiescent or gate-retained")
        if committed_zone_lines:
            fail(f"{profile}: retained candidate must not emit committed Buddy zone inventory")
        if fallback is not None:
            fail(f"{profile}: CR3 retention profile must not be a capacity fallback")

        resume_workspace = required_fields(lines, "[CR3-POST-RESUME-WORKSPACE] ")
        resume_pmm = required_fields(lines, "[CR3-POST-RESUME-PMM] ")
        resume_marker = required_fields(lines, "[PMM-CR3-POST-RESUME] ")
        require_value(resume_workspace, "capacity", candidate_capacity, f"{profile}: post-resume workspace")
        require_value(resume_workspace, "expected_capacity", candidate_capacity, f"{profile}: post-resume workspace")
        require_value(resume_workspace, "used", candidate_used, f"{profile}: post-resume workspace")
        require_value(resume_workspace, "expected_used", candidate_used, f"{profile}: post-resume workspace")
        require_value(resume_workspace, "available", candidate_available, f"{profile}: post-resume workspace")
        require_value(resume_workspace, "expected_available", candidate_available, f"{profile}: post-resume workspace")
        require_value(resume_workspace, "mappings", number(paging_tables, "mappings"), f"{profile}: post-resume workspace")
        require_value(resume_workspace, "expected_mappings", number(paging_tables, "mappings"), f"{profile}: post-resume workspace")
        require_value(resume_workspace, "unique_aligned_frames", 1, f"{profile}: post-resume workspace")
        for key in (
            "used_plus_available_valid",
            "capacity_match",
            "used_match",
            "available_match",
            "mapping_count_match",
            "slots_match",
            "active_slots_match",
            "workspace_verified",
        ):
            require_value(resume_workspace, key, 1, f"{profile}: post-resume workspace")
        require_value(resume_pmm, "consistent", 1, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "allocated", 512, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "expected_allocated", 512, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "total", total_frames, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "expected_total", total_frames, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "allocated_match", 1, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "total_match", 1, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "claims_clear", 1, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "interrupts_disabled", 1, f"{profile}: post-resume PMM")
        require_value(resume_pmm, "verified", 1, f"{profile}: post-resume PMM")
        require_value(resume_marker, "consistent", 1, f"{profile}: post-resume marker")
        require_value(resume_marker, "root_slot_verified", 1, f"{profile}: post-resume marker")
        require_value(resume_marker, "kernel_translation_verified", 1, f"{profile}: post-resume marker")
        require_value(resume_marker, "stack_translation_verified", 1, f"{profile}: post-resume marker")
        require_value(resume_marker, "claims_clear", 1, f"{profile}: post-resume marker")
        require_value(resume_marker, "interrupts_disabled", 1, f"{profile}: post-resume marker")
        require_flag(resume_marker, "status", "verified", f"{profile}: post-resume marker")
        pmm_issued = number(resume_pmm, "issued")
        pmm_reusable = number(resume_pmm, "reusable")
        if pmm_issued != 512 + pmm_reusable:
            fail(f"{profile}: retained-candidate PMM issued/reusable accounting is inconsistent")
        if number(resume_pmm, "never_issued_present") != 1:
            fail(f"{profile}: retained-candidate PMM never-issued count is unavailable")
        if pmm_issued + number(resume_pmm, "never_issued") != total_frames:
            fail(f"{profile}: retained-candidate PMM frame inventory does not reconcile")
        pmm_snapshot_kind = "post-resume retained-candidate snapshot"
        pmm_allocated = number(resume_pmm, "allocated")
        pmm_reusable = number(resume_pmm, "reusable")
        pmm_issued = number(resume_pmm, "issued")
        buddy_disposition = "CR3 candidate retained for post-resume verification"
    else:
        if late_mode is not None:
            fail(f"{profile}: unexpected PMM late-check mode {late_mode!r}")
        require_value(late, "consistent", 1, f"{profile}: PMM late check")
        require_value(late, "quiescent", 1, f"{profile}: PMM late check")
        require_value(late, "allocated", 0, f"{profile}: PMM late check")
        require_value(late, "total", total_frames, f"{profile}: PMM late check")
        require_value(late, "expected", total_frames, f"{profile}: PMM late check")
        require_value(late, "claims_clear", 1, f"{profile}: PMM late check")
        require_value(late, "interrupts_disabled", 1, f"{profile}: PMM late check")
        require_value(late, "failed_mask", 0, f"{profile}: PMM late check")
        issued = number(late, "issued")
        reusable = number(late, "reusable")
        if issued != reusable + candidate_used or issued > total_frames:
            fail(f"{profile}: PMM issued/reusable quiescent accounting is inconsistent")
        if late_quiescence is None:
            fail(f"{profile}: PMM late quiescence confirmation is missing")
        require_value(late_quiescence, "consistent", 1, f"{profile}: PMM late quiescence")
        require_value(late_quiescence, "quiescent", 1, f"{profile}: PMM late quiescence")
        require_value(late_quiescence, "allocated", 0, f"{profile}: PMM late quiescence")
        require_value(late_quiescence, "frames", total_frames, f"{profile}: PMM late quiescence")
        require_value(late_quiescence, "issued", issued, f"{profile}: PMM late quiescence")
        require_value(late_quiescence, "reusable", reusable, f"{profile}: PMM late quiescence")
        require_value(late_quiescence, "claims_clear", 1, f"{profile}: PMM late quiescence")
        require_value(late_quiescence, "interrupts_disabled", 1, f"{profile}: PMM late quiescence")
        require_value(late, "candidate_table_capacity", candidate_capacity, f"{profile}: PMM late check")
        if token_retained is None:
            fail(f"{profile}: candidate table-token retention record is missing")
        require_value(token_retained, "capacity", candidate_capacity, f"{profile}: token retention")
        require_value(token_retained, "used", candidate_used, f"{profile}: token retention")
        require_value(token_retained, "retained", candidate_used, f"{profile}: token retention")
        require_value(token_retained, "returned", candidate_capacity - candidate_used, f"{profile}: token retention")
        require_value(token_retained, "root_active_production", 1, f"{profile}: token retention")

        pmm_snapshot_kind = "late PMM quiescent snapshot"
        pmm_allocated = number(late, "allocated")
        pmm_reusable = reusable
        pmm_issued = issued

        if profile in COMMITTED_PROFILES:
            if fallback is not None or capacity_fault is not None or ownership_commit is None:
                fail(f"{profile}: normal profile must commit Buddy ownership, not fallback")
            require_value(ownership_commit, "zones", plan_zones, f"{profile}: Buddy ownership commit")
            require_value(ownership_commit, "frames", total_frames, f"{profile}: Buddy ownership commit")
            require_value(ownership_commit, "claims", plan_zones, f"{profile}: Buddy ownership commit")
            require_value(ownership_commit, "committed", 1, f"{profile}: Buddy ownership commit")
            require_flag(ownership_commit, "pmm_restoration", "forbidden", f"{profile}: Buddy ownership commit")
            if len(committed_zone_lines) != plan_zones:
                fail(f"{profile}: committed Buddy zone inventory is incomplete")
            committed_zones = [
                parse_fields(line, "[BUDDY-COMMITTED-ZONE] ")
                for line in committed_zone_lines
            ]
            free_sum = 0
            allocated_sum = 0
            previous_zone_end = 0
            for expected_index, zone in enumerate(committed_zones):
                require_value(zone, "index", expected_index, f"{profile}: committed zone order")
                zone_free = number(zone, "free")
                zone_allocated = number(zone, "allocated")
                zone_base = number(zone, "base", hexadecimal=True)
                zone_frames = zone_free + zone_allocated
                if zone_frames <= 0 or zone_base % frame_size:
                    fail(f"{profile}: committed Buddy zone is empty or not frame-aligned")
                zone_end = zone_base + zone_frames * frame_size
                if zone_end > (1 << 64) or zone_base < previous_zone_end:
                    fail(f"{profile}: committed Buddy zone ranges overlap or overflow")
                previous_zone_end = zone_end
                free_sum += zone_free
                allocated_sum += zone_allocated
            if free_sum + allocated_sum != total_frames:
                fail(f"{profile}: committed-zone frame totals do not match PMM")
            if allocated_sum != candidate_used:
                fail(f"{profile}: committed-zone allocated frames are not exactly the retained live tables")
            stress = required_fields(lines, "[BUDDY-RUNTIME-STRESS] ")
            require_value(stress, "committed", 1, f"{profile}: Buddy runtime stress")
            require_value(stress, "allocated_frames", 15, f"{profile}: Buddy runtime stress")
            require_value(stress, "freed", number(stress, "allocations"), f"{profile}: Buddy runtime stress")
            require_value(stress, "free_frames", total_frames - candidate_used, f"{profile}: Buddy runtime stress")
            buddy_disposition = "Buddy ownership committed; retained live table frames allocated"
        else:
            expected_fallback = FALLBACK_PROFILES.get(profile)
            if (
                expected_fallback is None
                or fallback is None
                or capacity_fault is None
                or ownership_commit is not None
            ):
                fail(f"{profile}: expected a PMM-restored Buddy capacity fallback")
            require_flag(capacity_fault, "workspace", expected_fallback, f"{profile}: capacity fault injection")
            require_flag(fallback, "workspace", expected_fallback, f"{profile}: capacity fallback")
            require_value(fallback, "frames", total_frames, f"{profile}: capacity fallback")
            require_value(fallback, "reservations", reservation_records, f"{profile}: capacity fallback")
            require_value(fallback, "pmm_probe", 1, f"{profile}: capacity fallback")
            require_value(fallback, "committed", 0, f"{profile}: capacity fallback")
            require_value(fallback, "restored", 1, f"{profile}: capacity fallback")
            if committed_zone_lines:
                fail(f"{profile}: capacity fallback must not emit committed Buddy zones")
            buddy_disposition = f"PMM restored after {expected_fallback} capacity fallback"

    if candidate_used > capacities["critical-table-frame-tokens"]["capacity_units"]:
        fail(f"{profile}: critical table-frame token workspace capacity exceeded")

    # The committed Buddy zone snapshot is a final quiescent count, not a
    # peak-occupancy counter. The capacity-fallback and CR3 profiles are
    # intentionally reported with distinct lifecycle states.
    workspaces = {
        "memory-reservations": {
            "observed": reservation_records,
            "unit": "records",
            "semantics": "reservation-ledger snapshot",
        },
        "active-page-table-frames": {
            "observed": active_page_tables,
            "unit": "frames",
            "semantics": "active page-table inventory snapshot",
        },
        "buddy-zone-plans": {
            "observed": plan_zones,
            "unit": "zones",
            "semantics": "source-derived plan requirement",
        },
        "buddy-free-blocks": {
            "observed": free_block_slots,
            "unit": "slots",
            "semantics": "source-derived requirement; not live occupancy",
        },
        "buddy-bitmap": {
            "observed": bitmap_words,
            "unit": "words",
            "semantics": "source-derived requirement; not live occupancy",
        },
        "buddy-zone-claims": {
            "observed": claim_words,
            "unit": "words",
            "semantics": "source-derived atomic claim-bitmap requirement",
        },
        "buddy-prepared-descriptors": {
            "observed": prepared_required,
            "unit": "bytes",
            "semantics": "batch preflight requirement; not peak live occupancy",
        },
        "buddy-committed-descriptors": {
            "observed": committed_required,
            "unit": "bytes",
            "semantics": "batch preflight requirement; not peak live occupancy",
        },
        "critical-table-frame-tokens": {
            "observed": candidate_used,
            "unit": "tokens",
            "semantics": "candidate page-table token count at the retained/reclaim audit",
        },
        "critical-mapping-workspace": {
            "observed": critical_mappings,
            "unit": "records",
            "semantics": "critical mapping descriptors verified",
        },
        "critical-page-workspace": {
            "observed": critical_pages,
            "unit": "pages",
            "semantics": "unique critical pages mapped",
        },
        "pmm-free": {
            "observed": pmm_reusable,
            "unit": "frames",
            "semantics": pmm_snapshot_kind + "; not historical peak occupancy",
        },
    }
    if alias_entries is not None:
        workspaces["buddy-alias-inventory"] = {
            "observed": alias_entries,
            "unit": "records",
            "semantics": "physical-alias audit record count in the QEMU validation build",
        }

    for workspace_id, item in workspaces.items():
        cap = capacities[workspace_id]
        if item["unit"] == "bytes":
            capacity_value = cap["capacity_bytes"]
        else:
            capacity_value = cap["capacity_units"]
        if capacity_value <= 0 or item["observed"] > capacity_value:
            fail(
                f"{profile}: {workspace_id} observation {item['observed']} "
                f"exceeds capacity {capacity_value}"
            )
        item["capacity"] = capacity_value
        item["headroom"] = capacity_value - item["observed"]
        item["utilization_percent"] = round(item["observed"] / capacity_value * 100, 2)

    return {
        "profile": profile,
        "boot": {
            "memory_map_entries": memory_regions,
            "acpi_root_entries": acpi_entries,
        },
        "reservations": {
            "records": reservation_records,
            "claim_bytes_sum": number(reservation, "claim_bytes"),
            "claim_bytes_sum_is_unique": False,
        },
        "pmm": {
            "frame_size_bytes": number(pmm, "frame_size", hexadecimal=True),
            "total_frames": total_frames,
            "usable_frames": number(pmm, "usable_frames"),
            "reclaimed_bootloader_frames": number(pmm, "reclaimed_bootloader_frames"),
            "reserved_frames": number(pmm, "reserved_frames"),
            "free_storage_capacity": number(pmm, "free_storage_capacity"),
            "late_snapshot_kind": pmm_snapshot_kind,
            "late_allocated_frames": pmm_allocated,
            "late_issued_frames": pmm_issued,
            "late_reusable_frames": pmm_reusable,
        },
        "buddy": {
            "zones": plan_zones,
            "frames": total_frames,
            "max_order": number(plan, "max_order"),
            "metadata_required_bytes": number(metadata, "raw_bytes"),
            "free_block_slots_required": free_block_slots,
            "bitmap_words_required": bitmap_words,
            "prepared_descriptor_required_bytes": prepared_required,
            "committed_descriptor_required_bytes": committed_required,
            "candidate_table_token_capacity": candidate_capacity,
            "candidate_table_tokens_used_at_audit": candidate_used,
            "candidate_table_tokens_available_at_audit": candidate_available,
            "disposition": buddy_disposition,
        },
        "paging": {
            "active_page_table_frames": active_page_tables,
            "critical_pages_mapped": critical_pages,
            "critical_mappings_verified": critical_mappings,
            "physical_alias_audit_entries": alias_entries,
            "post_mutation_alias_audit_verified": True,
        },
        "workspaces": workspaces,
    }


def collect_report(
    profiles: dict[str, str],
    footprint: dict[str, Any],
    workspace_registry_path: Path,
) -> dict[str, Any]:
    missing = [name for name in PROFILE_ORDER if name not in profiles]
    unknown = [name for name in profiles if name not in PROFILE_ORDER]
    if missing:
        fail(f"missing QEMU profile(s): {', '.join(missing)}")
    if unknown:
        fail(f"unknown QEMU profile(s): {', '.join(unknown)}")

    provenance = footprint.get("provenance")
    if not isinstance(provenance, dict):
        fail("ELF footprint artifact has no provenance block")
    required = (
        "source_commit",
        "ci_run_id",
        "rust_toolchain",
        "target_triple",
        "build_profile",
        "qemu_guest_ram_mib",
    )
    missing_provenance = [key for key in required if key not in provenance]
    if missing_provenance:
        fail(f"ELF footprint provenance is missing: {', '.join(missing_provenance)}")

    capacities = load_workspace_capacities(workspace_registry_path)
    required_workspaces = (
        "memory-reservations",
        "active-page-table-frames",
        "buddy-zone-plans",
        "buddy-free-blocks",
        "buddy-bitmap",
        "buddy-prepared-descriptors",
        "buddy-committed-descriptors",
        "critical-table-frame-tokens",
        "critical-mapping-workspace",
        "critical-page-workspace",
        "pmm-free",
        "buddy-zone-claims",
    )
    missing_workspaces = [key for key in required_workspaces if key not in capacities]
    if missing_workspaces:
        fail(f"workspace registry is missing: {', '.join(missing_workspaces)}")

    results = []
    for profile in PROFILE_ORDER:
        try:
            results.append(collect_profile(profile, profiles[profile], capacities))
        except PhysicalMemoryAccountingError as error:
            fail(f"QEMU profile {profile!r} failed workspace observation validation: {error}")

    summary = []
    summary_workspaces = list(required_workspaces)
    if any("buddy-alias-inventory" in profile["workspaces"] for profile in results):
        summary_workspaces.append("buddy-alias-inventory")
    for workspace_id in summary_workspaces:
        candidates = [
            {
                "profile": profile["profile"],
                **profile["workspaces"][workspace_id],
            }
            for profile in results
            if workspace_id in profile["workspaces"]
        ]
        maximum = max(candidates, key=lambda item: item["observed"])
        summary.append(
            {
                "workspace_id": workspace_id,
                "max_observed": maximum["observed"],
                "profile": maximum["profile"],
                "capacity": maximum["capacity"],
                "headroom": maximum["headroom"],
                "utilization_percent": maximum["utilization_percent"],
                "unit": maximum["unit"],
                "semantics": maximum["semantics"],
            }
        )

    return {
        "schema_version": SCHEMA_VERSION,
        "provenance": {key: provenance[key] for key in required},
        "profile_count": len(results),
        "profiles": results,
        "cross_profile_workspace_summary": summary,
        "limitations": [
            "The report aggregates existing boot diagnostics; it adds no Kernel runtime counter or allocation.",
            "Maximum observed values are maxima across the listed QEMU profile checkpoints, not proven temporal high-water marks.",
            "Buddy free-block slots, bitmap words and descriptor bytes are source-derived/preflight requirements, not live occupancy.",
            "PMM reusable-frame values are lifecycle-specific snapshots; cumulative issued frames are not peak concurrent allocation.",
            "The CR3 rollback profile intentionally retains 512 candidate frames and defers PMM quiescence for post-resume verification.",
            "The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support claim.",
            "The normal production profile excludes the Buddy page-table validation experiment; its dedicated static workspaces are present only in specialized QEMU validation builds.",
            "No steady-state workload memory or device-class support claim is produced.",
        ],
    }


def render_markdown(report: dict[str, Any]) -> str:
    provenance = report["provenance"]
    lines = [
        "# ZyrOS cross-profile workspace observations",
        "",
        f"- Source commit: `{provenance['source_commit']}`",
        f"- CI run: `{provenance['ci_run_id']}`",
        f"- Toolchain: `{provenance['rust_toolchain']}`",
        f"- Target: `{provenance['target_triple']}`",
        f"- Build profile: `{provenance['build_profile']}`",
        f"- QEMU guest RAM: {provenance['qemu_guest_ram_mib']} MiB (test configuration)",
        f"- Validated profiles: {report['profile_count']}",
        "",
        "## Cross-profile workspace summary",
        "",
        "| Workspace | Maximum observed / required | Profile | Capacity | Headroom | Utilization | Evidence semantics |",
        "|---|---:|---|---:|---:|---:|---|",
    ]
    for item in report["cross_profile_workspace_summary"]:
        unit = item["unit"]
        if item["max_observed"] == 1:
            unit = {
                "bytes": "byte",
                "entries": "entry",
                "frames": "frame",
                "pages": "page",
                "records": "record",
                "slots": "slot",
                "tokens": "token",
                "words": "word",
                "zones": "zone",
            }.get(unit, unit)
        lines.append(
            f"| `{item['workspace_id']}` | {item['max_observed']:,} {unit} "
            f"| `{item['profile']}` | {item['capacity']:,} | {item['headroom']:,} "
            f"| {item['utilization_percent']:.2f}% | {item['semantics']} |"
        )
    lines.extend(
        [
            "",
            "## Per-profile matrix",
            "",
            "| Profile | Map entries | ACPI entries | Reservations | PMM frames | Buddy zones | Free-block slots required | Descriptor bytes (prepared/committed) | Critical pages / mappings | PMM late state | Buddy disposition |",
            "|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|",
        ]
    )
    for profile in report["profiles"]:
        lines.append(
            f"| `{profile['profile']}` | {profile['boot']['memory_map_entries']} "
            f"| {profile['boot']['acpi_root_entries']} | {profile['reservations']['records']:,} "
            f"| {profile['pmm']['total_frames']:,} | {profile['buddy']['zones']} "
            f"| {profile['buddy']['free_block_slots_required']:,} "
            f"| {profile['buddy']['prepared_descriptor_required_bytes']:,} / "
            f"{profile['buddy']['committed_descriptor_required_bytes']:,} "
            f"| {profile['paging']['critical_pages_mapped']:,} / "
            f"{profile['paging']['critical_mappings_verified']:,} "
            f"| {profile['pmm']['late_snapshot_kind']} "
            f"| {profile['buddy']['disposition']} |"
        )
    lines.extend(["", "## Interpretation and limitations", ""])
    lines.extend(f"- {item}" for item in report["limitations"])
    lines.extend(
        [
            "",
            "This report is read-only. It does not authorize a workspace capacity reduction, allocator change, stack resize, paging change or production CR3 activation.",
            "",
        ]
    )
    return "\n".join(lines)


def write_report(report: dict[str, Any], output_dir: Path) -> None:
    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / "runtime-workspace-observations.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    (output_dir / "runtime-workspace-observations.md").write_text(
        render_markdown(report),
        encoding="utf-8",
    )


def parse_profile_argument(value: str) -> tuple[str, Path]:
    if "=" not in value:
        raise argparse.ArgumentTypeError("profile must be NAME=PATH")
    name, path = value.split("=", 1)
    if not name or not path:
        raise argparse.ArgumentTypeError("profile must be NAME=PATH")
    return name, Path(path)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--footprint-json", required=True, type=Path)
    parser.add_argument("--workspace-registry", required=True, type=Path)
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--profile", action="append", required=True, type=parse_profile_argument)
    args = parser.parse_args()

    profiles: dict[str, str] = {}
    for name, path in args.profile:
        if name in profiles:
            fail(f"duplicate QEMU profile(s): {name}")
        try:
            profiles[name] = path.read_text(encoding="utf-8")
        except OSError as error:
            fail(f"could not read QEMU profile {name!r} at {path}: {error}")

    try:
        footprint = json.loads(args.footprint_json.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        fail(f"could not read ELF footprint JSON: {error}")

    report = collect_report(profiles, footprint, args.workspace_registry)
    write_report(report, args.output_dir)
    print(
        f"Cross-profile workspace observations accepted for {report['profile_count']} QEMU profiles"
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except PhysicalMemoryAccountingError as error:
        print(f"runtime workspace observations: {error}", file=sys.stderr)
        raise SystemExit(1)
