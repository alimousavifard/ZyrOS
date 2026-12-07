#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

elf_path="${1:?usage: check-elf-segments.sh <kernel-elf>}"
readelf_bin="${READELF:-readelf}"

if [[ ! -f "$elf_path" ]]; then
    echo "ELF file not found: $elf_path" >&2
    exit 2
fi
if ! command -v "$readelf_bin" >/dev/null 2>&1; then
    echo "readelf was not found: $readelf_bin" >&2
    exit 2
fi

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
