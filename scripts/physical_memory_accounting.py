#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Build a read-only physical-memory accounting report from the normal QEMU boot.

The collector consumes diagnostics already emitted by the Kernel. It adds no
runtime instrumentation and deliberately keeps address-map bytes, reservation
claims, PMM frame inventory, page-table coverage and workspace requirements as
separate accounting domains.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import Any

SCHEMA_VERSION = 1
PAGE_KIND_NAMES = (
    "USABLE",
    "RESERVED",
    "ACPI_RECLAIMABLE",
    "ACPI_NVS",
    "BAD_MEMORY",
    "BOOTLOADER_RECLAIMABLE",
    "RECLAIMED_BOOTLOADER",
    "EXECUTABLE_AND_MODULES",
    "FRAMEBUFFER",
    "RESERVED_MAPPED",
    "UNKNOWN",
)


class PhysicalMemoryAccountingError(RuntimeError):
    """Raised when required boot diagnostics are missing or inconsistent."""


def fail(message: str) -> None:
    raise PhysicalMemoryAccountingError(message)


def parse_fields(line: str, prefix: str) -> dict[str, str]:
    if not line.startswith(prefix):
        fail(f"expected line prefix {prefix!r}")
    fields: dict[str, str] = {}
    for token in line[len(prefix):].strip().split():
        if "=" not in token:
            continue
        key, value = token.split("=", 1)
        if key in fields:
            fail(f"duplicate field {key!r} in {prefix.strip()} line")
        fields[key] = value
    return fields


def one_line(lines: list[str], prefix: str) -> str:
    matches = [line for line in lines if line.startswith(prefix)]
    if len(matches) != 1:
        fail(f"expected exactly one {prefix.strip()} diagnostic; found {len(matches)}")
    return matches[0]


def optional_one_line(lines: list[str], prefix: str) -> str | None:
    matches = [line for line in lines if line.startswith(prefix)]
    if len(matches) > 1:
        fail(f"expected at most one {prefix.strip()} diagnostic; found {len(matches)}")
    return matches[0] if matches else None


def number(fields: dict[str, str], key: str, *, hexadecimal: bool = False) -> int:
    value = fields.get(key)
    if value is None:
        fail(f"required diagnostic field {key!r} is missing")
    try:
        if hexadecimal or value.lower().startswith("0x"):
            return int(value, 16)
        return int(value, 10)
    except ValueError as error:
        raise PhysicalMemoryAccountingError(
            f"diagnostic field {key!r} is not an integer: {value!r}"
        ) from error


def parse_memory_map(lines: list[str]) -> dict[str, Any]:
    entry_count_fields = parse_fields(one_line(lines, "[MEM] entries="), "[MEM] ")
    expected_count = number(entry_count_fields, "entries")
    pattern = re.compile(
        r"^\[MEM\] #(?P<index>\d+) base=(?P<base>0x[0-9a-fA-F]+) "
        r"length=(?P<length>0x[0-9a-fA-F]+) type=(?P<kind>[A-Z0-9_]+)$"
    )
    entries: list[dict[str, Any]] = []
    for line in lines:
        match = pattern.match(line)
        if not match:
            continue
        index = int(match.group("index"))
        base = int(match.group("base"), 16)
        length = int(match.group("length"), 16)
        kind = match.group("kind")
        if index != len(entries):
            fail(f"memory-map entry index {index} is not contiguous")
        if length <= 0 or base + length > (1 << 64):
            fail(f"memory-map entry {index} has an empty or overflowing range")
        if entries and base < entries[-1]["end_exclusive"]:
            fail(f"memory-map entry {index} overlaps or precedes its predecessor")
        entries.append(
            {
                "index": index,
                "base": base,
                "length_bytes": length,
                "end_exclusive": base + length,
                "kind": kind,
            }
        )
    if len(entries) != expected_count or not entries:
        fail(f"memory-map entry count mismatch: declared {expected_count}, parsed {len(entries)}")

    categories: dict[str, dict[str, int]] = {
        kind: {"regions": 0, "bytes": 0} for kind in PAGE_KIND_NAMES
    }
    for entry in entries:
        kind = entry["kind"]
        if kind not in categories:
            categories[kind] = {"regions": 0, "bytes": 0}
        categories[kind]["regions"] += 1
        categories[kind]["bytes"] += entry["length_bytes"]

    usable_line = parse_fields(one_line(lines, "[MEM] usable_regions="), "[MEM] ")
    usable_regions = number(usable_line, "usable_regions")
    usable_bytes = number(usable_line, "usable_bytes", hexadecimal=True)
    if categories["USABLE"]["regions"] != usable_regions:
        fail("reported usable-region count differs from the normalized memory map")
    if categories["USABLE"]["bytes"] != usable_bytes:
        fail("reported usable bytes differ from the normalized memory map")

    return {
        "entry_count": len(entries),
        "described_address_bytes": sum(entry["length_bytes"] for entry in entries),
        "categories": categories,
        "allocatable_source": {
            "usable_raw_bytes": categories["USABLE"]["bytes"],
            "bootloader_reclaimable_raw_bytes": categories["BOOTLOADER_RECLAIMABLE"]["bytes"],
            "combined_raw_bytes": (
                categories["USABLE"]["bytes"]
                + categories["BOOTLOADER_RECLAIMABLE"]["bytes"]
            ),
        },
        "entries": entries,
    }


def aligned_frame_count(entries: list[dict[str, Any]], kind: str, frame_size: int) -> int:
    total = 0
    for entry in entries:
        if entry["kind"] != kind:
            continue
        start = max(entry["base"], frame_size)
        start = ((start + frame_size - 1) // frame_size) * frame_size
        end = entry["end_exclusive"] & ~(frame_size - 1)
        if start < end:
            total += (end - start) // frame_size
    return total


def load_workspace_capacities(path: Path) -> dict[str, dict[str, int]]:
    try:
        registry = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise PhysicalMemoryAccountingError(f"could not read workspace registry: {error}") from error
    if registry.get("schema_version") != 1 or not isinstance(registry.get("entries"), list):
        fail("workspace registry schema is unsupported")
    capacities: dict[str, dict[str, int]] = {}
    for entry in registry["entries"]:
        identifier = entry.get("id")
        if not isinstance(identifier, str) or identifier in capacities:
            fail("workspace registry contains a missing or duplicate object id")
        capacity = entry.get("capacity")
        element_size = entry.get("element_size_bytes")
        capacity_bytes = entry.get("capacity_bytes")
        if capacity is not None and element_size is not None:
            capacity_bytes = int(capacity) * int(element_size)
        capacities[identifier] = {
            "capacity_units": int(capacity) if capacity is not None else 0,
            "element_size_bytes": int(element_size) if element_size is not None else 0,
            "capacity_bytes": int(capacity_bytes) if capacity_bytes is not None else 0,
        }
    return capacities


def workspace_observation(
    capacities: dict[str, dict[str, int]],
    identifier: str,
    observed: int,
    unit: str,
    *,
    byte_based: bool = False,
    interpretation: str,
) -> dict[str, Any]:
    if identifier not in capacities:
        fail(f"workspace registry is missing required object {identifier!r}")
    capacity = capacities[identifier]
    capacity_value = capacity["capacity_bytes"] if byte_based else capacity["capacity_units"]
    if capacity_value <= 0:
        fail(f"workspace {identifier!r} has no usable capacity declaration")
    if observed < 0 or observed > capacity_value:
        fail(
            f"observed {identifier} requirement {observed} {unit} exceeds "
            f"declared capacity {capacity_value}"
        )
    return {
        "workspace_id": identifier,
        "observed": observed,
        "capacity": capacity_value,
        "unit": unit,
        "headroom": capacity_value - observed,
        "utilization_percent": round((observed / capacity_value) * 100, 2),
        "interpretation": interpretation,
    }


def collect_accounting(
    serial_text: str,
    footprint: dict[str, Any],
    workspace_registry_path: Path,
    *,
    profile: str = "normal",
) -> dict[str, Any]:
    if profile != "normal":
        fail("physical-memory baseline currently accepts only the normal QEMU profile")
    lines = [line.strip() for line in serial_text.splitlines() if line.strip()]
    if not lines:
        fail("QEMU serial log is empty")

    provenance = footprint.get("provenance")
    if not isinstance(provenance, dict):
        fail("ELF footprint artifact has no provenance block")
    required_provenance = (
        "source_commit",
        "ci_run_id",
        "rust_toolchain",
        "target_triple",
        "build_profile",
        "qemu_guest_ram_mib",
    )
    missing_provenance = [key for key in required_provenance if key not in provenance]
    if missing_provenance:
        fail(f"ELF footprint provenance is missing: {', '.join(missing_provenance)}")

    memory_map = parse_memory_map(lines)
    entries = memory_map.pop("entries")
    reservation = parse_fields(one_line(lines, "[RESERVATION] "), "[RESERVATION] ")
    reclaim = parse_fields(one_line(lines, "[RECLAIM] "), "[RECLAIM] ")
    pmm = parse_fields(one_line(lines, "[PMM] frame_size="), "[PMM] ")
    page_tables = parse_fields(
        one_line(lines, "[MEMORY] active_page_table_frames="), "[MEMORY] "
    )
    direct_map = parse_fields(one_line(lines, "[MEMORY] hhdm_regions="), "[MEMORY] ")
    hhdm_audit = parse_fields(one_line(lines, "[HHDM-AUDIT] "), "[HHDM-AUDIT] ")
    buddy_plan = parse_fields(one_line(lines, "[BUDDY-PLAN] "), "[BUDDY-PLAN] ")
    buddy_metadata = parse_fields(one_line(lines, "[BUDDY-METADATA] "), "[BUDDY-METADATA] ")
    batch = parse_fields(one_line(lines, "[BUDDY-BATCH-PREFLIGHT] "), "[BUDDY-BATCH-PREFLIGHT] ")
    late = parse_fields(one_line(lines, "[PMM-LATE-QUIESCENCE] "), "[PMM-LATE-QUIESCENCE] ")
    commit = parse_fields(one_line(lines, "[BUDDY-OWNERSHIP-COMMIT] "), "[BUDDY-OWNERSHIP-COMMIT] ")
    critical_retained = parse_fields(
        one_line(lines, "[PMM-CRITICAL-TABLES-RETAINED] "),
        "[PMM-CRITICAL-TABLES-RETAINED] ",
    )
    retained_table_frames = number(critical_retained, "retained")
    paging_summary = parse_fields(one_line(lines, "[PAGING] critical_pages_mapped="), "[PAGING] ")
    paging_plan = parse_fields(one_line(lines, "[PAGING] kernel_image_pages="), "[PAGING] ")
    paging_tables = parse_fields(one_line(lines, "[PAGING] detached_root="), "[PAGING] ")
    alias_line = optional_one_line(lines, "[BUDDY-PHYSICAL-ALIASES] ")
    alias = parse_fields(alias_line, "[BUDDY-PHYSICAL-ALIASES] ") if alias_line else None
    boot_line = parse_fields(one_line(lines, "[BOOT] memory_regions="), "[BOOT] ")
    acpi_line = optional_one_line(lines, "[ACPI-ROOT] ")
    acpi = parse_fields(acpi_line, "[ACPI-ROOT] ") if acpi_line else None
    descriptor_line = optional_one_line(lines, "[DESC] ")
    descriptors = parse_fields(descriptor_line, "[DESC] ") if descriptor_line else None
    kimg_line = parse_fields(one_line(lines, "[KIMG] total_pages="), "[KIMG] ")
    stack_line = optional_one_line(lines, "[STACK] phase=final_runtime_ready ")
    stack = parse_fields(stack_line, "[STACK] ") if stack_line else None

    frame_size = number(pmm, "frame_size", hexadecimal=True)
    if frame_size <= 0 or frame_size & (frame_size - 1):
        fail("PMM frame size is not a non-zero power of two")

    map_usable_frames = aligned_frame_count(entries, "USABLE", frame_size)
    map_reclaimable_frames = aligned_frame_count(entries, "BOOTLOADER_RECLAIMABLE", frame_size)
    pmm_total_frames = number(pmm, "total_frames")
    pmm_usable_frames = number(pmm, "usable_frames")
    pmm_reclaimed_frames = number(pmm, "reclaimed_bootloader_frames")
    pmm_bootloader_reserved_frames = number(pmm, "bootloader_reserved_frames")
    pmm_reserved_frames = number(pmm, "reserved_frames")
    if pmm_reserved_frames < pmm_bootloader_reserved_frames:
        fail("PMM bootloader-reserved frames exceed all reserved allocatable frames")
    usable_reserved_frames = pmm_reserved_frames - pmm_bootloader_reserved_frames

    if map_usable_frames - usable_reserved_frames != pmm_usable_frames:
        fail("PMM usable-frame count does not reconcile with aligned map ranges and reservations")
    if map_reclaimable_frames - pmm_bootloader_reserved_frames != pmm_reclaimed_frames:
        fail("PMM reclaimed-frame count does not reconcile with bootloader-reclaimable ranges")
    if map_usable_frames + map_reclaimable_frames - pmm_reserved_frames != pmm_total_frames:
        fail("PMM total-frame count does not reconcile with allocatable map ranges")
    if pmm_usable_frames + pmm_reclaimed_frames != pmm_total_frames:
        fail("PMM usable plus reclaimed frame counts do not equal total frames")

    reservation_records = number(reservation, "records")
    if number(reclaim, "reservation_records") != reservation_records:
        fail("reclaim audit and reservation ledger record counts differ")
    if number(pmm, "reservation_records") != reservation_records:
        fail("PMM and reservation ledger record counts differ")
    owner_record_total = sum(
        number(reservation, field)
        for field in (
            "kernel_owned_records",
            "bootloader_owned_records",
            "firmware_owned_records",
            "device_owned_records",
            "unknown_owned_records",
        )
    )
    if owner_record_total != reservation_records:
        fail("reservation owner categories do not sum to the ledger record count")
    raw_reclaimable_bytes = memory_map["allocatable_source"]["bootloader_reclaimable_raw_bytes"]
    if number(reclaim, "raw_bytes") != raw_reclaimable_bytes:
        fail("reclaim report bytes differ from raw bootloader-reclaimable map bytes")
    if number(reclaim, "regions") != memory_map["categories"]["BOOTLOADER_RECLAIMABLE"]["regions"]:
        fail("reclaim report region count differs from the normalized map")
    if number(boot_line, "memory_regions") != memory_map["entry_count"]:
        fail("BootInfo snapshot and normalized memory-map entry counts differ")
    if number(reclaim, "direct_map_regions") != number(direct_map, "hhdm_regions"):
        fail("reclaim and HHDM audits disagree on direct-map region count")

    active_table_frames = number(page_tables, "active_page_table_frames")
    if number(reclaim, "active_page_table_frames") != active_table_frames:
        fail("reclaim and active page-table inventories disagree")
    table_bootloader_frames = number(page_tables, "bootloader_reclaimable")
    table_other_protected_frames = number(page_tables, "other_protected")
    if active_table_frames != table_bootloader_frames + table_other_protected_frames:
        fail("active page-table ownership categories do not sum to the active frame count")

    hhdm_audited_bytes = number(direct_map, "bytes_audited")
    pmm_total_bytes = pmm_total_frames * frame_size
    pmm_reserved_bytes = pmm_reserved_frames * frame_size
    aligned_allocatable_bytes = (map_usable_frames + map_reclaimable_frames) * frame_size
    if pmm_total_bytes + pmm_reserved_bytes != aligned_allocatable_bytes:
        fail("PMM frame bytes plus reservation exclusions do not reconcile with aligned allocatable ranges")
    expected_hhdm_bytes = memory_map["allocatable_source"]["combined_raw_bytes"]
    if hhdm_audited_bytes != expected_hhdm_bytes:
        fail("HHDM audited bytes do not equal the usable plus bootloader-reclaimable map ranges")
    if number(hhdm_audit, "bytes") != hhdm_audited_bytes:
        fail("HHDM summary and detailed audit byte totals differ")
    if number(hhdm_audit, "regions") != number(direct_map, "hhdm_regions"):
        fail("HHDM summary and detailed audit region counts differ")
    if hhdm_audited_bytes < aligned_allocatable_bytes:
        fail("HHDM byte coverage is smaller than the aligned allocatable frame ranges")
    alignment_excluded_bytes = hhdm_audited_bytes - aligned_allocatable_bytes

    plan_zones = number(buddy_plan, "zones")
    plan_frames = number(buddy_plan, "frames")
    metadata_zones = number(buddy_metadata, "zones")
    metadata_frames = number(buddy_metadata, "frames")
    if plan_zones != metadata_zones or plan_frames != metadata_frames:
        fail("Buddy metadata and zone-plan inventories disagree")
    if plan_frames != pmm_total_frames:
        fail("Buddy planned frames do not equal the PMM inventory")
    if number(buddy_metadata, "free_block_slots") != pmm_total_frames:
        fail("Buddy free-block slot requirement does not cover every PMM frame")
    if number(batch, "free_block_slots") != number(buddy_metadata, "free_block_slots"):
        fail("Buddy batch and metadata free-block slot requirements differ")
    if number(batch, "bitmap_words") != number(buddy_metadata, "bitmap_words"):
        fail("Buddy batch and metadata bitmap requirements differ")

    if number(batch, "zones") != plan_zones or number(batch, "frames") != plan_frames:
        fail("Buddy batch preflight does not match the source-derived plan")
    if number(batch, "prepared") != plan_zones or number(batch, "audited") != plan_zones:
        fail("Buddy prepared/audited zone counts are incomplete")
    if number(batch, "prepared_required_bytes") != (
        number(batch, "prepared_slot_bytes") * number(batch, "prepared")
    ):
        fail("prepared descriptor byte requirement does not match its slot count")
    if number(batch, "committed_required_bytes") != (
        number(batch, "committed_slot_bytes") * number(batch, "audited")
    ):
        fail("committed descriptor byte requirement does not match its slot count")

    capacities = load_workspace_capacities(workspace_registry_path)
    metadata_components = (
        number(buddy_metadata, "free_block_slots")
        * capacities["buddy-free-blocks"]["element_size_bytes"]
        + number(buddy_metadata, "bitmap_words")
        * capacities["buddy-bitmap"]["element_size_bytes"]
        + plan_zones * capacities["buddy-zone-plans"]["element_size_bytes"]
        + number(buddy_metadata, "claim_words")
        * capacities["buddy-zone-claims"]["element_size_bytes"]
    )
    if metadata_components != number(buddy_metadata, "raw_bytes"):
        fail("Buddy raw metadata bytes do not reconcile with the registered element sizes")
    if number(batch, "prepared_capacity_bytes") != capacities["buddy-prepared-descriptors"]["capacity_bytes"]:
        fail("prepared descriptor capacity differs from the static workspace registry")
    if number(batch, "committed_capacity_bytes") != capacities["buddy-committed-descriptors"]["capacity_bytes"]:
        fail("committed descriptor capacity differs from the static workspace registry")
    if number(pmm, "free_storage_capacity") != capacities["pmm-free"]["capacity_units"]:
        fail("PMM free-storage capacity differs from the static workspace registry")

    late_frames = number(late, "frames")
    late_issued = number(late, "issued")
    late_reusable = number(late, "reusable")
    late_allocated = number(late, "allocated")
    if late_frames != pmm_total_frames or late_issued > late_frames:
        fail("late PMM snapshot differs from the initial PMM frame inventory")
    if late_issued != late_allocated + late_reusable + retained_table_frames:
        fail("late PMM issued-frame accounting is inconsistent")
    if number(late, "consistent") != 1 or number(late, "quiescent") != 1:
        fail("late PMM snapshot is not marked consistent and quiescent")
    if late_allocated != 0 or number(late, "claims_clear") != 1:
        fail("late PMM snapshot retains allocated frames or Buddy claims")
    if number(late, "interrupts_disabled") != 1:
        fail("late PMM quiescence was not captured with interrupts disabled")
    if late_reusable > number(pmm, "free_storage_capacity"):
        fail("late PMM reusable-frame count exceeds the free-storage capacity")
    never_issued = late_frames - late_issued

    committed_zones: list[dict[str, int]] = []
    zone_pattern = re.compile(
        r"^\[BUDDY-COMMITTED-ZONE\] index=(\d+) base=(0x[0-9a-fA-F]+) "
        r"free=(\d+) allocated=(\d+) class=(\d+)$"
    )
    for line in lines:
        match = zone_pattern.match(line)
        if match:
            committed_zones.append(
                {
                    "index": int(match.group(1)),
                    "base": int(match.group(2), 16),
                    "free_frames": int(match.group(3)),
                    "allocated_frames": int(match.group(4)),
                    "class": int(match.group(5)),
                }
            )
    if len(committed_zones) != plan_zones:
        fail(f"Buddy committed-zone count mismatch: expected {plan_zones}, found {len(committed_zones)}")
    if [zone["index"] for zone in committed_zones] != list(range(plan_zones)):
        fail("Buddy committed-zone indexes are not contiguous")
    if len({zone["base"] for zone in committed_zones}) != len(committed_zones):
        fail("Buddy committed-zone inventory contains duplicate physical bases")
    previous_zone_end = 0
    for zone in committed_zones:
        zone_frames = zone["free_frames"] + zone["allocated_frames"]
        if zone_frames <= 0 or zone["base"] % frame_size != 0:
            fail("Buddy committed-zone range is empty or unaligned")
        zone_end = zone["base"] + zone_frames * frame_size
        if zone_end > (1 << 64) or zone["base"] < previous_zone_end:
            fail("Buddy committed-zone physical ranges overlap or overflow")
        previous_zone_end = zone_end
    buddy_free_frames = sum(zone["free_frames"] for zone in committed_zones)
    buddy_allocated_frames = sum(zone["allocated_frames"] for zone in committed_zones)
    if buddy_free_frames + buddy_allocated_frames != plan_frames:
        fail("Buddy committed-zone frame totals do not match the source-derived plan")
    if buddy_allocated_frames != retained_table_frames:
        fail("Buddy committed-zone allocated frames are not exactly the retained live table frames")
    if number(commit, "committed") != 1 or number(commit, "frames") != plan_frames:
        fail("Buddy ownership commit marker is incomplete or inconsistent")
    if number(commit, "zones") != plan_zones or number(commit, "claims") != plan_zones:
        fail("Buddy ownership commit zone/claim count differs from the plan")
    if commit.get("pmm_restoration") != "forbidden":
        fail("Buddy ownership commit does not preserve the one-way handoff boundary")
    if number(critical_retained, "capacity") != capacities["critical-table-frame-tokens"]["capacity_units"]:
        fail("critical table token retention capacity differs from the static workspace registry")
    if number(critical_retained, "used") != number(paging_tables, "table_frames_used"):
        fail("candidate page-table token usage differs between diagnostics")
    if number(critical_retained, "capacity") != number(paging_tables, "table_frames_capacity"):
        fail("candidate page-table capacity differs between diagnostics")
    if retained_table_frames != number(critical_retained, "used"):
        fail("retained table frames are not exactly the live candidate tables")
    if retained_table_frames + number(critical_retained, "returned") != number(critical_retained, "capacity"):
        fail("retained plus returned table frames do not close the workspace")
    if number(critical_retained, "root_active_production") != 1:
        fail("candidate root was not committed as the production root")
    if number(paging_summary, "critical_pages_mapped") != number(kimg_line, "total_pages"):
        fail("critical mapped-page count differs from the kernel image page inventory")
    if number(paging_summary, "critical_mappings_verified") != number(paging_plan, "total_critical_pages"):
        fail("critical mapping verification count differs from the planned inventory")
    if number(paging_plan, "kernel_image_pages") != number(kimg_line, "total_pages"):
        fail("critical mapping plan and kernel image page count differ")

    observations = [
        workspace_observation(
            capacities, "memory-reservations", reservation_records, "records",
            interpretation="reservation records present at the boot audit; record-byte sums may overlap",
        ),
        workspace_observation(
            capacities, "active-page-table-frames", active_table_frames, "frames",
            interpretation="active hardware page-table frames; detached candidate tables are separate",
        ),
        workspace_observation(
            capacities, "buddy-zone-plans", plan_zones, "zones",
            interpretation="source-derived zones required by the current PMM map",
        ),
        workspace_observation(
            capacities, "buddy-free-blocks", number(buddy_metadata, "free_block_slots"), "slots",
            interpretation="required slots for the complete PMM frame inventory, not occupied slots",
        ),
        workspace_observation(
            capacities, "buddy-bitmap", number(buddy_metadata, "bitmap_words"), "words",
            interpretation="bitmap words required by the current source-derived plan",
        ),
        workspace_observation(
            capacities, "buddy-zone-claims", number(buddy_metadata, "claim_words"), "words",
            interpretation="atomic zone-claim words required by the current plan",
        ),
        workspace_observation(
            capacities, "buddy-prepared-descriptors", number(batch, "prepared_required_bytes"), "bytes",
            byte_based=True,
            interpretation="preflight byte requirement, not a peak live occupancy counter",
        ),
        workspace_observation(
            capacities, "buddy-committed-descriptors", number(batch, "committed_required_bytes"), "bytes",
            byte_based=True,
            interpretation="preflight byte requirement, not a peak live occupancy counter",
        ),
        workspace_observation(
            capacities, "pmm-free", late_reusable, "entries",
            interpretation="reusable entries in the quiescent PMM snapshot, not historical peak occupancy",
        ),
        workspace_observation(
            capacities, "critical-table-frame-tokens", number(critical_retained, "used"), "slots",
            interpretation="candidate page-table token slots live at GATE-01 retention",
        ),
    ]

    if alias is not None:
        observations.append(
            workspace_observation(
                capacities, "buddy-alias-inventory", number(alias, "entries"), "entries",
                interpretation="physical-alias audit records when the QEMU validation feature is enabled",
            )
        )
    observations.extend(
        [
            workspace_observation(
                capacities, "critical-mapping-workspace",
                number(paging_summary, "critical_mappings_verified"), "records",
                interpretation="critical mapping descriptors verified by detached-address-space preflight",
            ),
            workspace_observation(
                capacities, "critical-page-workspace",
                number(paging_summary, "critical_pages_mapped"), "pages",
                interpretation="unique critical pages mapped into the detached candidate root",
            ),
        ]
    )
    if descriptors is not None:
        gdt_bytes = number(descriptors, "GDTR.limit", hexadecimal=True) + 1
        idt_bytes = number(descriptors, "IDTR.limit", hexadecimal=True) + 1
        observations.extend(
            [
                workspace_observation(
                    capacities, "kernel-gdt", gdt_bytes, "bytes", byte_based=True,
                    interpretation="active GDT limit plus one; static capacity remains separately reserved",
                ),
                workspace_observation(
                    capacities, "kernel-idt", idt_bytes, "bytes", byte_based=True,
                    interpretation="active IDT limit plus one; architectural vector table remains complete",
                ),
            ]
        )

    pmm_report = {
        "frame_size_bytes": frame_size,
        "total_frames": pmm_total_frames,
        "total_bytes": pmm_total_bytes,
        "usable_frames": pmm_usable_frames,
        "usable_bytes": pmm_usable_frames * frame_size,
        "reclaimed_bootloader_frames": pmm_reclaimed_frames,
        "reclaimed_bootloader_bytes": pmm_reclaimed_frames * frame_size,
        "bootloader_reserved_frames": pmm_bootloader_reserved_frames,
        "bootloader_reserved_bytes": pmm_bootloader_reserved_frames * frame_size,
        "reserved_frames_in_allocatable_ranges": pmm_reserved_frames,
        "reserved_bytes_in_allocatable_ranges": pmm_reserved_bytes,
        "alignment_excluded_bytes_from_allocatable_map_ranges": alignment_excluded_bytes,
        "free_storage_capacity_entries": number(pmm, "free_storage_capacity"),
        "reservation_records": reservation_records,
        "quiescent_snapshot": {
            "consistent": True,
            "quiescent": True,
            "frames": late_frames,
            "issued_frames_ever": late_issued,
            "allocated_frames": late_allocated,
            "retained_table_frames": retained_table_frames,
            "reusable_frames": late_reusable,
            "never_issued_frames": never_issued,
            "free_frames_at_snapshot": never_issued + late_reusable,
            "peak_concurrent_allocated_frames": None,
            "peak_concurrent_allocated_note": "not emitted by the current Kernel diagnostics",
        },
    }

    report = {
        "schema_version": SCHEMA_VERSION,
        "provenance": {
            "source_commit": str(provenance["source_commit"]),
            "ci_run_id": str(provenance["ci_run_id"]),
            "rust_toolchain": str(provenance["rust_toolchain"]),
            "target_triple": str(provenance["target_triple"]),
            "build_profile": str(provenance["build_profile"]),
            "qemu_guest_ram_mib": int(provenance["qemu_guest_ram_mib"]),
            "qemu_profile": profile,
            "source_log": "qemu-normal-serial.log",
        },
        "elf_context": {
            "file_size_bytes": int(footprint["image"]["file_size_bytes"]),
            "sha256": str(footprint["image"]["sha256"]),
            "pt_load_memory_union_bytes": int(
                footprint["program_headers"]["summary"]["pt_load_virtual_union_bytes"]
            ),
            "allocated_nobits_bytes": int(
                footprint["sections"]["summary"]["allocated_nobits_bytes"]
            ),
            "note": "ELF/load-image context only; do not add to memory-map or PMM totals.",
        },
        "memory_map": memory_map,
        "reservations": {
            "record_count": reservation_records,
            "claim_bytes_sum": number(reservation, "claim_bytes"),
            "claim_bytes_sum_is_unique": False,
            "owners": {
                "kernel_records": number(reservation, "kernel_owned_records"),
                "bootloader_records": number(reservation, "bootloader_owned_records"),
                "firmware_records": number(reservation, "firmware_owned_records"),
                "device_records": number(reservation, "device_owned_records"),
                "unknown_records": number(reservation, "unknown_owned_records"),
            },
            "note": "claim_bytes_sum adds records and may count same-owner overlaps more than once.",
        },
        "bootloader_reclaim": {
            "region_count": number(reclaim, "regions"),
            "raw_bytes": number(reclaim, "raw_bytes"),
            "active_page_table_frames": number(reclaim, "active_page_table_frames"),
            "bootloader_page_table_frames": number(reclaim, "bootloader_page_table_frames"),
            "descriptor_table_pages": number(reclaim, "descriptor_table_pages"),
            "task_state_segment_pages": number(reclaim, "task_state_segment_pages"),
            "direct_map_regions": number(reclaim, "direct_map_regions"),
            "reservation_records": number(reclaim, "reservation_records"),
        },
        "pmm": pmm_report,
        "page_tables": {
            "active_frames": active_table_frames,
            "active_bytes": active_table_frames * frame_size,
            "bootloader_reclaimable_frames": table_bootloader_frames,
            "other_protected_frames": table_other_protected_frames,
            "detached_candidate_frames_used": number(paging_tables, "table_frames_used"),
            "detached_candidate_frame_capacity": number(paging_tables, "table_frames_capacity"),
            "candidate_root_activated_production": True,
            "critical_table_workspace": {
                "capacity_slots": number(critical_retained, "capacity"),
                "used_slots_at_retention": number(critical_retained, "used"),
                "retained_slots": retained_table_frames,
                "returned_slots": number(critical_retained, "returned"),
                "root_active_production": number(critical_retained, "root_active_production") == 1,
            },
        },
        "direct_map": {
            "region_count": number(direct_map, "hhdm_regions"),
            "mapping_span_count": number(direct_map, "mapping_spans"),
            "audited_bytes": hhdm_audited_bytes,
            "audited_pages": number(hhdm_audit, "pages"),
            "note": "mapping coverage, not physical RAM consumption or allocator occupancy",
        },
        "buddy": {
            "zone_count": plan_zones,
            "frame_count": plan_frames,
            "max_order": number(buddy_plan, "max_order"),
            "largest_zone_frames": number(buddy_plan, "largest_zone_frames"),
            "metadata_requirement": {
                "raw_bytes": number(buddy_metadata, "raw_bytes"),
                "free_block_slots": number(buddy_metadata, "free_block_slots"),
                "bitmap_words": number(buddy_metadata, "bitmap_words"),
                "claim_words": number(buddy_metadata, "claim_words"),
                "prepared_descriptor_required_bytes": number(batch, "prepared_required_bytes"),
                "prepared_descriptor_capacity_bytes": number(batch, "prepared_capacity_bytes"),
                "committed_descriptor_required_bytes": number(batch, "committed_required_bytes"),
                "committed_descriptor_capacity_bytes": number(batch, "committed_capacity_bytes"),
            },
            "committed_snapshot": {
                "zone_records": len(committed_zones),
                "free_frames": buddy_free_frames,
                "allocated_frames": buddy_allocated_frames,
                "total_frames": buddy_free_frames + buddy_allocated_frames,
            },
        },
        "workspace_observations": observations,
        "other_boot_observations": {
            "boot_memory_map_entries": number(boot_line, "memory_regions"),
            "acpi_root_table_entries": number(acpi, "entries") if acpi else None,
            "acpi_root_table_capacity_entries": 256 if acpi else None,
            "kernel_image_pages": number(kimg_line, "total_pages"),
            "bootstrap_stack": {
                "capacity_bytes": number(stack, "stack_bytes"),
                "high_water_bytes": number(stack, "high_water_bytes"),
                "headroom_bytes": number(stack, "headroom_bytes"),
            } if stack else None,
        },
        "cross_checks": [
            {"name": "map usable bytes", "status": "PASS"},
            {"name": "map and PMM aligned frame reconciliation", "status": "PASS"},
            {"name": "bootloader reclaim range reconciliation", "status": "PASS"},
            {"name": "reservation record parity", "status": "PASS"},
            {"name": "page-table ownership category parity", "status": "PASS"},
            {"name": "HHDM coverage reconciliation", "status": "PASS"},
            {"name": "Buddy plan and PMM frame parity", "status": "PASS"},
            {"name": "Buddy descriptor preflight accounting", "status": "PASS"},
            {"name": "Buddy metadata element-size reconciliation", "status": "PASS"},
            {"name": "PMM late quiescence accounting", "status": "PASS"},
            {"name": "Buddy committed-zone accounting", "status": "PASS"},
            {"name": "static workspace capacity bounds", "status": "PASS"},
        ],
        "limitations": [
            "Memory-map category bytes describe disjoint address ranges, not installed physical RAM; RESERVED may include MMIO holes and device apertures.",
            "Reservation claim_bytes_sum is the sum of records and may double-count same-owner overlaps; it is not a unique reserved-RAM total.",
            "PMM total_frames is the allocatable frame inventory after reservation exclusions, not RAM currently consumed by the Kernel.",
            "The late PMM snapshot is quiescent before the one-way PMM-to-Buddy ownership transfer; Buddy committed-zone accounting is reported separately.",
            "Current diagnostics do not expose peak concurrent PMM allocation or Buddy metadata occupancy; these remain unavailable.",
            "Static workspace capacity, ELF PT_LOAD/NOBITS sizes, HHDM coverage and PMM frame inventory are separate views and must not be added together.",
            "The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support claim.",
            "The current Kernel has no sustained user workload; steady-state workload memory is unavailable.",
        ],
    }
    return report


def format_mib(value: int) -> str:
    return f"{value / (1024 * 1024):.3f} MiB"


def display_unit(value: int, unit: str) -> str:
    if value == 1:
        singular = {
            "records": "record",
            "frames": "frame",
            "zones": "zone",
            "slots": "slot",
            "words": "word",
            "entries": "entry",
            "pages": "page",
        }
        return singular.get(unit, unit)
    return unit


def render_markdown(report: dict[str, Any]) -> str:
    provenance = report["provenance"]
    memory_map = report["memory_map"]
    pmm = report["pmm"]
    buddy = report["buddy"]
    rows = [
        "# ZyrOS physical-memory accounting",
        "",
        f"- **Source commit:** `{provenance['source_commit']}`",
        f"- **CI run:** `{provenance['ci_run_id']}`",
        f"- **Toolchain:** `{provenance['rust_toolchain']}`",
        f"- **Profile:** `{provenance['build_profile']}` / QEMU `{provenance['qemu_profile']}`",
        f"- **Guest RAM:** {provenance['qemu_guest_ram_mib']} MiB (test configuration only)",
        "- **Status:** read-only accounting generated from existing normal-boot diagnostics",
        "",
        "## Memory-map categories",
        "",
        "| Category | Regions | Bytes | MiB |",
        "|---|---:|---:|---:|",
    ]
    for kind, values in memory_map["categories"].items():
        if values["regions"] or values["bytes"]:
            rows.append(
                f"| `{kind}` | {values['regions']} | {values['bytes']:,} | "
                f"{format_mib(values['bytes'])} |"
            )
    rows.extend(
        [
            "",
            "The described-address sum is not installed RAM: reserved ranges may include MMIO holes and device apertures.",
            "",
            "## Reservations and reclaim",
            "",
            f"- Reservation records: **{report['reservations']['record_count']:,}** "
            f"(Kernel {report['reservations']['owners']['kernel_records']:,}; "
            f"Bootloader {report['reservations']['owners']['bootloader_records']:,}; "
            f"Firmware {report['reservations']['owners']['firmware_records']:,}; "
            f"Device {report['reservations']['owners']['device_records']:,}; "
            f"Unknown {report['reservations']['owners']['unknown_records']:,}).",
            f"- Sum of reservation claim lengths: **{report['reservations']['claim_bytes_sum']:,} bytes "
            f"({format_mib(report['reservations']['claim_bytes_sum'])})**; this is not a unique-range union.",
            f"- Bootloader-reclaimable source: **{report['bootloader_reclaim']['region_count']} regions, "
            f"{report['bootloader_reclaim']['raw_bytes']:,} bytes ({format_mib(report['bootloader_reclaim']['raw_bytes'])})**.",
            "",
            "## PMM physical-frame inventory",
            "",
            "| Metric | Frames | Bytes | MiB |",
            "|---|---:|---:|---:|",
            f"| PMM allocatable inventory | {pmm['total_frames']:,} | {pmm['total_bytes']:,} | {format_mib(pmm['total_bytes'])} |",
            f"| Original usable source | {pmm['usable_frames']:,} | {pmm['usable_bytes']:,} | {format_mib(pmm['usable_bytes'])} |",
            f"| Reclaimed bootloader source | {pmm['reclaimed_bootloader_frames']:,} | {pmm['reclaimed_bootloader_bytes']:,} | {format_mib(pmm['reclaimed_bootloader_bytes'])} |",
            f"| Reserved within allocatable ranges | {pmm['reserved_frames_in_allocatable_ranges']:,} | {pmm['reserved_bytes_in_allocatable_ranges']:,} | {format_mib(pmm['reserved_bytes_in_allocatable_ranges'])} |",
            f"| Active page-table frames (subset of reservations) | {report['page_tables']['active_frames']:,} | {report['page_tables']['active_bytes']:,} | {format_mib(report['page_tables']['active_bytes'])} |",
            "",
            "### Quiescent PMM snapshot before ownership transfer",
            "",
            f"- Issued ever: **{pmm['quiescent_snapshot']['issued_frames_ever']:,}**",
            f"- Reusable: **{pmm['quiescent_snapshot']['reusable_frames']:,}**",
            f"- Never issued: **{pmm['quiescent_snapshot']['never_issued_frames']:,}**",
            f"- Allocated at snapshot: **{pmm['quiescent_snapshot']['allocated_frames']:,}**",
            f"- Free inventory at snapshot: **{pmm['quiescent_snapshot']['free_frames_at_snapshot']:,} frames**",
            "",
            "## HHDM and Buddy",
            "",
            f"- HHDM coverage audited: **{report['direct_map']['audited_bytes']:,} bytes ({format_mib(report['direct_map']['audited_bytes'])})**; this is mapping coverage, not consumed RAM.",
            f"- Active page-table frames: **{report['page_tables']['active_frames']}** ({report['page_tables']['active_bytes']:,} bytes).",
            f"- Buddy plan: **{buddy['zone_count']} zones**, **{buddy['frame_count']:,} frames**, max order **{buddy['max_order']}**.",
            f"- Buddy metadata requirement: **{buddy['metadata_requirement']['raw_bytes']:,} bytes ({format_mib(buddy['metadata_requirement']['raw_bytes'])})**.",
            f"- Buddy committed snapshot: **{buddy['committed_snapshot']['free_frames']:,} free**, **{buddy['committed_snapshot']['allocated_frames']:,} allocated**.",
            "",
            "## Boot and image context",
            "",
            f"- BootInfo memory-map entries: **{report['other_boot_observations']['boot_memory_map_entries']}**.",
            f"- ACPI root-table entries: **{report['other_boot_observations']['acpi_root_table_entries']}** "
            f"(bounded capacity {report['other_boot_observations']['acpi_root_table_capacity_entries']}).",
            f"- Kernel image pages: **{report['other_boot_observations']['kernel_image_pages']}**.",
            f"- ELF file size: **{report['elf_context']['file_size_bytes']:,} bytes**; "
            f"PT_LOAD memory union: **{report['elf_context']['pt_load_memory_union_bytes']:,} bytes**; "
            f"allocated NOBITS: **{report['elf_context']['allocated_nobits_bytes']:,} bytes**.",
            f"- Bootstrap stack high-water: **{report['other_boot_observations']['bootstrap_stack']['high_water_bytes']:,} / "
            f"{report['other_boot_observations']['bootstrap_stack']['capacity_bytes']:,} bytes**; "
            f"headroom {report['other_boot_observations']['bootstrap_stack']['headroom_bytes']:,} bytes in this profile.",
            "- ELF sizes, stack capacity and physical-frame totals are separate views; do not add them together.",
            "",
            "## Runtime workspace observations",
            "",
            "| Workspace | Observed requirement/state | Capacity | Headroom | Utilization | Interpretation |",
            "|---|---:|---:|---:|---:|---|",
        ]
    )
    for observation in report["workspace_observations"]:
        rows.append(
            f"| `{observation['workspace_id']}` | {observation['observed']:,} {display_unit(observation['observed'], observation['unit'])} | "
            f"{observation['capacity']:,} {display_unit(observation['capacity'], observation['unit'])} | {observation['headroom']:,} | "
            f"{observation['utilization_percent']:.2f}% | {observation['interpretation']} |"
        )
    rows.extend(
        [
            "",
            "The interpretation column in the JSON report distinguishes source-derived requirements from current counts; neither is automatically a peak occupancy measurement.",
            "",
            "## Accounting checks",
            "",
        ]
    )
    rows.extend(f"- [x] {item['name']}" for item in report["cross_checks"])
    rows.extend(
        [
            "",
            "## Limitations",
            "",
        ]
    )
    rows.extend(f"- {item}" for item in report["limitations"])
    rows.append("")
    return "\n".join(rows)


def write_report(report: dict[str, Any], output_dir: Path) -> None:
    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / "physical-memory-accounting.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    (output_dir / "physical-memory-accounting.md").write_text(
        render_markdown(report),
        encoding="utf-8",
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial-log", type=Path, required=True)
    parser.add_argument("--footprint-json", type=Path, required=True)
    parser.add_argument("--workspace-registry", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--profile", default="normal")
    args = parser.parse_args()
    try:
        serial_text = args.serial_log.read_text(encoding="utf-8", errors="replace")
        footprint = json.loads(args.footprint_json.read_text(encoding="utf-8"))
        report = collect_accounting(
            serial_text,
            footprint,
            args.workspace_registry,
            profile=args.profile,
        )
        write_report(report, args.output_dir)
    except (
        OSError,
        json.JSONDecodeError,
        PhysicalMemoryAccountingError,
        KeyError,
        TypeError,
        ValueError,
    ) as error:
        print(f"physical-memory accounting failed: {error}", file=sys.stderr)
        return 1

    print(f"[ OK ] Physical-memory accounting written to {args.output_dir}")
    print(
        f"[ OK ] PMM frames: {report['pmm']['total_frames']:,}; "
        f"Buddy zones: {report['buddy']['zone_count']}; "
        f"workspace observations: {len(report['workspace_observations'])}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
