#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Validate and aggregate PMM/Buddy runtime high-water records from QEMU logs.

The kernel-side counters are compiled only with the explicit
qemu-runtime-memory-telemetry feature. This collector treats them as
operation-boundary allocator observations, not as total machine RAM usage.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
from typing import Any

SCHEMA_VERSION = 1
EXPECTED_PROFILES = (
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
CAPACITY_FALLBACK_PROFILES = frozenset(
    {
        "buddy-capacity-free-blocks",
        "buddy-capacity-bitmap",
        "buddy-capacity-prepared-descriptors",
        "buddy-capacity-committed-descriptors",
    }
)
REQUIRED_PROVENANCE = (
    "source_commit",
    "ci_run_id",
    "rust_toolchain",
    "target_triple",
    "build_profile",
    "qemu_guest_ram_mib",
)


class RuntimeAllocatorTelemetryError(RuntimeError):
    """Raised when QEMU allocator telemetry is missing or inconsistent."""


def fail(message: str) -> None:
    raise RuntimeAllocatorTelemetryError(message)


def parse_profile_spec(value: str) -> tuple[str, Path]:
    if "=" not in value:
        fail(f"profile must use NAME=PATH syntax: {value!r}")
    name, raw_path = value.split("=", 1)
    if not name or not raw_path:
        fail(f"profile must use non-empty NAME=PATH values: {value!r}")
    return name, Path(raw_path)


def parse_fields(line: str) -> dict[str, str]:
    fields: dict[str, str] = {}
    for token in line.split()[1:]:
        key, separator, value = token.partition("=")
        if separator and key:
            fields[key] = value
    return fields


def parse_int(fields: dict[str, str], key: str, context: str) -> int:
    raw = fields.get(key)
    if raw is None:
        fail(f"{context} is missing {key}")
    try:
        value = int(raw, 0)
    except ValueError:
        fail(f"{context} has invalid integer {key}={raw!r}")
    if value < 0:
        fail(f"{context} has negative value {key}={raw!r}")
    return value


def load_provenance(path: Path) -> dict[str, Any]:
    try:
        footprint = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeAllocatorTelemetryError(
            f"could not read ELF footprint JSON: {error}"
        ) from error
    if not isinstance(footprint, dict):
        fail("ELF footprint artifact root must be a JSON object")
    provenance = footprint.get("provenance")
    if not isinstance(provenance, dict):
        fail("ELF footprint artifact has no provenance block")
    missing = [key for key in REQUIRED_PROVENANCE if key not in provenance]
    if missing:
        fail(f"ELF footprint provenance is missing: {', '.join(missing)}")
    for key in REQUIRED_PROVENANCE:
        if key != "qemu_guest_ram_mib" and not str(provenance[key]).strip():
            fail(f"ELF footprint provenance field {key!r} is empty")
    try:
        guest_ram = int(provenance["qemu_guest_ram_mib"])
    except (TypeError, ValueError) as error:
        raise RuntimeAllocatorTelemetryError(
            "ELF footprint qemu_guest_ram_mib is not an integer"
        ) from error
    if guest_ram <= 0:
        fail("ELF footprint qemu_guest_ram_mib must be positive")
    return {
        "source_commit": str(provenance["source_commit"]),
        "ci_run_id": str(provenance["ci_run_id"]),
        "rust_toolchain": str(provenance["rust_toolchain"]),
        "target_triple": str(provenance["target_triple"]),
        "build_profile": str(provenance["build_profile"]),
        "qemu_guest_ram_mib": guest_ram,
        "collection_method": "feature-gated allocator operation-boundary high-water counters",
        "telemetry_feature": "qemu-runtime-memory-telemetry",
    }


def parse_profile_log(name: str, path: Path) -> dict[str, Any]:
    if not path.is_file():
        fail(f"QEMU profile {name!r} log does not exist: {path}")
    try:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError as error:
        raise RuntimeAllocatorTelemetryError(
            f"could not read QEMU profile {name!r}: {error}"
        ) from error

    pmm_records: dict[str, list[dict[str, str]]] = {}
    buddy_summaries: dict[str, dict[str, str]] = {}
    buddy_zones: dict[str, list[dict[str, str]]] = {}
    retained_records: list[dict[str, str]] = []
    for line in lines:
        if line.startswith("[BUDDY-RETAINED-TABLES] "):
            retained_records.append(parse_fields(line))
            continue
        if not line.startswith("[ALLOCATOR-TELEMETRY] "):
            continue
        fields = parse_fields(line)
        backend = fields.get("backend")
        scope = fields.get("scope")
        if backend == "pmm" and scope:
            pmm_records.setdefault(scope, []).append(fields)
        elif backend == "buddy" and scope:
            if "zone" in fields:
                buddy_zones.setdefault(scope, []).append(fields)
            elif "zones" in fields:
                if scope in buddy_summaries:
                    fail(f"QEMU profile {name!r} has duplicate Buddy summary for scope {scope!r}")
                buddy_summaries[scope] = fields

    required_pmm_scopes = {"boot_domain"}
    if name != "normal":
        required_pmm_scopes.add("buddy_page_table_validation")
    missing_pmm_scopes = required_pmm_scopes.difference(pmm_records)
    if missing_pmm_scopes:
        fail(
            f"QEMU profile {name!r} is missing PMM owner scopes: "
            f"{sorted(missing_pmm_scopes)}"
        )

    pmm_scopes: dict[str, dict[str, int]] = {}
    for scope, records in pmm_records.items():
        context = f"QEMU profile {name!r} PMM scope {scope!r}"
        monotonic_metrics = (
            "peak_allocated_frames",
            "peak_reusable_slots",
            "peak_instance_issued_frames",
            "allocations",
            "releases",
        )
        for snapshot in records:
            if parse_int(snapshot, "valid", context) != 1:
                fail(f"{context} contains a PMM snapshot marked invalid")
        for previous, current in zip(records, records[1:]):
            for metric in monotonic_metrics:
                if parse_int(current, metric, context) < parse_int(previous, metric, context):
                    fail(f"{context} {metric} regressed across repeated snapshots")
        pmm = records[-1]
        for key in (
            "current_allocated_frames",
            "peak_allocated_frames",
            "peak_reusable_slots",
            "peak_instance_issued_frames",
            "allocations",
            "releases",
            "valid",
        ):
            parse_int(pmm, key, context)
        if pmm["valid"] != "1":
            fail(f"{context} telemetry is marked invalid")
        pmm_current = parse_int(pmm, "current_allocated_frames", context)
        pmm_peak = parse_int(pmm, "peak_allocated_frames", context)
        pmm_issued_peak = parse_int(pmm, "peak_instance_issued_frames", context)
        pmm_allocations = parse_int(pmm, "allocations", context)
        pmm_releases = parse_int(pmm, "releases", context)
        if scope == "boot_domain" and pmm_peak <= 0:
            fail(f"{context} boot-domain peak allocation is unexpectedly zero")
        if pmm_peak == 0:
            if pmm_issued_peak != 0 or pmm_allocations != 0 or pmm_releases != 0:
                fail(f"{context} zero-allocation snapshot has non-zero PMM activity")
        elif pmm_issued_peak == 0 or pmm_peak > pmm_issued_peak:
            fail(f"{context} allocated-frame peak exceeds issued-frame high-water")
        if pmm_current > pmm_peak:
            fail(f"{context} current allocation exceeds its high-water")
        if pmm_allocations < pmm_releases or pmm_allocations - pmm_releases != pmm_current:
            fail(f"{context} allocation/release event balance is inconsistent")
        if scope == "boot_domain" and name == "cr3-rollback" and pmm_current == 0:
            fail("CR3 rollback profile must retain the candidate PMM frames")
        if not (scope == "boot_domain" and name == "cr3-rollback") and pmm_current != 0:
            fail(f"{context} did not finish with PMM token quiescence")
        pmm_scopes[scope] = {
            "current_allocated_frames": pmm_current,
            "peak_allocated_frames": pmm_peak,
            "peak_reusable_slots": parse_int(pmm, "peak_reusable_slots", context),
            "peak_instance_issued_frames": pmm_issued_peak,
            "allocations": pmm_allocations,
            "releases": pmm_releases,
        }

    if name == "normal":
        required_buddy_scopes = {"boot_manager"}
    elif name in CAPACITY_FALLBACK_PROFILES or name == "cr3-rollback":
        # CR3 rollback deliberately retains the candidate PMM frames and exits
        # before the normal PMM-to-Buddy ownership commit. Its only Buddy
        # manager is the isolated page-table validation experiment.
        required_buddy_scopes = {"page_table_validation"}
    else:
        required_buddy_scopes = {"boot_manager", "page_table_validation"}
    missing_buddy_scopes = required_buddy_scopes.difference(buddy_summaries)
    if missing_buddy_scopes:
        fail(
            f"QEMU profile {name!r} is missing Buddy manager scopes: "
            f"{sorted(missing_buddy_scopes)}"
        )
    # GATE-01: the committed boot manager permanently holds exactly the
    # retained live candidate table frames as order-0 allocations; every
    # other Buddy scope must still finish quiescent. The retained record
    # exists exactly when the boot manager committed (not in the CR3
    # rollback or Buddy capacity-fallback profiles).
    if len(retained_records) > 1:
        fail(f"QEMU profile {name!r} has duplicate retained-table records")
    retained_frames = None
    if retained_records:
        retained_context = f"QEMU profile {name!r} retained tables"
        if parse_int(retained_records[0], "reserve_exact", retained_context) != 1:
            fail(f"{retained_context} reserve is not exact")
        retained_frames = parse_int(retained_records[0], "retained", retained_context)
        if retained_frames <= 0:
            fail(f"{retained_context} retained count is not positive")
    if ("boot_manager" in buddy_summaries) != (retained_frames is not None):
        fail(
            f"QEMU profile {name!r} retained-table record does not match "
            "Buddy boot-manager commit state"
        )
    orphan_buddy_zone_scopes = set(buddy_zones).difference(buddy_summaries)
    if orphan_buddy_zone_scopes:
        fail(
            f"QEMU profile {name!r} has Buddy zone records without manager summaries: "
            f"{sorted(orphan_buddy_zone_scopes)}"
        )
    buddy_scopes: dict[str, Any] = {}
    for scope, summary in buddy_summaries.items():
        context = f"QEMU profile {name!r} Buddy scope {scope!r}"
        expected_zones = parse_int(summary, "zones", context)
        actual_zones = buddy_zones.get(scope, [])
        if expected_zones <= 0 or len(actual_zones) != expected_zones:
            fail(
                f"{context} expected {expected_zones} zone records, got {len(actual_zones)}"
            )
        required_summary = (
            "total_frames",
            "current_allocated_frames",
            "current_allocated_blocks",
            "current_free_block_slots",
            "peak_allocated_frames",
            "peak_allocated_blocks",
            "peak_free_block_slots",
            "allocations",
            "releases",
            "valid",
        )
        for key in required_summary:
            parse_int(summary, key, context)
        if summary["valid"] != "1":
            fail(f"{context} aggregate telemetry is marked invalid")
        if parse_int(summary, "total_frames", context) <= 0:
            fail(f"{context} has no aggregate frames")
        expected_current = retained_frames if scope == "boot_manager" else 0
        if parse_int(summary, "current_allocated_frames", context) != expected_current:
            fail(f"{context} current allocated frames are not exactly the retained baseline")
        if parse_int(summary, "current_allocated_blocks", context) != expected_current:
            fail(f"{context} current allocated blocks are not exactly the retained baseline")
        if (parse_int(summary, "allocations", context)
                - parse_int(summary, "releases", context)) != expected_current:
            fail(f"{context} allocation/release event balance is inconsistent")

        zones: list[dict[str, Any]] = []
        for zone in actual_zones:
            zone_context = f"{context} zone {zone.get('zone', '?')}"
            for key in (
                "zone",
                "base",
                "total_frames",
                "current_allocated_frames",
                "current_allocated_blocks",
                "current_free_block_slots",
                "peak_allocated_frames",
                "peak_allocated_blocks",
                "peak_free_block_slots",
                "allocations",
                "releases",
                "valid",
            ):
                parse_int(zone, key, zone_context)
            if zone["valid"] != "1":
                fail(f"{zone_context} telemetry is marked invalid")
            if parse_int(zone, "base", zone_context) == 0:
                fail(f"{zone_context} has a null base address")
            zone_total_frames = parse_int(zone, "total_frames", zone_context)
            if zone_total_frames <= 0:
                fail(f"{zone_context} has no frames")
            if parse_int(zone, "peak_allocated_frames", zone_context) > zone_total_frames:
                fail(f"{zone_context} allocated-frame peak exceeds its frame inventory")
            if parse_int(zone, "peak_allocated_blocks", zone_context) > zone_total_frames:
                fail(f"{zone_context} allocated-block peak exceeds its frame inventory")
            if parse_int(zone, "peak_free_block_slots", zone_context) > zone_total_frames:
                fail(f"{zone_context} free-block metadata peak exceeds its frame inventory")
            if parse_int(zone, "current_free_block_slots", zone_context) > parse_int(
                zone, "peak_free_block_slots", zone_context
            ):
                fail(f"{zone_context} current metadata occupancy exceeds its high-water")
            zone_current_frames = parse_int(
                zone, "current_allocated_frames", zone_context)
            zone_current_blocks = parse_int(
                zone, "current_allocated_blocks", zone_context)
            if scope != "boot_manager" and (zone_current_frames or zone_current_blocks):
                fail(f"{zone_context} finished with live allocated frames")
            if zone_current_frames != zone_current_blocks:
                fail(f"{zone_context} retained allocations are not order-0 blocks")
            if (parse_int(zone, "allocations", zone_context)
                    - parse_int(zone, "releases", zone_context)) != zone_current_blocks:
                fail(f"{zone_context} allocation/release event balance is inconsistent")
            zones.append(
                {
                    key: parse_int(zone, key, zone_context)
                    for key in (
                        "zone",
                        "base",
                        "total_frames",
                        "current_allocated_frames",
                        "current_allocated_blocks",
                        "current_free_block_slots",
                        "peak_allocated_frames",
                        "peak_allocated_blocks",
                        "peak_free_block_slots",
                        "allocations",
                        "releases",
                    )
                }
            )

        summary_record = {
            key: parse_int(summary, key, context)
            for key in required_summary
            if key != "valid"
        }
        if summary_record["total_frames"] != sum(zone["total_frames"] for zone in zones):
            fail(f"{context} aggregate frame inventory does not match its zones")
        for aggregate_key, zone_key in (
            ("current_allocated_frames", "current_allocated_frames"),
            ("current_allocated_blocks", "current_allocated_blocks"),
            ("current_free_block_slots", "current_free_block_slots"),
            ("allocations", "allocations"),
            ("releases", "releases"),
        ):
            if summary_record[aggregate_key] != sum(zone[zone_key] for zone in zones):
                fail(f"{context} aggregate {aggregate_key} does not match its zones")
        zone_indices = sorted(zone["zone"] for zone in zones)
        if zone_indices != list(range(expected_zones)):
            fail(f"{context} zone indices are duplicated or incomplete")
        if summary_record["current_free_block_slots"] > summary_record["peak_free_block_slots"]:
            fail(f"{context} current free-block occupancy exceeds its high-water")
        if summary_record["peak_allocated_frames"] > summary_record["total_frames"]:
            fail(f"{context} aggregate allocation peak exceeds its frame inventory")
        if summary_record["peak_allocated_blocks"] > summary_record["total_frames"]:
            fail(f"{context} aggregate block peak exceeds its frame inventory")
        if summary_record["peak_free_block_slots"] > summary_record["total_frames"]:
            fail(f"{context} aggregate metadata peak exceeds its frame inventory")
        if summary_record["peak_allocated_frames"] < max(
            zone["peak_allocated_frames"] for zone in zones
        ):
            fail(f"{context} aggregate frame peak is below a per-zone peak")
        if summary_record["peak_allocated_blocks"] < max(
            zone["peak_allocated_blocks"] for zone in zones
        ):
            fail(f"{context} aggregate block peak is below a per-zone peak")
        if summary_record["peak_free_block_slots"] < max(
            zone["peak_free_block_slots"] for zone in zones
        ):
            fail(f"{context} aggregate metadata peak is below a per-zone peak")
        buddy_scopes[scope] = {"summary": summary_record, "zones": zones}

    return {
        "profile": name,
        "pmm": pmm_scopes,
        "buddy": buddy_scopes,
    }


def build_report(provenance: dict[str, Any], profiles: dict[str, dict[str, Any]]) -> dict[str, Any]:
    pmm_scope_peaks: dict[str, dict[str, int]] = {}
    for profile in profiles.values():
        for scope_name, pmm in profile["pmm"].items():
            current = pmm_scope_peaks.setdefault(
                scope_name,
                {
                    "peak_allocated_frames": 0,
                    "peak_reusable_slots": 0,
                    "peak_instance_issued_frames": 0,
                },
            )
            for metric in current:
                current[metric] = max(current[metric], pmm[metric])
    pmm_peak_allocated = max(
        item["peak_allocated_frames"] for item in pmm_scope_peaks.values()
    )
    pmm_peak_reusable = max(
        item["peak_reusable_slots"] for item in pmm_scope_peaks.values()
    )
    pmm_peak_issued = max(
        item["peak_instance_issued_frames"] for item in pmm_scope_peaks.values()
    )
    buddy_peak_frames = 0
    buddy_peak_blocks = 0
    buddy_peak_metadata = 0
    for profile in profiles.values():
        for scope in profile["buddy"].values():
            summary = scope["summary"]
            buddy_peak_frames = max(buddy_peak_frames, summary["peak_allocated_frames"])
            buddy_peak_blocks = max(buddy_peak_blocks, summary["peak_allocated_blocks"])
            buddy_peak_metadata = max(
                buddy_peak_metadata, summary["peak_free_block_slots"]
            )

    capacity_fallback_pmm = [
        profiles[name]["pmm"]["boot_domain"]
        for name in EXPECTED_PROFILES
        if name in CAPACITY_FALLBACK_PROFILES
    ]
    recovery = {
        "capacity_fallback_profiles": [
            name for name in EXPECTED_PROFILES if name in CAPACITY_FALLBACK_PROFILES
        ],
        "pmm_peak_allocated_frames": max(
            item["peak_allocated_frames"] for item in capacity_fallback_pmm
        ),
        "pmm_peak_reusable_slots": max(
            item["peak_reusable_slots"] for item in capacity_fallback_pmm
        ),
        "pmm_peak_instance_issued_frames": max(
            item["peak_instance_issued_frames"] for item in capacity_fallback_pmm
        ),
        "cr3_rollback_retained_frames": profiles["cr3-rollback"]["pmm"][
            "boot_domain"
        ]["current_allocated_frames"],
    }
    return {
        "schema_version": SCHEMA_VERSION,
        "provenance": provenance,
        "summary": {
            "profiles_validated": len(profiles),
            "pmm_peak_allocated_frames": pmm_peak_allocated,
            "pmm_peak_reusable_slots": pmm_peak_reusable,
            "pmm_peak_instance_issued_frames": pmm_peak_issued,
            "pmm_scopes": pmm_scope_peaks,
            "recovery": recovery,
            "buddy_peak_allocated_frames": buddy_peak_frames,
            "buddy_peak_allocated_blocks": buddy_peak_blocks,
            "buddy_peak_free_block_slots": buddy_peak_metadata,
        },
        "profiles": profiles,
        "interpretation_and_limits": [
            "PMM peak allocated frames are the maximum simultaneously live PMM frame tokens observed at successful allocation/release boundaries for the domain owner.",
            "PMM peak reusable slots are the maximum occupied entries in the bounded PMM reuse workspace; they are not live frame allocations.",
            "PMM peak instance issued frames is the largest issued-frame counter observed in any reconstructed PMM instance, not a sum across instances.",
            "Buddy peak allocated frames and blocks are sampled after successful manager allocation/release operations; aggregate manager peaks are tracked directly and are not sums of per-zone peaks.",
            "Buddy free-block slot peaks count occupied free-list metadata entries, not the total workspace capacity or bytes reserved by the workspace.",
            "Capacity-fallback PMM peaks are maxima across the four fallback profiles, not sums; CR3 retained frames are a final snapshot rather than a peak.",
            "The CR3 rollback profile exits before the normal PMM-to-Buddy ownership commit; it intentionally retains candidate PMM frames and emits only the isolated page-table-validation Buddy scope.",
            "Counters are compiled only in QEMU validation builds and are absent from the default production kernel image.",
            "The report does not measure static workspaces, kernel stacks, page tables, firmware reservations, DMA/device allocations, or total machine RAM consumption.",
            "The current validation is single-BSP boot-path telemetry; it is not a claim about future SMP, interrupt-concurrent, user-mode, or steady-state workload peaks.",
        ],
    }


def render_markdown(report: dict[str, Any]) -> str:
    provenance = report["provenance"]
    summary = report["summary"]
    lines = [
        "# ZyrOS runtime allocator high-water telemetry",
        "",
        f"- Source commit: `{provenance['source_commit']}`",
        f"- CI run: `{provenance['ci_run_id']}`",
        f"- Toolchain: `{provenance['rust_toolchain']}`",
        f"- Target: `{provenance['target_triple']}`",
        f"- Build profile: `{provenance['build_profile']}`",
        f"- QEMU guest RAM: `{provenance['qemu_guest_ram_mib']} MiB` (test configuration only)",
        f"- Profiles validated: `{summary['profiles_validated']}`",
        "",
        "## Cross-profile peaks",
        "",
        "| Metric | Maximum |",
        "|---|---:|",
        f"| PMM peak allocated frames | {summary['pmm_peak_allocated_frames']:,} |",
        f"| PMM peak reusable slots | {summary['pmm_peak_reusable_slots']:,} |",
        f"| PMM peak instance-issued frames | {summary['pmm_peak_instance_issued_frames']:,} |",
        f"| Buddy peak allocated frames | {summary['buddy_peak_allocated_frames']:,} |",
        f"| Buddy peak allocated blocks | {summary['buddy_peak_allocated_blocks']:,} |",
        f"| Buddy peak occupied free-block slots | {summary['buddy_peak_free_block_slots']:,} |",
        "",
        "## Rollback and capacity-fallback observations",
        "",
        "| Metric | Observed maximum / final value |",
        "|---|---:|",
        f"| PMM peak allocated frames across capacity-fallback profiles | {summary['recovery']['pmm_peak_allocated_frames']:,} |",
        f"| PMM peak reusable slots across capacity-fallback profiles | {summary['recovery']['pmm_peak_reusable_slots']:,} |",
        f"| PMM peak instance-issued frames across capacity-fallback profiles | {summary['recovery']['pmm_peak_instance_issued_frames']:,} |",
        f"| PMM frames retained at CR3 rollback final snapshot | {summary['recovery']['cr3_rollback_retained_frames']:,} |",
        "",
        "Capacity-fallback maxima are maxima across the four named profiles, not sums. CR3 retained frames are a final snapshot, not an additional peak.",
        "",
        "## Per-profile PMM telemetry",
        "",
        "| Profile | PMM scope | Current allocated frames | Peak allocated frames | Peak reusable slots | Peak instance-issued frames | Allocations | Releases |",
        "|---|---|---:|---:|---:|---:|---:|---:|",
    ]
    for name in EXPECTED_PROFILES:
        for scope_name, pmm in report["profiles"][name]["pmm"].items():
            lines.append(
                f"| {name} | {scope_name} | {pmm['current_allocated_frames']:,} | "
                f"{pmm['peak_allocated_frames']:,} | {pmm['peak_reusable_slots']:,} | "
                f"{pmm['peak_instance_issued_frames']:,} | {pmm['allocations']:,} | {pmm['releases']:,} |"
            )
    lines.extend(["", "## Per-profile Buddy manager telemetry", ""])
    for name in EXPECTED_PROFILES:
        lines.append(f"### {name}")
        lines.append("")
        lines.append(
            "| Scope | Zones | Peak allocated frames | Peak allocated blocks | Peak occupied free-block slots | Allocations | Releases |"
        )
        lines.append("|---|---:|---:|---:|---:|---:|---:|")
        for scope_name, scope in report["profiles"][name]["buddy"].items():
            item = scope["summary"]
            lines.append(
                f"| {scope_name} | {len(scope['zones'])} | {item['peak_allocated_frames']:,} | "
                f"{item['peak_allocated_blocks']:,} | {item['peak_free_block_slots']:,} | "
                f"{item['allocations']:,} | {item['releases']:,} |"
            )
        lines.append("")
    lines.extend(
        [
            "## Per-zone Buddy high-water telemetry",
            "",
            "| Profile | Scope | Zone | Total frames | Peak allocated frames | Peak allocated blocks | Peak occupied free-block slots | Allocations | Releases |",
            "|---|---|---:|---:|---:|---:|---:|---:|---:|",
        ]
    )
    for name in EXPECTED_PROFILES:
        for scope_name, scope in report["profiles"][name]["buddy"].items():
            for zone in scope["zones"]:
                lines.append(
                    f"| {name} | {scope_name} | {zone['zone']} | {zone['total_frames']:,} | "
                    f"{zone['peak_allocated_frames']:,} | {zone['peak_allocated_blocks']:,} | "
                    f"{zone['peak_free_block_slots']:,} | {zone['allocations']:,} | {zone['releases']:,} |"
                )
    lines.extend(["", "## Interpretation and limits", ""])
    lines.extend(f"- {item}" for item in report["interpretation_and_limits"])
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--footprint-json", required=True, type=Path)
    parser.add_argument("--profile", action="append", required=True, metavar="NAME=PATH")
    parser.add_argument("--output-dir", required=True, type=Path)
    args = parser.parse_args()

    provenance = load_provenance(args.footprint_json)
    profile_specs = [parse_profile_spec(value) for value in args.profile]
    names = [name for name, _ in profile_specs]
    if len(names) != len(set(names)):
        fail("duplicate QEMU profile names were supplied")
    missing = [name for name in EXPECTED_PROFILES if name not in names]
    unknown = [name for name in names if name not in EXPECTED_PROFILES]
    if missing or unknown:
        fail(f"profile set mismatch; missing={missing}, unknown={unknown}")

    profiles = {
        name: parse_profile_log(name, path)
        for name, path in profile_specs
    }
    report = build_report(provenance, profiles)
    args.output_dir.mkdir(parents=True, exist_ok=True)
    json_path = args.output_dir / "runtime-allocator-telemetry.json"
    markdown_path = args.output_dir / "runtime-allocator-telemetry.md"
    json_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    markdown_path.write_text(render_markdown(report), encoding="utf-8")
    print(f"Wrote {json_path}")
    print(f"Wrote {markdown_path}")
    validated_profiles = report["summary"]["profiles_validated"]
    print(
        f"Validated allocator peaks across {validated_profiles} QEMU profiles "
        f"(PMM={report['summary']['pmm_peak_allocated_frames']} frames, "
        f"Buddy={report['summary']['buddy_peak_allocated_frames']} frames)."
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except RuntimeAllocatorTelemetryError as error:
        raise SystemExit(f"runtime allocator telemetry: {error}") from error
