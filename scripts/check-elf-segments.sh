#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

elf_path="${1:?usage: check-elf-segments.sh <kernel-elf>}"
readelf_bin="${READELF:-readelf}"
nm_bin="${NM:-nm}"

if [[ ! -f "$elf_path" ]]; then
    echo "ELF file not found: $elf_path" >&2
    exit 2
fi
if ! command -v "$readelf_bin" >/dev/null 2>&1; then
    echo "readelf was not found: $readelf_bin" >&2
    exit 2
fi
if ! command -v "$nm_bin" >/dev/null 2>&1; then
    echo "nm was not found: $nm_bin" >&2
    exit 2
fi

# The Buddy page-table experiment owns a 128 KiB static pool but deliberately
# suballocates a single 64 KiB aligned range. Verify the linker kept the symbol
# aligned; this complements the linker-script assertion on the .bss section.
buddy_pool_address="$("$nm_bin" -C -n "$elf_path" | awk 'index($0, "BUDDY_PAGE_TABLE_TEST_MEMORY") { print $1; exit }')"
if [[ -z "$buddy_pool_address" ]]; then
    echo "[FAIL] 64 KiB Buddy page-table test pool symbol is missing from the ELF" >&2
    exit 1
fi
if [[ ! "$buddy_pool_address" =~ ^[[:xdigit:]]+$ || "${buddy_pool_address: -4}" != "0000" ]]; then
    echo "[FAIL] Buddy page-table test pool is not 64 KiB aligned: 0x$buddy_pool_address" >&2
    exit 1
fi
echo "[ OK ] Buddy page-table test pool is 64 KiB aligned (0x$buddy_pool_address)"

program_headers="$($readelf_bin -lW "$elf_path")"

if ! awk '
    /^[[:space:]]*LOAD[[:space:]]/ {
        load_count++
        flags = ""
        for (i = 7; i <= NF; i++) {
            if ($i ~ /^0x/) break
            flags = flags $i
        }
        if (flags ~ /W/ && flags ~ /E/) {
            print "[FAIL] writable+executable PT_LOAD segment: " $0 > "/dev/stderr"
            failed = 1
        }
    }
    END {
        if (load_count == 0) {
            print "[FAIL] ELF contains no PT_LOAD segments" > "/dev/stderr"
            exit 1
        }
        if (failed) exit 1
        print "[ OK ] No writable+executable PT_LOAD segments found (" load_count " PT_LOAD segments checked)"
    }
' <<< "$program_headers"; then
    exit 1
fi
