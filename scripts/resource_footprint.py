#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Produce a read-only ELF/load-image footprint inventory for the ZyrOS kernel.

The report deliberately keeps on-disk ELF size, PT_LOAD sizes, allocated ELF
section sizes, and symbol sizes as separate views. They overlap conceptually
and must never be added together to estimate runtime RAM.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

SCHEMA_VERSION = 1
DEFAULT_SYMBOL_LIMIT = 50


class InventoryError(RuntimeError):
    """Raised when an ELF inventory cannot be collected safely."""


def run_tool(command: list[str]) -> str:
    try:
        result = subprocess.run(
            command,
            check=False,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
    except OSError as error:
        raise InventoryError(f"could not execute {command[0]}: {error}") from error
    if result.returncode != 0:
        detail = result.stderr.strip() or result.stdout.strip()
        raise InventoryError(
            f"command failed ({result.returncode}): {' '.join(command)}\n{detail}"
        )
    return result.stdout


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def parse_elf_header(output: str) -> dict[str, str]:
    fields = {
        "class": "Class",
        "data": "Data",
        "type": "Type",
        "machine": "Machine",
        "entry_point": "Entry point address",
        "program_header_count": "Number of program headers",
        "section_header_count": "Number of section headers",
    }
    parsed: dict[str, str] = {}
    for key, label in fields.items():
        match = re.search(rf"^\s*{re.escape(label)}:\s*(.*?)\s*$", output, re.MULTILINE)
        if match:
            parsed[key] = match.group(1)
    missing = [key for key in ("class", "machine", "type", "entry_point") if key not in parsed]
    if missing:
        raise InventoryError(f"ELF header is missing required fields: {', '.join(missing)}")
    if parsed["class"] != "ELF64" or "X86-64" not in parsed["machine"].upper():
        raise InventoryError(
            f"expected an ELF64 x86-64 kernel image; found {parsed['class']} {parsed['machine']}"
        )
    return parsed


def parse_program_headers(output: str, file_size: int) -> list[dict[str, Any]]:
    loads: list[dict[str, Any]] = []
    pattern = re.compile(
        r"^\s*LOAD\s+(0x[0-9a-fA-F]+)\s+(0x[0-9a-fA-F]+)\s+"
        r"(0x[0-9a-fA-F]+)\s+(0x[0-9a-fA-F]+)\s+"
        r"(0x[0-9a-fA-F]+)\s+(.+?)\s+(0x[0-9a-fA-F]+)\s*$"
    )
    for line in output.splitlines():
        match = pattern.match(line)
        if not match:
            continue
        offset, virtual, physical, file_bytes, memory_bytes, flags, alignment = match.groups()
        segment = {
            "index": len(loads),
            "offset": int(offset, 16),
            "virtual_address": int(virtual, 16),
            "physical_address": int(physical, 16),
            "file_size": int(file_bytes, 16),
            "memory_size": int(memory_bytes, 16),
            "flags": "".join(flags.split()),
            "alignment": int(alignment, 16),
        }
        if segment["memory_size"] < segment["file_size"]:
            raise InventoryError(f"PT_LOAD {segment['index']} has p_memsz smaller than p_filesz")
        if segment["offset"] + segment["file_size"] > file_size:
            raise InventoryError(f"PT_LOAD {segment['index']} extends beyond the ELF file")
        loads.append(segment)
    if not loads:
        raise InventoryError("ELF contains no PT_LOAD program headers")
    return loads


def parse_sections(output: str) -> list[dict[str, Any]]:
    sections: list[dict[str, Any]] = []
    prefix = re.compile(
        r"^\s*\[\s*(\d+)\]\s+(\S+)\s+(\S+)\s+"
        r"([0-9a-fA-F]+)\s+([0-9a-fA-F]+)\s+"
        r"([0-9a-fA-F]+)\s+([0-9a-fA-F]+)\s*(.*?)\s*$"
    )
    for line in output.splitlines():
        # The NULL section has no name, so its columns intentionally collapse
        # and do not follow the ordinary named-section layout.
        if re.match(r"^\s*\[\s*0\]", line):
            continue
        match = prefix.match(line)
        if not match:
            continue
        index, name, section_type, address, offset, size, entry_size, tail = match.groups()
        tail_fields = tail.split()
        if len(tail_fields) == 4:
            flags, link, info, alignment = tail_fields
        elif len(tail_fields) == 3:
            flags = ""
            link, info, alignment = tail_fields
        else:
            raise InventoryError(f"could not parse section header line: {line.strip()}")
        sections.append(
            {
                "index": int(index),
                "name": name,
                "type": section_type,
                "address": int(address, 16),
                "offset": int(offset, 16),
                "size": int(size, 16),
                "entry_size": int(entry_size, 16),
                "flags": flags,
                "allocated": "A" in flags,
                "link": int(link, 10),
                "info": int(info, 10),
                "alignment": int(alignment, 10),
            }
        )
    if not sections:
        raise InventoryError("readelf returned no parseable ELF section headers")
    return sections


def parse_symbols(output: str, limit: int = DEFAULT_SYMBOL_LIMIT) -> list[dict[str, Any]]:
    symbols: list[dict[str, Any]] = []
    for line in output.splitlines():
        fields = line.split(maxsplit=3)
        if len(fields) != 4:
            continue
        address, size, symbol_type, name = fields
        if not re.fullmatch(r"[0-9a-fA-F]+", address) or not re.fullmatch(r"[0-9a-fA-F]+", size):
            continue
        symbol_size = int(size, 16)
        if symbol_size == 0:
            continue
        symbols.append(
            {
                "address": int(address, 16),
                "size": symbol_size,
                "type": symbol_type,
                "name": name,
            }
        )
    symbols.sort(key=lambda item: (-item["size"], item["address"], item["name"]))
    return symbols[:limit]


def summarize_sections(sections: list[dict[str, Any]]) -> dict[str, Any]:
    allocated = [section for section in sections if section["allocated"]]
    return {
        "allocated_section_bytes": sum(section["size"] for section in allocated),
        "allocated_progbits_bytes": sum(
            section["size"] for section in allocated if section["type"] == "PROGBITS"
        ),
        "allocated_nobits_bytes": sum(
            section["size"] for section in allocated if section["type"] == "NOBITS"
        ),
        "allocated_other_bytes": sum(
            section["size"]
            for section in allocated
            if section["type"] not in {"PROGBITS", "NOBITS"}
        ),
        "named_sections": {
            name: next((section["size"] for section in sections if section["name"] == name), None)
            for name in (".text", ".limine_requests", ".rodata", ".data", ".bss", ".bootstrap_stack")
        },
    }


def range_union_size(ranges: list[tuple[int, int]]) -> int:
    """Return the byte length of a set of half-open ranges without overlap."""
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


def summarize_loads(loads: list[dict[str, Any]]) -> dict[str, Any]:
    virtual_ranges = [
        (segment["virtual_address"], segment["virtual_address"] + segment["memory_size"])
        for segment in loads
    ]
    file_ranges = [
        (segment["offset"], segment["offset"] + segment["file_size"])
        for segment in loads
    ]
    starts = [start for start, _ in virtual_ranges]
    ends = [end for _, end in virtual_ranges]
    memory_sum = sum(segment["memory_size"] for segment in loads)
    memory_union = range_union_size(virtual_ranges)
    file_sum = sum(segment["file_size"] for segment in loads)
    file_union = range_union_size(file_ranges)
    return {
        "pt_load_count": len(loads),
        "pt_load_file_bytes_sum": file_sum,
        "pt_load_file_ranges_union_bytes": file_union,
        "pt_load_file_overlap_bytes": file_sum - file_union,
        "pt_load_memory_bytes_sum": memory_sum,
        "pt_load_virtual_union_bytes": memory_union,
        "pt_load_virtual_overlap_bytes": memory_sum - memory_union,
        "pt_load_memory_tail_bytes_sum": sum(
            segment["memory_size"] - segment["file_size"] for segment in loads
        ),
        "pt_load_virtual_span_bytes": max(ends) - min(starts),
        "pt_load_virtual_start": min(starts),
        "pt_load_virtual_end": max(ends),
    }


def format_bytes(value: int | None) -> str:
    if value is None:
        return "not present"
    return f"{value:,} bytes ({value / (1024 * 1024):.3f} MiB)"


def write_report(report: dict[str, Any], output_dir: Path) -> None:
    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / "resource-footprint.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )

    image = report["image"]
    loads = report["program_headers"]["summary"]
    sections = report["sections"]["summary"]
    lines = [
        "# ZyrOS kernel ELF resource-footprint inventory",
        "",
        f"- Source commit: `{report['provenance']['source_commit']}`",
        f"- CI run: `{report['provenance']['ci_run_id']}`",
        f"- Toolchain: `{report['provenance']['rust_toolchain']}`",
        f"- Target triple: `{report['provenance']['target_triple']}`",
        f"- Build profile: `{report['provenance']['build_profile']}`",
        f"- QEMU guest RAM configured by CI: `{report['provenance']['qemu_guest_ram_mib']} MiB`",
        "",
        "## ELF identity",
        "",
        f"- File: `{image['file_name']}`",
        f"- File size: {format_bytes(image['file_size_bytes'])}",
        f"- SHA-256: `{image['sha256']}`",
        f"- ELF class / type / machine: `{image['header'].get('class', '?')} / {image['header'].get('type', '?')} / {image['header'].get('machine', '?')}`",
        f"- Entry point: `{image['header'].get('entry_point', '?')}`",
        "",
        "## PT_LOAD accounting",
        "",
        f"- PT_LOAD segments: **{loads['pt_load_count']}**",
        f"- Sum of PT_LOAD file sizes: {format_bytes(loads['pt_load_file_bytes_sum'])}",
        f"- Deduplicated PT_LOAD file-range union: {format_bytes(loads['pt_load_file_ranges_union_bytes'])}",
        f"- PT_LOAD file-range overlap removed from the union: {format_bytes(loads['pt_load_file_overlap_bytes'])}",
        f"- Sum of PT_LOAD memory sizes: {format_bytes(loads['pt_load_memory_bytes_sum'])}",
        f"- Deduplicated PT_LOAD virtual-memory union: {format_bytes(loads['pt_load_virtual_union_bytes'])}",
        f"- PT_LOAD virtual overlap removed from the union: {format_bytes(loads['pt_load_virtual_overlap_bytes'])}",
        f"- Sum of PT_LOAD memory tails (p_memsz - p_filesz): {format_bytes(loads['pt_load_memory_tail_bytes_sum'])}",
        f"- PT_LOAD virtual address span (includes gaps): {format_bytes(loads['pt_load_virtual_span_bytes'])}",
        "",
        "| # | Virtual address | File bytes | Memory bytes | Flags | Alignment |",
        "|---:|---:|---:|---:|:---:|---:|",
    ]
    for segment in report["program_headers"]["loads"]:
        lines.append(
            f"| {segment['index']} | `0x{segment['virtual_address']:016x}` | "
            f"{segment['file_size']:,} | {segment['memory_size']:,} | "
            f"`{segment['flags']}` | {segment['alignment']:,} |"
        )
    lines.extend(
        [
            "",
            "## Allocated ELF section accounting",
            "",
            f"- Sum of allocated section sizes: {format_bytes(sections['allocated_section_bytes'])}",
            f"- Allocated PROGBITS: {format_bytes(sections['allocated_progbits_bytes'])}",
            f"- Allocated NOBITS: {format_bytes(sections['allocated_nobits_bytes'])}",
            f"- Allocated other section types: {format_bytes(sections['allocated_other_bytes'])}",
            "",
            "| Section | Size |",
            "|---|---:|",
        ]
    )
    for name, value in sections["named_sections"].items():
        lines.append(f"| `{name}` | {format_bytes(value)} |")
    lines.extend(
        [
            "",
            "## Largest sized symbols",
            "",
            "| Symbol size | Type | Address | Symbol |",
            "|---:|:---:|---:|---|",
        ]
    )
    for symbol in report["symbols"]["largest"]:
        escaped_name = symbol["name"].replace("|", "\\|")
        lines.append(
            f"| {symbol['size']:,} | `{symbol['type']}` | "
            f"`0x{symbol['address']:016x}` | `{escaped_name}` |"
        )
    lines.extend(
        [
            "",
            "## Linker map",
            "",
            f"- Present: `{report['linker_map']['present']}`",
            f"- Size: {format_bytes(report['linker_map'].get('size_bytes'))}",
            f"- SHA-256: `{report['linker_map'].get('sha256', 'unavailable')}`",
            "",
            "## Interpretation and limits",
            "",
            "- ELF file size is an on-disk packaging metric, not runtime RAM.",
            "- PT_LOAD file/memory sums describe the linked load image; the virtual union removes overlapping ranges, and neither figure includes all runtime allocations or firmware/bootloader reservations.",
            "- Allocated section totals are a second view of the same image and must **not** be added to PT_LOAD totals.",
            "- The PT_LOAD virtual span includes address gaps and is not the sum of committed physical frames.",
            "- NOBITS sections describe zero-fill section capacity. PT_LOAD memory tails can also include linker alignment/padding and are not synonymous with `.bss`.",
            "- NOBITS capacity is reserved image memory; this report does not claim that every byte is actively used.",
            "- Symbol sizes may overlap through aliases, compiler-generated symbols or linker boundaries; they are ranking evidence, not an additive total.",
            "- This is an ELF/load-image inventory only. Physical-memory-map accounting, dynamic allocator occupancy and runtime steady-state usage are separate R-01 phases.",
            "",
        ]
    )
    (output_dir / "resource-footprint.md").write_text("\n".join(lines), encoding="utf-8")


def collect(args: argparse.Namespace) -> tuple[dict[str, Any], dict[str, str]]:
    elf = args.elf.resolve()
    if not elf.is_file():
        raise InventoryError(f"ELF file does not exist: {elf}")
    file_size = elf.stat().st_size
    if file_size <= 0:
        raise InventoryError("ELF file is empty")

    readelf = args.readelf
    nm = args.nm
    file_tool = args.file
    header_output = run_tool([readelf, "-hW", str(elf)])
    program_output = run_tool([readelf, "-lW", str(elf)])
    section_output = run_tool([readelf, "-SW", str(elf)])
    symbol_output = run_tool([nm, "-S", "--size-sort", "--radix=x", "--defined-only", "-C", str(elf)])
    file_output = run_tool([file_tool, "-b", str(elf)]).strip()

    header = parse_elf_header(header_output)
    loads = parse_program_headers(program_output, file_size)
    sections = parse_sections(section_output)
    symbols = parse_symbols(symbol_output, args.symbol_limit)

    map_data: dict[str, Any] = {"present": False}
    if args.linker_map is not None:
        linker_map = args.linker_map.resolve()
        if not linker_map.is_file():
            raise InventoryError(f"linker map file does not exist: {linker_map}")
        map_data = {
            "present": True,
            "file_name": linker_map.name,
            "size_bytes": linker_map.stat().st_size,
            "sha256": sha256_file(linker_map),
            "copy_name": "zyros-kernel.map",
        }

    return {
        "schema_version": SCHEMA_VERSION,
        "provenance": {
            "source_commit": args.source_commit,
            "ci_run_id": args.ci_run_id,
            "rust_toolchain": args.toolchain,
            "target_triple": args.target_triple,
            "build_profile": args.build_profile,
            "qemu_guest_ram_mib": args.qemu_guest_ram_mib,
            "binutils_readelf_version": run_tool([readelf, "--version"]).splitlines()[0],
            "binutils_nm_version": run_tool([nm, "--version"]).splitlines()[0],
            "collection_commands": [
                "readelf -hW <elf>",
                "readelf -lW <elf>",
                "readelf -SW <elf>",
                "nm -S --size-sort --radix=x --defined-only -C <elf>",
                "file -b <elf>",
            ],
        },
        "image": {
            "file_name": elf.name,
            "file_size_bytes": file_size,
            "sha256": sha256_file(elf),
            "file_description": file_output,
            "header": header,
        },
        "program_headers": {"loads": loads, "summary": summarize_loads(loads)},
        "sections": {"entries": sections, "summary": summarize_sections(sections)},
        "symbols": {"largest": symbols, "reported_count": len(symbols), "limit": args.symbol_limit},
        "linker_map": map_data,
    }, {
        "elf_header": header_output,
        "program_headers": program_output,
        "sections": section_output,
        "symbols": symbol_output,
    }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--elf", type=Path, required=True, help="built kernel ELF")
    parser.add_argument("--linker-map", type=Path, required=True, help="linker map emitted for this build")
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("--ci-run-id", required=True)
    parser.add_argument("--toolchain", required=True)
    parser.add_argument("--target-triple", default="x86_64-unknown-none")
    parser.add_argument("--build-profile", default="release")
    parser.add_argument("--qemu-guest-ram-mib", type=int, default=256)
    parser.add_argument("--symbol-limit", type=int, default=DEFAULT_SYMBOL_LIMIT)
    parser.add_argument("--readelf", default=shutil.which("readelf") or "readelf")
    parser.add_argument("--nm", default=shutil.which("nm") or "nm")
    parser.add_argument("--file", default=shutil.which("file") or "file")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.symbol_limit < 1:
        parser.error("--symbol-limit must be positive")
    if args.qemu_guest_ram_mib < 1:
        parser.error("--qemu-guest-ram-mib must be positive")
    try:
        report, raw_outputs = collect(args)
        write_report(report, args.output_dir)
        raw_names = {
            "elf_header": "elf-header.txt",
            "program_headers": "program-headers.txt",
            "sections": "sections.txt",
            "symbols": "symbols.txt",
        }
        for key, filename in raw_names.items():
            (args.output_dir / filename).write_text(raw_outputs[key], encoding="utf-8")
        shutil.copy2(args.linker_map, args.output_dir / "zyros-kernel.map")
    except (InventoryError, OSError) as error:
        print(f"resource footprint inventory: {error}", file=sys.stderr)
        return 1

    summary = report["program_headers"]["summary"]
    print(f"[ OK ] ELF footprint inventory written to {args.output_dir}")
    print(f"[ OK ] PT_LOAD file bytes: {summary['pt_load_file_bytes_sum']:,}")
    print(f"[ OK ] PT_LOAD memory bytes: {summary['pt_load_memory_bytes_sum']:,}")
    print(f"[ OK ] PT_LOAD memory tails: {summary['pt_load_memory_tail_bytes_sum']:,}")
    print(f"[ OK ] ELF SHA-256: {report['image']['sha256']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
