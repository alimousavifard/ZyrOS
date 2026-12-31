#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-18 (ADR-151): store capacity scaling.

1. consent-format a ready disk (64 MiB data partition
   derives the 1024-slot cap), write 20 notes so appends
   pass the legacy 16-slot wrap point;
2. reboot: last note persists, slots=1024 recorded,
   bytes outside headers+slots unchanged;
3. legacy twin: journal headers with a zero capacity
   field mount as exactly 16 slots, never widened.

Not part of CI yet (manual workflow package).
"""
import struct
import zlib
from pathlib import Path

from test_data_store import outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import DATA_FIRST, SUFFIX, header, ready_disk, with_headers


def legacy_header(state, slot):
    sector = bytearray(header(state, slot))
    struct.pack_into("<I", sector, 58, 0)
    struct.pack_into("<I", sector, 508, zlib.crc32(bytes(sector[:508])) & 0xFFFFFFFF)
    return bytes(sector)


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"
    commands = [(consent, b"install: formatted")]
    commands += [(f"write note note-{i}", b"note: stored") for i in range(20)]
    commands += [("read note", b"note: note-19")]
    formatted, _ = run(
        build, "capacity-format", original, commands,
        [b"slots=1024 readback=ok store=mounted-data"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("format writes escaped headers+recorded slots")
    print("format: 1024 slots recorded, 20 notes past legacy wrap")

    again, _ = run(
        build, "capacity-reboot", formatted,
        [("read note", b"note: note-19")],
        [b"[INFO] install-state state=formatted generation=1 identity=match slots=1024",
         b"store=mounted-data"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside recorded slots")
    print("reboot: note-19 persists at recorded capacity")

    legacy = with_headers(original, legacy_header(2, 0), legacy_header(2, 1))
    mounted, _ = run(
        build, "capacity-legacy", legacy,
        [("write note legacy-ok", b"note: stored"),
         ("read note", b"note: legacy-ok")],
        [b"[INFO] install-state state=formatted generation=1 identity=match slots=16",
         b"store=mounted-data"],
    )
    head = (DATA_FIRST + 2) * SECTOR
    tail = (DATA_FIRST + 2 + 16) * SECTOR
    if mounted[:head] != legacy[:head] or mounted[tail:] != legacy[tail:]:
        raise SystemExit("legacy store wrote beyond its 16 slots")
    print("legacy: zero capacity field mounts as 16, never widened")


if __name__ == "__main__":
    main()
