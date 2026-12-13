#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Source-level guards for the modular, bounded ACPI platform-table boundary."""

from __future__ import annotations

import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ACPI = ROOT / "src" / "boot" / "acpi.rs"
SDT = ROOT / "src" / "boot" / "acpi" / "sdt.rs"
MADT = ROOT / "src" / "boot" / "acpi" / "madt.rs"
FADT = ROOT / "src" / "boot" / "acpi" / "fadt.rs"
CAPTURE = ROOT / "src" / "boot" / "capture.rs"
QEMU_SCRIPT = ROOT / "scripts" / "test-qemu.sh"
WORKSPACES = ROOT / "docs" / "resource-workspaces.json"


class AcpiPlatformTableTests(unittest.TestCase):
    def test_parser_modules_are_explicit_and_separated(self) -> None:
        source = ACPI.read_text(encoding="utf-8")
        self.assertIn("pub mod fadt;", source)
        self.assertIn("pub mod madt;", source)
        self.assertIn("mod sdt;", source)
        for path in (SDT, MADT, FADT):
            self.assertTrue(path.is_file(), path)

    def test_early_acpi_parsers_do_not_allocate_dynamically(self) -> None:
        for path in (SDT, MADT, FADT):
            source = path.read_text(encoding="utf-8")
            for forbidden in ("Vec<", "Box<", "alloc::", "extern crate alloc"):
                self.assertNotIn(forbidden, source, f"{path.name}: {forbidden}")

    def test_madt_parser_is_bounded_and_skips_only_framed_unknown_records(self) -> None:
        source = MADT.read_text(encoding="utf-8")
        self.assertIn("MAX_MADT_TABLE_BYTES", source)
        self.assertIn("MAX_MADT_ENTRIES", source)
        self.assertIn("MAX_PROCESSORS", source)
        self.assertIn("entry_length < 2", source)
        self.assertIn("checked_add(entry_length)", source)
        self.assertIn("unknown_entry_count", source)
        self.assertIn("parse_into(", source)

    def test_fadt_parser_gates_optional_fields_by_declared_length(self) -> None:
        source = FADT.read_text(encoding="utf-8")
        self.assertIn("FADT_MINIMUM_BYTES", source)
        self.assertIn("FADT_X_PM_TIMER_END", source)
        self.assertIn("PartialExtendedPmTimerField", source)
        self.assertIn("FADT_FLAG_HW_REDUCED_ACPI", source)
        self.assertIn("preferred_pm_timer", source)

    def test_child_table_memory_is_validated_before_dereference(self) -> None:
        source = ACPI.read_text(encoding="utf-8")
        function = source[source.index("unsafe fn capture_platform_tables"):]
        header_check = function.index("acpi_region_contains(")
        header_read = function.index("slice::from_raw_parts(")
        full_range_check = function.index("acpi_region_contains(memory_map, physical_address, table_length)")
        bound_check = function.index("if table_length > maximum_table_length as u64")
        table_read = function.rindex("slice::from_raw_parts(")
        self.assertLess(header_check, header_read)
        self.assertLess(full_range_check, bound_check)
        self.assertLess(bound_check, table_read)
        self.assertIn("DuplicateMadtTable", function)
        self.assertIn("DuplicateFadtTable", function)

    def test_platform_snapshot_is_separate_bss_and_registered(self) -> None:
        source = ACPI.read_text(encoding="utf-8")
        self.assertIn('link_section = ".bss.zyros_acpi_platform_storage"', source)
        self.assertIn("static mut ACPI_PLATFORM_STORAGE", source)
        self.assertIn("size_of::<AcpiPlatformStorage>() <= 4096", source)
        registry = json.loads(WORKSPACES.read_text(encoding="utf-8"))
        entries = {entry["id"]: entry for entry in registry["entries"]}
        self.assertIn("acpi-platform-table-storage", entries)
        self.assertEqual(
            entries["acpi-platform-table-storage"]["symbol_suffix"],
            "::ACPI_PLATFORM_STORAGE",
        )
        self.assertEqual(entries["acpi-platform-table-storage"]["alignment_bytes"], 8)

    def test_synthetic_parser_contract_is_required_by_boot_and_qemu(self) -> None:
        capture = CAPTURE.read_text(encoding="utf-8")
        qemu = QEMU_SCRIPT.read_text(encoding="utf-8")
        self.assertIn("test_platform_table_parser_contract()", capture)
        self.assertIn("ZYROS_ACPI_PLATFORM_TABLE_PARSER_TEST_PASSED", capture)
        self.assertIn("ZYROS_ACPI_PLATFORM_TABLE_PARSER_TEST_PASSED", qemu)
        self.assertIn("QEMU_EXPECT_ACPI_PLATFORM_TABLES", qemu)

    def test_hardware_activation_remains_outside_parser_modules(self) -> None:
        for path in (SDT, MADT, FADT):
            source = path.read_text(encoding="utf-8").lower()
            for forbidden in ("write_cr3(", "sti(", "outb(", "lapic_write(", "ioapic_write("):
                self.assertNotIn(forbidden, source, f"{path.name}: {forbidden}")


if __name__ == "__main__":
    unittest.main()
