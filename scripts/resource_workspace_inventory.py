#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Inventory significant static kernel workspaces from the ELF symbol table."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any


class WorkspaceInventoryError(RuntimeError):
    """Raised when the workspace registry and linked image disagree."""


def parse_nm_symbols(text: str) -> list[dict[str, Any]]:
    symbols: list[dict[str, Any]] = []
    for line_number, line in enumerate(text.splitlines(), start=1):
        fields = line.split(maxsplit=3)
        if len(fields) != 4:
            continue
        address_text, size_text, symbol_type, name = fields
        try:
            address = int(address_text, 16)
            size = int(size_text, 16)
        except ValueError:
            continue
        if size <= 0 or symbol_type not in {"b", "B", "d", "D"}:
            continue
        symbols.append(
            {
                "address": address,
                "size": size,
                "type": symbol_type,
                "name": name,
                "line": line_number,
            }
        )
    if not symbols:
        raise WorkspaceInventoryError("nm symbol input contains no sized BSS/data symbols")
    return symbols


def interval_union_size(ranges: list[tuple[int, int]]) -> int:
    ordered = sorted((start, end) for start, end in ranges if end > start)
    if not ordered:
        return 0
    total = 0
    current_start, current_end = ordered[0]
    for start, end in ordered[1:]:
        if start > current_end:
            total += current_end - current_start
            current_start, current_end = start, end
        else:
            current_end = max(current_end, end)
    return total + current_end - current_start


def load_registry(path: Path) -> dict[str, Any]:
    try:
        registry = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise WorkspaceInventoryError(f"cannot read workspace registry {path}: {error}") from error
    if registry.get("schema_version") != 1:
        raise WorkspaceInventoryError("unsupported workspace registry schema_version")
    entries = registry.get("entries")
    if not isinstance(entries, list) or not entries:
        raise WorkspaceInventoryError("workspace registry must contain a non-empty entries array")
    ids: set[str] = set()
    suffixes: set[str] = set()
    for entry in entries:
        if not isinstance(entry, dict):
            raise WorkspaceInventoryError("workspace registry entries must be objects")
        entry_id = entry.get("id")
        suffix = entry.get("symbol_suffix")
        if not isinstance(entry_id, str) or not entry_id:
            raise WorkspaceInventoryError("every workspace entry requires a non-empty id")
        if not isinstance(suffix, str) or not suffix.startswith("::"):
            raise WorkspaceInventoryError(f"{entry_id}: symbol_suffix must start with '::'")
        if entry_id in ids or suffix in suffixes:
            raise WorkspaceInventoryError(f"duplicate workspace id or symbol suffix: {entry_id}")
        ids.add(entry_id)
        suffixes.add(suffix)
        for required in (
            "category", "owner", "purpose", "lifecycle", "criticality",
            "review_priority", "occupancy_status",
        ):
            if not isinstance(entry.get(required), str) or not entry[required]:
                raise WorkspaceInventoryError(f"{entry_id}: missing required field {required}")
        alignment = entry.get("alignment_bytes")
        if not isinstance(alignment, int) or isinstance(alignment, bool) or alignment < 1:
            raise WorkspaceInventoryError(f"{entry_id}: alignment_bytes must be a positive integer")
        if alignment & (alignment - 1):
            raise WorkspaceInventoryError(f"{entry_id}: alignment_bytes must be a power of two")
        if entry["review_priority"] not in {"P0", "P1", "P2", "P3"}:
            raise WorkspaceInventoryError(f"{entry_id}: review_priority must be P0, P1, P2 or P3")
        if entry["occupancy_status"] not in {"unknown", "measured"}:
            raise WorkspaceInventoryError(f"{entry_id}: occupancy_status must be unknown or measured")
        for numeric in ("capacity", "element_size_bytes", "capacity_bytes", "expected_size_bytes"):
            value = entry.get(numeric)
            if value is not None and (
                not isinstance(value, int) or isinstance(value, bool) or value < 1
            ):
                raise WorkspaceInventoryError(f"{entry_id}: {numeric} must be a positive integer")
        if ("capacity" in entry) != ("element_size_bytes" in entry):
            raise WorkspaceInventoryError(
                f"{entry_id}: capacity and element_size_bytes must be supplied together"
            )
        for field in ("required_features", "excluded_features"):
            features = entry.get(field, [])
            if (
                not isinstance(features, list)
                or any(not isinstance(feature, str) or not feature for feature in features)
                or len(features) != len(set(features))
            ):
                raise WorkspaceInventoryError(
                    f"{entry_id}: {field} must be a unique array of non-empty strings"
                )
    threshold = registry.get("unclassified_symbol_threshold_bytes", 4096)
    if not isinstance(threshold, int) or isinstance(threshold, bool) or threshold < 1:
        raise WorkspaceInventoryError("unclassified_symbol_threshold_bytes must be positive")
    return registry


def collect_inventory(
    footprint: dict[str, Any],
    registry: dict[str, Any],
    symbols: list[dict[str, Any]],
    enabled_features: set[str] | None = None,
) -> dict[str, Any]:
    enabled_features = set() if enabled_features is None else set(enabled_features)
    selected: list[dict[str, Any]] = []
    selected_names: set[str] = set()

    for entry in registry["entries"]:
        required_features = set(entry.get("required_features", []))
        if not required_features.issubset(enabled_features):
            continue
        # GATE-02b: production-only workspaces (compiled when no
        # isolated test feature is present) declare the features
        # that exclude them, mirroring the runtime cfg.
        if set(entry.get("excluded_features", [])) & enabled_features:
            continue
        suffix = entry["symbol_suffix"]
        matches = [symbol for symbol in symbols if symbol["name"].endswith(suffix)]
        if len(matches) != 1:
            raise WorkspaceInventoryError(
                f"{entry['id']}: expected exactly one symbol ending in {suffix!r}; found {len(matches)}"
            )
        symbol = matches[0]
        if symbol["address"] % entry["alignment_bytes"] != 0:
            raise WorkspaceInventoryError(
                f"{entry['id']}: symbol address is not aligned to {entry['alignment_bytes']} bytes"
            )
        if symbol["name"] in selected_names:
            raise WorkspaceInventoryError(f"{entry['id']}: symbol is already assigned to another entry")
        selected_names.add(symbol["name"])

        expected = entry.get("expected_size_bytes")
        if "capacity" in entry and "element_size_bytes" in entry:
            expected_from_capacity = entry["capacity"] * entry["element_size_bytes"]
            if expected is not None and expected != expected_from_capacity:
                raise WorkspaceInventoryError(
                    f"{entry['id']}: expected_size_bytes conflicts with capacity × element_size_bytes"
                )
            expected = expected_from_capacity
        if "capacity_bytes" in entry:
            if expected is not None and expected != entry["capacity_bytes"]:
                raise WorkspaceInventoryError(f"{entry['id']}: conflicting capacity_bytes")
            expected = entry["capacity_bytes"]
        if expected is not None and symbol["size"] != expected:
            raise WorkspaceInventoryError(
                f"{entry['id']}: ELF symbol is {symbol['size']} bytes, registry expects {expected}"
            )

        selected.append(
            {
                **entry,
                "symbol_name": symbol["name"],
                "address": symbol["address"],
                "size_bytes": symbol["size"],
                "symbol_type": symbol["type"],
                "storage_kind": "bss" if symbol["type"].lower() == "b" else "data",
            }
        )

    selected.sort(key=lambda item: (-item["size_bytes"], item["address"], item["id"]))
    overlaps: list[dict[str, Any]] = []
    by_address = sorted(selected, key=lambda item: item["address"])
    furthest_end = -1
    furthest_owner = ""
    for item in by_address:
        item_end = item["address"] + item["size_bytes"]
        if item["address"] < furthest_end:
            overlaps.append(
                {
                    "left": furthest_owner,
                    "right": item["id"],
                    "overlap_bytes": furthest_end - item["address"],
                }
            )
        if item_end > furthest_end:
            furthest_end = item_end
            furthest_owner = item["id"]
    if overlaps:
        raise WorkspaceInventoryError(f"registered workspace symbols overlap: {overlaps}")

    threshold = registry.get("unclassified_symbol_threshold_bytes", 4096)
    registered_names = {item["symbol_name"] for item in selected}
    unclassified = [
        symbol
        for symbol in symbols
        if symbol["size"] >= threshold and symbol["name"] not in registered_names
    ]
    if unclassified:
        detail = ", ".join(
            f"{item['name']} ({item['size']} bytes)" for item in unclassified[:12]
        )
        raise WorkspaceInventoryError(
            f"unclassified static symbol(s) >= {threshold} bytes: {detail}"
        )

    categories: dict[str, int] = {}
    for item in selected:
        categories[item["category"]] = categories.get(item["category"], 0) + item["size_bytes"]

    all_bss_symbols = [item for item in symbols if item["type"].lower() == "b"]
    named_bss_bytes = sum(item["size"] for item in all_bss_symbols)
    named_bss_union_bytes = interval_union_size(
        [(item["address"], item["address"] + item["size"]) for item in all_bss_symbols]
    )
    sections = footprint.get("sections", {}).get("summary", {})
    nobits_bytes = sections.get("allocated_nobits_bytes")
    if not isinstance(nobits_bytes, int):
        raise WorkspaceInventoryError("footprint JSON is missing allocated_nobits_bytes")
    if named_bss_bytes > nobits_bytes:
        raise WorkspaceInventoryError(
            f"named BSS symbol bytes ({named_bss_bytes}) exceed allocated NOBITS ({nobits_bytes})"
        )

    selected_bss = sum(item["size_bytes"] for item in selected if item["storage_kind"] == "bss")
    selected_data = sum(item["size_bytes"] for item in selected if item["storage_kind"] == "data")
    selected_sum = sum(item["size_bytes"] for item in selected)
    selected_union = interval_union_size(
        [(item["address"], item["address"] + item["size_bytes"]) for item in selected]
    )
    provenance = footprint.get("provenance", {})
    return {
        "schema_version": 1,
        "provenance": {
            "source_commit": provenance.get("source_commit", "unknown"),
            "ci_run_id": provenance.get("ci_run_id", "unknown"),
            "toolchain": provenance.get("rust_toolchain", "unknown"),
            "target_triple": provenance.get("target_triple", "unknown"),
            "build_profile": provenance.get("build_profile", "unknown"),
            "qemu_guest_ram_mib": provenance.get("qemu_guest_ram_mib"),
        },
        "registry": {
            "file": "resource-workspaces.json",
            "entry_count": len(selected),
            "enabled_features": sorted(enabled_features),
            "unclassified_threshold_bytes": threshold,
            "unclassified_large_symbol_count": len(unclassified),
        },
        "summary": {
            "tracked_symbol_bytes_sum": selected_sum,
            "tracked_symbol_address_union_bytes": selected_union,
            "tracked_bss_symbol_bytes": selected_bss,
            "tracked_data_symbol_bytes": selected_data,
            "all_named_bss_symbol_bytes_sum": named_bss_bytes,
            "all_named_bss_symbol_address_union_bytes": named_bss_union_bytes,
            "allocated_nobits_bytes": nobits_bytes,
            "nobits_not_covered_by_named_bss_symbols_bytes": nobits_bytes - named_bss_union_bytes,
            "named_bss_symbol_coverage_percent": round(named_bss_union_bytes / nobits_bytes * 100, 2)
            if nobits_bytes else None,
            "category_bytes": dict(sorted(categories.items())),
            "overlap_count": len(overlaps),
        },
        "entries": selected,
    }


def format_bytes(value: int) -> str:
    return f"{value:,} bytes ({value / 1024:.2f} KiB)"


def write_report(report: dict[str, Any], output_dir: Path) -> None:
    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / "resource-workspaces.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    summary = report["summary"]
    lines = [
        "# ZyrOS static workspace inventory",
        "",
        f"- Source commit: `{report['provenance']['source_commit']}`",
        f"- CI run: `{report['provenance']['ci_run_id']}`",
        f"- Toolchain: `{report['provenance']['toolchain']}`",
        f"- Target: `{report['provenance']['target_triple']}`",
        f"- Build profile: `{report['provenance']['build_profile']}`",
        f"- QEMU guest RAM configured by CI: `{report['provenance']['qemu_guest_ram_mib']} MiB`",
        f"- Registered static objects: **{report['registry']['entry_count']}**",
        f"- Enabled build features: `{', '.join(report['registry']['enabled_features']) or 'default production'}`",
        "",
        "## Summary",
        "",
        f"- Tracked symbol-size sum: **{format_bytes(summary['tracked_symbol_bytes_sum'])}**",
        f"- Tracked symbol address union: **{format_bytes(summary['tracked_symbol_address_union_bytes'])}**",
        f"- Tracked BSS symbols: {format_bytes(summary['tracked_bss_symbol_bytes'])}",
        f"- Tracked initialized-data symbols: {format_bytes(summary['tracked_data_symbol_bytes'])}",
        f"- All named BSS symbol-size sum: {format_bytes(summary['all_named_bss_symbol_bytes_sum'])}",
        f"- All named BSS symbol address union: {format_bytes(summary['all_named_bss_symbol_address_union_bytes'])}",
        f"- Allocated NOBITS sections: {format_bytes(summary['allocated_nobits_bytes'])}",
        f"- NOBITS not covered by named BSS symbols: {format_bytes(summary['nobits_not_covered_by_named_bss_symbols_bytes'])}",
        f"- Named BSS symbol coverage of allocated NOBITS: **{summary['named_bss_symbol_coverage_percent']}%**",
        "- Registered symbol overlap: **0 bytes**",
        "",
        "## Static storage by subsystem",
        "",
        "| Subsystem | Reserved symbol bytes |",
        "|---|---:|",
    ]
    for category, size in summary["category_bytes"].items():
        lines.append(f"| `{category}` | {format_bytes(size)} |")
    lines.extend(
        [
            "",
            "## Registered objects",
            "",
            "| Object | Subsystem | Owner | Size | Capacity | Alignment | Occupancy | Priority |",
            "|---|---|---|---:|---|---:|---|:---:|",
        ]
    )
    for item in report["entries"]:
        capacity = (
            f"{item['capacity']:,} × {item['element_size_bytes']} B"
            if "capacity" in item and "element_size_bytes" in item
            else f"{item.get('capacity_bytes', item.get('expected_size_bytes', '—')):,} B"
            if isinstance(item.get("capacity_bytes", item.get("expected_size_bytes")), int)
            else "—"
        )
        lines.append(
            f"| `{item['id']}` | `{item['category']}` | `{item['owner']}` | "
            f"{format_bytes(item['size_bytes'])} | {capacity} | "
            f"{item['alignment_bytes']:,} B | `{item['occupancy_status']}` | "
            f"{item['review_priority']} |"
        )
    lines.extend(
        [
            "",
            "## Review candidates",
            "",
        ]
    )
    for item in report["entries"]:
        lines.extend(
            [
                f"### {item['id']} — {item['review_priority']}",
                "",
                item.get("optimization_hypothesis", "No optimization hypothesis recorded."),
                "",
                "**Safety constraints**",
                "",
            ]
        )
        for constraint in item.get("safety_constraints", []):
            lines.append(f"- {constraint}")
        if item.get("notes"):
            lines.extend(["", item["notes"]])
        lines.append("")
    lines.extend(
        [
            "## Interpretation and limits",
            "",
            "- This report measures linked static symbol capacity, not live occupancy or peak use.",
            "- Capacity is not the same as the number of currently occupied elements.",
            "- Symbol sizes are measured from the complete `nm` output; the report does not add ELF sections, PT_LOAD sizes or symbol sizes together.",
            "- `NOBITS not covered by named BSS symbols` includes linker gaps, alignment padding and any unlabelled storage; it is not automatically reclaimable.",
            "- QEMU guest RAM is the test configuration, not a measurement of Kernel RAM consumption.",
            "- No allocator capacity, stack size, page-table behavior, ownership rule or security invariant is changed by this inventory.",
            "- Runtime occupancy counters belong to later R-01 phases and must be added only where they can be measured safely.",
            "",
        ]
    )
    (output_dir / "resource-workspaces.md").write_text("\n".join(lines), encoding="utf-8")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--footprint-json", type=Path, required=True)
    parser.add_argument("--symbols-file", type=Path, required=True)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument(
        "--feature",
        action="append",
        default=[],
        help="Include workspaces gated by this Cargo feature (repeatable).",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        footprint = json.loads(args.footprint_json.read_text(encoding="utf-8"))
        registry = load_registry(args.manifest)
        symbols = parse_nm_symbols(args.symbols_file.read_text(encoding="utf-8"))
        report = collect_inventory(footprint, registry, symbols, set(args.feature))
        write_report(report, args.output_dir)
    except (OSError, json.JSONDecodeError, WorkspaceInventoryError) as error:
        print(f"resource workspace inventory: {error}", file=sys.stderr)
        return 1

    summary = report["summary"]
    print(f"[ OK ] Static workspace inventory written to {args.output_dir}")
    print(f"[ OK ] Registered objects: {report['registry']['entry_count']}")
    print(f"[ OK ] Tracked symbol bytes: {summary['tracked_symbol_bytes_sum']:,}")
    print(f"[ OK ] Named BSS coverage: {summary['named_bss_symbol_coverage_percent']}%")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
