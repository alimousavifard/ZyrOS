#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for the static workspace inventory."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

from resource_workspace_inventory import (  # noqa: E402
    WorkspaceInventoryError,
    collect_inventory,
    load_registry,
    parse_nm_symbols,
    write_report,
)


NM = """\
0000000000001000 0000000000000010 b zyros_kernel::workspaces::A
0000000000001010 0000000000000008 b zyros_kernel::workspaces::B
0000000000002000 0000000000000008 d zyros_kernel::tables::DATA
0000000000003000 0000000000000004 t text_symbol
"""
NM_WITH_VALIDATION = NM + (
    "0000000000004000 0000000000000020 b "
    "zyros_kernel::arch::buddy_page_table::BUDDY_TEST_ONLY\n"
)

REGISTRY = {
    "schema_version": 1,
    "unclassified_symbol_threshold_bytes": 16,
    "entries": [
        {
            "id": "workspace-a",
            "symbol_suffix": "::A",
            "category": "allocator_metadata",
            "purpose": "test A",
            "lifecycle": "test",
            "criticality": "critical",
            "review_priority": "P1",
            "owner": "test owner",
            "alignment_bytes": 16,
            "occupancy_status": "unknown",
            "capacity": 2,
            "element_size_bytes": 8,
        },
        {
            "id": "workspace-b",
            "symbol_suffix": "::B",
            "category": "boot_metadata",
            "purpose": "test B",
            "lifecycle": "test",
            "criticality": "critical",
            "review_priority": "P2",
            "owner": "test owner",
            "alignment_bytes": 8,
            "occupancy_status": "unknown",
            "expected_size_bytes": 8,
        },
        {
            "id": "table-data",
            "symbol_suffix": "::DATA",
            "category": "architecture_core",
            "purpose": "test data",
            "lifecycle": "test",
            "criticality": "critical",
            "review_priority": "P3",
            "owner": "test owner",
            "alignment_bytes": 8,
            "occupancy_status": "unknown",
            "expected_size_bytes": 8,
        },
        {
            "id": "validation-only",
            "symbol_suffix": "::BUDDY_TEST_ONLY",
            "category": "boot_validation",
            "purpose": "test-only workspace",
            "lifecycle": "QEMU validation build",
            "criticality": "validation-only",
            "review_priority": "P0",
            "owner": "test owner",
            "alignment_bytes": 16,
            "occupancy_status": "unknown",
            "expected_size_bytes": 32,
            "required_features": ["qemu-buddy-page-table-test"],
        },
    ],
}

FOOTPRINT = {
    "provenance": {
        "source_commit": "abc123",
        "ci_run_id": "42",
        "rust_toolchain": "rustc test",
        "target_triple": "x86_64-unknown-none",
        "build_profile": "release",
        "qemu_guest_ram_mib": 256,
    },
    "sections": {"summary": {"allocated_nobits_bytes": 40}},
}


class ResourceWorkspaceInventoryTests(unittest.TestCase):
    def test_parse_nm_keeps_only_sized_bss_and_data_symbols(self) -> None:
        symbols = parse_nm_symbols(NM)
        self.assertEqual([item["name"] for item in symbols], [
            "zyros_kernel::workspaces::A",
            "zyros_kernel::workspaces::B",
            "zyros_kernel::tables::DATA",
        ])

    def test_collect_validates_capacities_and_groups_categories(self) -> None:
        symbols = parse_nm_symbols(NM)
        report = collect_inventory(FOOTPRINT, REGISTRY, symbols)
        summary = report["summary"]
        self.assertEqual(summary["tracked_symbol_bytes_sum"], 32)
        self.assertEqual(summary["tracked_symbol_address_union_bytes"], 32)
        self.assertEqual(summary["tracked_bss_symbol_bytes"], 24)
        self.assertEqual(summary["tracked_data_symbol_bytes"], 8)
        self.assertEqual(summary["all_named_bss_symbol_bytes_sum"], 24)
        self.assertEqual(summary["all_named_bss_symbol_address_union_bytes"], 24)
        self.assertEqual(summary["nobits_not_covered_by_named_bss_symbols_bytes"], 16)
        self.assertEqual(summary["category_bytes"]["allocator_metadata"], 16)
        self.assertEqual(report["registry"]["unclassified_large_symbol_count"], 0)

    def test_feature_gated_workspace_is_skipped_in_default_inventory(self) -> None:
        report = collect_inventory(FOOTPRINT, REGISTRY, parse_nm_symbols(NM))
        self.assertEqual(report["registry"]["entry_count"], 3)
        self.assertEqual(report["registry"]["enabled_features"], [])
        self.assertNotIn("validation-only", {item["id"] for item in report["entries"]})

    def test_excluded_feature_workspace_is_skipped_when_excluded(self) -> None:
        # GATE-02b: production-only workspace present in the
        # default build, absent under an isolated test feature.
        registry = json.loads(json.dumps(REGISTRY))
        registry["entries"] = [
            entry for entry in registry["entries"]
            if entry["id"] != "validation-only"]
        registry["unclassified_symbol_threshold_bytes"] = 4096
        registry["entries"][0]["excluded_features"] = [
            "qemu-buddy-page-table-test"]
        symbols = parse_nm_symbols(NM)
        report = collect_inventory(FOOTPRINT, registry, symbols)
        self.assertIn("workspace-a", {item["id"] for item in report["entries"]})
        report = collect_inventory(
            FOOTPRINT, registry, symbols,
            {"qemu-buddy-page-table-test"})
        self.assertNotIn(
            "workspace-a", {item["id"] for item in report["entries"]})

    def test_feature_gated_workspace_is_required_when_feature_is_enabled(self) -> None:
        footprint = json.loads(json.dumps(FOOTPRINT))
        footprint["sections"]["summary"]["allocated_nobits_bytes"] = 72
        report = collect_inventory(
            footprint,
            REGISTRY,
            parse_nm_symbols(NM_WITH_VALIDATION),
            {"qemu-buddy-page-table-test"},
        )
        self.assertEqual(report["registry"]["entry_count"], 4)
        self.assertIn(
            "validation-only",
            {item["id"] for item in report["entries"]},
        )
        self.assertEqual(
            report["registry"]["enabled_features"],
            ["qemu-buddy-page-table-test"],
        )

    def test_enabled_validation_feature_requires_its_registered_symbols(self) -> None:
        with self.assertRaisesRegex(WorkspaceInventoryError, "expected exactly one symbol ending in"):
            collect_inventory(
                FOOTPRINT,
                REGISTRY,
                parse_nm_symbols(NM),
                {"qemu-buddy-page-table-test"},
            )

    def test_missing_registered_symbol_fails_closed(self) -> None:
        symbols = parse_nm_symbols(NM)
        broken = json.loads(json.dumps(REGISTRY))
        broken["entries"][0]["symbol_suffix"] = "::MISSING"
        with self.assertRaises(WorkspaceInventoryError):
            collect_inventory(FOOTPRINT, broken, symbols)

    def test_capacity_mismatch_fails_closed(self) -> None:
        symbols = parse_nm_symbols(NM)
        broken = json.loads(json.dumps(REGISTRY))
        broken["entries"][0]["capacity"] = 3
        with self.assertRaises(WorkspaceInventoryError):
            collect_inventory(FOOTPRINT, broken, symbols)

    def test_duplicate_suffix_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "duplicate.json"
            broken = json.loads(json.dumps(REGISTRY))
            broken["entries"][1]["symbol_suffix"] = "::A"
            path.write_text(json.dumps(broken), encoding="utf-8")
            with self.assertRaises(WorkspaceInventoryError):
                load_registry(path)

    def test_misaligned_registered_symbol_fails_closed(self) -> None:
        broken_registry = json.loads(json.dumps(REGISTRY))
        broken_registry["entries"][0]["alignment_bytes"] = 8192
        with self.assertRaisesRegex(WorkspaceInventoryError, "not aligned"):
            collect_inventory(FOOTPRINT, broken_registry, parse_nm_symbols(NM))

    def test_unclassified_large_static_symbol_fails_closed(self) -> None:
        symbols = parse_nm_symbols(
            NM + "0000000000004000 0000000000000020 b zyros_kernel::workspaces::UNREGISTERED\n"
        )
        with self.assertRaisesRegex(WorkspaceInventoryError, "unclassified static symbol"):
            collect_inventory(FOOTPRINT, REGISTRY, symbols)

    def test_overlapping_registered_symbols_fail_closed(self) -> None:
        overlapping = NM.replace(
            "0000000000001010 0000000000000008 b zyros_kernel::workspaces::B",
            "0000000000001008 0000000000000008 b zyros_kernel::workspaces::B",
        )
        with self.assertRaisesRegex(WorkspaceInventoryError, "overlap"):
            collect_inventory(FOOTPRINT, REGISTRY, parse_nm_symbols(overlapping))

    def test_report_writes_json_and_markdown(self) -> None:
        report = collect_inventory(FOOTPRINT, REGISTRY, parse_nm_symbols(NM))
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary)
            write_report(report, output)
            self.assertTrue((output / "resource-workspaces.json").is_file())
            markdown = (output / "resource-workspaces.md").read_text()
            self.assertIn("Capacity is not the same", markdown)
            self.assertIn("workspace-a", markdown)



if __name__ == "__main__":
    unittest.main()
