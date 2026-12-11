#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for the read-only kernel ELF footprint inventory."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

from resource_footprint import (  # noqa: E402
    InventoryError,
    parse_elf_header,
    parse_program_headers,
    parse_sections,
    parse_symbols,
    summarize_loads,
    summarize_sections,
)


ELF_HEADER = """\
ELF Header:
  Class:                             ELF64
  Data:                              2's complement, little endian
  Type:                              EXEC (Executable file)
  Machine:                           Advanced Micro Devices X86-64
  Entry point address:               0xffffffff80000000
  Number of program headers:         4
  Number of section headers:         8
"""

PROGRAM_HEADERS = """\
Program Headers:
  Type           Offset   VirtAddr           PhysAddr           FileSiz  MemSiz   Flg Align
  LOAD           0x001000 0xffffffff80000000 0xffffffff80000000 0x001000 0x001000 R E 0x1000
  LOAD           0x002000 0xffffffff80001000 0xffffffff80001000 0x000100 0x000100 R   0x1000
  LOAD           0x003000 0xffffffff80002000 0xffffffff80002000 0x000200 0x011000 RW  0x1000
"""

SECTIONS = """\
Section Headers:
  [Nr] Name              Type            Address          Off    Size   ES Flg Lk Inf Al
  [ 0]                   NULL            0000000000000000 000000 000000 00      0   0  0
  [ 1] .text             PROGBITS        ffffffff80000000 001000 001000 00  AX  0   0 16
  [ 2] .rodata           PROGBITS        ffffffff80001000 002000 000100 00   A  0   0  8
  [ 3] .bss              NOBITS          ffffffff80002000 003000 010000 00  WA  0   0 65536
  [ 4] .bootstrap_stack  NOBITS          ffffffff80012000 003000 001000 00  WA  0   0 4096
  [ 5] .comment          PROGBITS        0000000000000000 003200 000020 01      0   0  1
"""

SYMBOLS = """\
ffffffff80000000 0000000000001000 T kernel_entry
ffffffff80002000 0000000000000800 B large_workspace
ffffffff80001000 0000000000000010 R ro_string
ffffffff80003000 0000000000000000 B zero_sized
"""


class ResourceFootprintParserTests(unittest.TestCase):
    def test_elf_header_requires_elf64_x86_64(self) -> None:
        parsed = parse_elf_header(ELF_HEADER)
        self.assertEqual(parsed["class"], "ELF64")
        self.assertEqual(parsed["machine"], "Advanced Micro Devices X86-64")
        self.assertEqual(parsed["entry_point"], "0xffffffff80000000")

    def test_elf_header_rejects_wrong_machine(self) -> None:
        with self.assertRaises(InventoryError):
            parse_elf_header(ELF_HEADER.replace("X86-64", "AArch64"))

    def test_program_headers_keep_file_and_memory_totals_separate(self) -> None:
        loads = parse_program_headers(PROGRAM_HEADERS, file_size=0x4000)
        summary = summarize_loads(loads)
        self.assertEqual(summary["pt_load_count"], 3)
        self.assertEqual(summary["pt_load_file_bytes_sum"], 0x1300)
        self.assertEqual(summary["pt_load_memory_bytes_sum"], 0x12100)
        self.assertEqual(summary["pt_load_memory_tail_bytes_sum"], 0x10E00)
        self.assertEqual(summary["pt_load_virtual_span_bytes"], 0x13000)
        self.assertEqual(loads[0]["flags"], "RE")
        self.assertEqual(loads[2]["flags"], "RW")

    def test_program_header_union_does_not_double_count_overlapping_ranges(self) -> None:
        overlapping = """\
Program Headers:
  LOAD 0x000000 0xffffffff80000000 0xffffffff80000000 0x001000 0x002000 R   0x1000
  LOAD 0x001000 0xffffffff80001000 0xffffffff80001000 0x001000 0x002000 RW  0x1000
"""
        loads = parse_program_headers(overlapping, file_size=0x3000)
        summary = summarize_loads(loads)
        self.assertEqual(summary["pt_load_memory_bytes_sum"], 0x4000)
        self.assertEqual(summary["pt_load_virtual_union_bytes"], 0x3000)
        self.assertEqual(summary["pt_load_virtual_overlap_bytes"], 0x1000)

    def test_program_headers_reject_memory_smaller_than_file_size(self) -> None:
        invalid = PROGRAM_HEADERS.replace("0x001000 0x001000 R E", "0x001000 0x000800 R E")
        with self.assertRaises(InventoryError):
            parse_program_headers(invalid, file_size=0x4000)

    def test_program_headers_reject_file_ranges_outside_elf(self) -> None:
        with self.assertRaises(InventoryError):
            parse_program_headers(PROGRAM_HEADERS, file_size=0x2000)

    def test_section_totals_count_allocated_sections_only(self) -> None:
        sections = parse_sections(SECTIONS)
        summary = summarize_sections(sections)
        self.assertEqual(summary["allocated_progbits_bytes"], 0x1100)
        self.assertEqual(summary["allocated_nobits_bytes"], 0x11000)
        self.assertEqual(summary["allocated_section_bytes"], 0x12100)
        self.assertEqual(summary["named_sections"][".bootstrap_stack"], 0x1000)
        self.assertIsNone(summary["named_sections"][".data"])

    def test_unallocated_section_with_empty_flags_is_not_counted(self) -> None:
        sections = parse_sections(SECTIONS)
        comment = next(section for section in sections if section["name"] == ".comment")
        self.assertFalse(comment["allocated"])
        self.assertEqual(comment["flags"], "")

    def test_symbols_are_sorted_largest_first_and_zero_sizes_are_ignored(self) -> None:
        symbols = parse_symbols(SYMBOLS, limit=10)
        self.assertEqual([symbol["name"] for symbol in symbols], ["kernel_entry", "large_workspace", "ro_string"])
        self.assertEqual(symbols[0]["size"], 0x1000)

    def test_symbol_limit_is_applied_after_sorting(self) -> None:
        symbols = parse_symbols(SYMBOLS, limit=1)
        self.assertEqual(len(symbols), 1)
        self.assertEqual(symbols[0]["name"], "kernel_entry")


if __name__ == "__main__":
    unittest.main()
