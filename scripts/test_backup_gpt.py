#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-10 (ADR-143): read-only backup GPT recovery proof.

1. ready disk with a real backup GPT (entries + header at
   the last LBA): consent-format and write a note on the
   primary layout, backup bytes untouched;
2. corrupt primary header CRC twin: boots via the backup
   (`gpt=backup-recovered class=header-crc`), the formatted
   store mounts, the note persists and accepts writes,
   but consent format is refused `class=gpt-recovered`
   zero-write and GPT/ESP/backup bytes stay unchanged;
3. unformatted recovered twin: consent format refused,
   note refused, disk byte-identical;
4. both headers corrupt: existing invalid path, writes
   refused, disk byte-identical.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import struct
import zlib
from pathlib import Path

from test_data_store import outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import CAPACITY, SUFFIX, ready_disk


def with_backup(image):
    """Append the standard backup GPT to a ready disk."""
    disk = bytearray(image)
    array = bytes(disk[2 * SECTOR:34 * SECTOR])
    start = (CAPACITY - 33) * SECTOR
    disk[start:start + len(array)] = array
    header = bytearray(disk[SECTOR:2 * SECTOR])
    struct.pack_into("<Q", header, 24, CAPACITY - 1)
    struct.pack_into("<Q", header, 32, 1)
    struct.pack_into("<Q", header, 72, CAPACITY - 33)
    struct.pack_into("<I", header, 16, 0)
    struct.pack_into(
        "<I", header, 16, zlib.crc32(bytes(header[:92])) & 0xFFFFFFFF)
    disk[(CAPACITY - 1) * SECTOR:CAPACITY * SECTOR] = header
    return bytes(disk)


def corrupt_primary(image):
    disk = bytearray(image)
    disk[SECTOR + 40] ^= 0x01  # first_usable: header CRC breaks
    return bytes(disk)


def corrupt_backup(image):
    disk = bytearray(image)
    disk[(CAPACITY - 1) * SECTOR + 40] ^= 0x01
    return bytes(disk)


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = with_backup(ready_disk())
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "backup-format", original,
        [(consent, b"install: formatted"),
         ("write note before", b"note: stored")],
        [b"[INFO] install-format result=formatted generation=1"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("format writes escaped the store region")
    print("primary layout: formatted, backup GPT untouched")

    recovered_image = corrupt_primary(formatted)
    recovered, _ = run(
        build, "backup-recovered", recovered_image,
        [("read note", b"note: before"),
         ("write note after", b"note: stored"),
         (consent, b"install: busy")],
        [b"gpt=backup-recovered class=header-crc",
         b"[INFO] install-state state=formatted generation=1 "
         b"identity=match slots=1024 store=mounted-data",
         b"[INFO] store-identity state=reused",
         b"[INFO] install-format result=refused "
         b"class=gpt-recovered writes=0"],
    )
    if not outside_store(recovered_image, recovered):
        raise SystemExit("recovered boot changed bytes outside the store")
    print("corrupt primary: backup recovery mounts store, format refused")

    unformatted = corrupt_primary(original)
    refused, _ = run(
        build, "backup-unformatted", unformatted,
        [(consent, b"install: busy"),
         ("write note nope", b"note: refused")],
        [b"gpt=backup-recovered class=header-crc",
         b"[INFO] install-state state=none generation=0 "
         b"identity=match slots=0 store=refused",
         b"[INFO] install-format result=refused "
         b"class=gpt-recovered writes=0"],
    )
    if refused != unformatted:
        raise SystemExit("unformatted recovered disk bytes changed")
    print("unformatted recovered: format refused, byte-identical")

    both = corrupt_backup(unformatted)
    refused, _ = run(
        build, "backup-both-corrupt", both,
        [("write note nope", b"note: refused")],
        [b"[INFO] GPT invalid class=header-crc store=refused"],
    )
    if refused != both:
        raise SystemExit("both-corrupt disk bytes changed")
    print("both corrupt: invalid path, byte-identical")


if __name__ == "__main__":
    main()
