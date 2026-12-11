#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Aggregate validated Bootstrap Stack high-water telemetry across QEMU profiles.

The collector reuses check-stack-telemetry.py for the authoritative per-log
validation. It adds no Kernel runtime counters and does not infer allocator
peak occupancy from cumulative PMM issuance or quiescent snapshots.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import sys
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
STACK_TELEMETRY_SCRIPT = Path(__file__).with_name("check-stack-telemetry.py")
_STACK_SPEC = importlib.util.spec_from_file_location(
    "zyros_stack_telemetry_validator", STACK_TELEMETRY_SCRIPT
)
if _STACK_SPEC is None or _STACK_SPEC.loader is None:
    raise RuntimeError(f"could not load Stack telemetry validator: {STACK_TELEMETRY_SCRIPT}")
STACK_VALIDATOR = importlib.util.module_from_spec(_STACK_SPEC)
_STACK_SPEC.loader.exec_module(STACK_VALIDATOR)
REQUIRED_PROVENANCE = (
    "source_commit",
    "ci_run_id",
    "rust_toolchain",
    "target_triple",
    "build_profile",
    "qemu_guest_ram_mib",
)


class StackHighWaterReportError(RuntimeError):
    """Raised when profile telemetry or provenance is incomplete or inconsistent."""


def fail(message: str) -> None:
    raise StackHighWaterReportError(message)


def parse_profile_spec(value: str) -> tuple[str, Path]:
    if "=" not in value:
        fail(f"profile must use NAME=PATH syntax: {value!r}")
    name, raw_path = value.split("=", 1)
    if not name or not raw_path:
        fail(f"profile must use non-empty NAME=PATH values: {value!r}")
    return name, Path(raw_path)


def load_provenance(path: Path) -> dict[str, Any]:
    try:
        footprint = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise StackHighWaterReportError(f"could not read ELF footprint JSON: {error}") from error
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
        raise StackHighWaterReportError(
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
        "collection_method": "host-side aggregation of validated Bootstrap Stack watermark records",
        "telemetry_validator": "scripts/check-stack-telemetry.py",
    }


def parse_profile_log(name: str, path: Path) -> dict[str, Any]:
    if not path.is_file():
        fail(f"QEMU profile {name!r} log does not exist: {path}")
    try:
        serial_text = path.read_text(encoding="utf-8", errors="replace")
        records = STACK_VALIDATOR.parse_records(serial_text)
        STACK_VALIDATOR.validate_records(
            records,
            expected_stack_bytes=STACK_VALIDATOR.DEFAULT_STACK_BYTES,
            minimum_headroom_bytes=STACK_VALIDATOR.DEFAULT_MINIMUM_HEADROOM_BYTES,
            expected_canary_bytes=STACK_VALIDATOR.DEFAULT_CANARY_BYTES,
        )
    except (OSError, ValueError) as error:
        fail(f"QEMU profile {name!r} failed Stack telemetry validation: {error}")

    phases = [
        {
            "phase": phase,
            "stack_bytes": records[phase]["stack_bytes"],
            "high_water_bytes": records[phase]["high_water_bytes"],
            "headroom_bytes": records[phase]["headroom_bytes"],
            "canary_bytes": records[phase]["canary_bytes"],
        }
        for phase in STACK_VALIDATOR.PHASE_ORDER
        if phase in records
    ]
    if not phases:
        fail(f"QEMU profile {name!r} produced no Stack telemetry records")

    stack_sizes = {record["stack_bytes"] for record in phases}
    canary_sizes = {record["canary_bytes"] for record in phases}
    if len(stack_sizes) != 1 or len(canary_sizes) != 1:
        fail(f"QEMU profile {name!r} changes Stack geometry between checkpoints")

    peak = max(phases, key=lambda record: record["high_water_bytes"])
    minimum_headroom = min(phases, key=lambda record: record["headroom_bytes"])
    largest_increment = {"phase": phases[1]["phase"], "bytes": 0}
    for previous, current in zip(phases, phases[1:]):
        increment = current["high_water_bytes"] - previous["high_water_bytes"]
        if increment > largest_increment["bytes"]:
            largest_increment = {"phase": current["phase"], "bytes": increment}

    final = next((record for record in phases if record["phase"] == "final_runtime_ready"), None)
    if final is None:
        fail(f"QEMU profile {name!r} has no final_runtime_ready Stack checkpoint")

    return {
        "profile": name,
        "serial_log": path.as_posix(),
        "stack_capacity_bytes": next(iter(stack_sizes)),
        "canary_bytes": next(iter(canary_sizes)),
        "phase_count": len(phases),
        "peak_high_water_bytes": peak["high_water_bytes"],
        "peak_phase": peak["phase"],
        "minimum_headroom_bytes": minimum_headroom["headroom_bytes"],
        "minimum_headroom_phase": minimum_headroom["phase"],
        "largest_high_water_increment_bytes": largest_increment["bytes"],
        "largest_high_water_increment_phase": largest_increment["phase"],
        "final_high_water_bytes": final["high_water_bytes"],
        "final_headroom_bytes": final["headroom_bytes"],
        "phases": phases,
    }


def collect_report(
    profile_specs: list[tuple[str, Path]],
    footprint_path: Path,
) -> dict[str, Any]:
    names = [name for name, _ in profile_specs]
    duplicates = sorted({name for name in names if names.count(name) > 1})
    if duplicates:
        fail(f"duplicate QEMU profile(s): {', '.join(duplicates)}")
    unknown = [name for name in names if name not in EXPECTED_PROFILES]
    if unknown:
        fail(f"unknown QEMU profile(s): {', '.join(unknown)}")
    missing = [name for name in EXPECTED_PROFILES if name not in names]
    if missing:
        fail(f"missing QEMU profile(s): {', '.join(missing)}")

    provenance = load_provenance(footprint_path)
    profiles_by_name = {name: path for name, path in profile_specs}
    profiles = [
        parse_profile_log(name, profiles_by_name[name])
        for name in EXPECTED_PROFILES
    ]

    stack_capacities = {profile["stack_capacity_bytes"] for profile in profiles}
    canary_sizes = {profile["canary_bytes"] for profile in profiles}
    if len(stack_capacities) != 1:
        fail("Bootstrap Stack capacity differs between QEMU profiles")
    if len(canary_sizes) != 1:
        fail("Bootstrap Stack canary size differs between QEMU profiles")

    peak_profile = max(profiles, key=lambda profile: profile["peak_high_water_bytes"])
    headroom_profile = min(profiles, key=lambda profile: profile["minimum_headroom_bytes"])
    largest_increment_profile = max(
        profiles,
        key=lambda profile: profile["largest_high_water_increment_bytes"],
    )
    return {
        "schema_version": SCHEMA_VERSION,
        "provenance": provenance,
        "stack": {
            "name": "Bootstrap Stack",
            "capacity_bytes": next(iter(stack_capacities)),
            "canary_bytes": next(iter(canary_sizes)),
            "profile_count": len(profiles),
            "total_phase_observations": sum(profile["phase_count"] for profile in profiles),
            "peak_high_water_bytes": peak_profile["peak_high_water_bytes"],
            "peak_profile": peak_profile["profile"],
            "peak_phase": peak_profile["peak_phase"],
            "minimum_headroom_bytes": headroom_profile["minimum_headroom_bytes"],
            "minimum_headroom_profile": headroom_profile["profile"],
            "minimum_headroom_phase": headroom_profile["minimum_headroom_phase"],
            "largest_phase_increment_bytes": largest_increment_profile[
                "largest_high_water_increment_bytes"
            ],
            "largest_phase_increment_profile": largest_increment_profile["profile"],
            "largest_phase_increment_phase": largest_increment_profile[
                "largest_high_water_increment_phase"
            ],
        },
        "allocator_high_water": {
            "status": "unavailable",
            "peak_concurrent_pmm_frames": None,
            "peak_concurrent_buddy_allocations": None,
            "reason": "Current Kernel diagnostics do not expose bounded peak-concurrent allocator counters.",
            "issued_frames_are_peak": False,
        },
        "profiles": profiles,
        "limitations": [
            "Stack watermark values describe the Bootstrap Stack checkpoints emitted by the current Kernel; they are not a proof for future interrupt, SMP, thread or user-mode paths.",
            "The report does not measure separate IST1, per-CPU, thread or future user stacks unless those paths emit their own validated telemetry.",
            "Allocator peak-concurrent occupancy is unavailable; cumulative issued frames and quiescent snapshots are not substitutes.",
            "The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support claim.",
            "This is a host-side report and adds no Kernel runtime counter, allocation or serial output.",
        ],
    }


def format_kib(value: int) -> str:
    return f"{value / 1024:,.2f} KiB"


def render_markdown(report: dict[str, Any]) -> str:
    provenance = report["provenance"]
    stack = report["stack"]
    rows = [
        "# ZyrOS Bootstrap Stack high-water report",
        "",
        f"- **Source commit:** `{provenance['source_commit']}`",
        f"- **CI run:** `{provenance['ci_run_id']}`",
        f"- **Rust toolchain:** `{provenance['rust_toolchain']}`",
        f"- **Target:** `{provenance['target_triple']}`",
        f"- **Build profile:** `{provenance['build_profile']}`",
        f"- **QEMU guest RAM:** {provenance['qemu_guest_ram_mib']} MiB",
        f"- **Validated QEMU profiles:** {stack['profile_count']}",
        f"- **Stack capacity:** {format_kib(stack['capacity_bytes'])}",
        f"- **Canary:** {format_kib(stack['canary_bytes'])}",
        "",
        "## Cross-profile summary",
        "",
        "| Metric | Value | Profile / phase |",
        "|---|---:|---|",
        f"| Highest observed high-water | {format_kib(stack['peak_high_water_bytes'])} | `{stack['peak_profile']}` / `{stack['peak_phase']}` |",
        f"| Lowest observed headroom | {format_kib(stack['minimum_headroom_bytes'])} | `{stack['minimum_headroom_profile']}` / `{stack['minimum_headroom_phase']}` |",
        f"| Largest phase increment | {format_kib(stack['largest_phase_increment_bytes'])} | `{stack['largest_phase_increment_profile']}` / `{stack['largest_phase_increment_phase']}` |",
        f"| Phase observations | {stack['total_phase_observations']} | across all profiles |",
        "",
        "## Per-profile summary",
        "",
        "| Profile | Phases | Peak high-water | Peak phase | Minimum headroom | Final headroom | Largest increment |",
        "|---|---:|---:|---|---:|---:|---:|",
    ]
    for profile in report["profiles"]:
        rows.append(
            f"| `{profile['profile']}` | {profile['phase_count']} | "
            f"{format_kib(profile['peak_high_water_bytes'])} | `{profile['peak_phase']}` | "
            f"{format_kib(profile['minimum_headroom_bytes'])} | "
            f"{format_kib(profile['final_headroom_bytes'])} | "
            f"{format_kib(profile['largest_high_water_increment_bytes'])} |"
        )
    rows.extend(
        [
            "",
            "Detailed ordered per-phase records are retained in `stack-high-water.json`.",
            "",
            "## Allocator high-water status",
            "",
            "**Unavailable.** The current Kernel does not emit bounded peak-concurrent PMM/Buddy allocation counters. Cumulative issued-frame counts and quiescent snapshots are not peak measurements.",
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
    json_path = output_dir / "stack-high-water.json"
    markdown_path = output_dir / "stack-high-water.md"
    json_temporary = json_path.with_suffix(".json.tmp")
    markdown_temporary = markdown_path.with_suffix(".md.tmp")
    json_temporary.write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    markdown_temporary.write_text(render_markdown(report), encoding="utf-8")
    json_temporary.replace(json_path)
    markdown_temporary.replace(markdown_path)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--footprint-json", required=True, type=Path)
    parser.add_argument(
        "--profile",
        action="append",
        required=True,
        metavar="NAME=PATH",
        help="QEMU serial log for one required profile; repeat for all nine profiles",
    )
    parser.add_argument("--output-dir", required=True, type=Path)
    args = parser.parse_args()

    try:
        profile_specs = [parse_profile_spec(value) for value in args.profile]
        report = collect_report(profile_specs, args.footprint_json)
        write_report(report, args.output_dir)
    except (OSError, StackHighWaterReportError) as error:
        print(f"STACK HIGH-WATER REPORT FAILED: {error}", file=sys.stderr)
        return 1

    stack = report["stack"]
    print(
        "Stack high-water report: "
        f"peak={stack['peak_high_water_bytes']} bytes "
        f"profile={stack['peak_profile']} phase={stack['peak_phase']}; "
        f"minimum_headroom={stack['minimum_headroom_bytes']} bytes "
        f"profile={stack['minimum_headroom_profile']} "
        f"phase={stack['minimum_headroom_phase']}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
