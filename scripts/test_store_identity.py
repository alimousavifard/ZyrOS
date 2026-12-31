#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-09 (ADR-142): store identity provisioning proof.

1. consent-format, reboot with no writes in between:
   first boot provisions the plan identity as the store
   (node) identity, boot_count=1;
2. reboot again: identity reused verbatim, boot_count=2,
   GPT/ESP/journal headers unchanged;
3. torn provision twin (only slot corrupt): re-provisions
   the same identity instead of minting a second one;
4. mismatch twin (valid record, foreign identity):
   classified mismatch, writes refused, disk unchanged
   outside the boot-append-free store region;
5. duplicate twin (two valid identities): classified
   duplicate, writes refused.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import struct
import zlib
from pathlib import Path

from test_data_store import STORE_FIRST, outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import IDENTITY, SUFFIX, ready_disk

ID_HEX = f"0x{IDENTITY:016x}".encode()


def record_sector(seq, boot_count, node_id):
    """Mirror src/storage.rs encode_record (v2, no note)."""
    sector = bytearray(SECTOR)
    sector[0:8] = b"ZYROSFS1"
    struct.pack_into("<I", sector, 8, 2)
    struct.pack_into("<Q", sector, 16, seq)
    struct.pack_into("<Q", sector, 24, boot_count)
    struct.pack_into("<Q", sector, 100, node_id)
    crc = zlib.crc32(bytes(sector[:96]) + bytes(sector[100:])) & 0xFFFFFFFF
    struct.pack_into("<I", sector, 96, crc)
    return bytes(sector)


def with_slot(image, slot, sector):
    disk = bytearray(image)
    start = (STORE_FIRST + slot) * SECTOR
    disk[start:start + SECTOR] = sector
    return bytes(disk)


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "identity-format", original,
        [(consent, b"install: formatted")],
        [b"store=mounted-data store-identity=provisioned"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("format writes escaped the store region")
    print("format: store identity provisioned in the format boot")

    provisioned, log = run(
        build, "identity-provision", formatted,
        [("write note first", b"note: stored"),
         ("read note", b"note: first")],
        [b"[INFO] store-identity state=provisioned identity=" + ID_HEX,
         b"[RT-NODE-ID] id=" + ID_HEX + b" boot_count=1"],
    )
    if not outside_store(formatted, provisioned):
        raise SystemExit("provision writes escaped the store region")
    print("first boot: plan identity provisioned, boot_count=1")

    reused, _ = run(
        build, "identity-reuse", provisioned,
        [("read note", b"note: first")],
        [b"[INFO] store-identity state=reused identity=" + ID_HEX,
         b"[RT-NODE-ID] id=" + ID_HEX + b" boot_count=2",
         b"mount=healthy"],
    )
    if not outside_store(provisioned, reused):
        raise SystemExit("reuse boot changed bytes outside the store")
    print("second boot: identity reused, boot_count=2")

    torn_sector = bytearray(record_sector(1, 1, IDENTITY))
    torn_sector[40] ^= 0xFF
    torn = with_slot(formatted, 0, bytes(torn_sector))
    recovered, _ = run(
        build, "identity-torn", torn,
        [("write note back", b"note: stored")],
        [b"[INFO] store-identity state=provisioned identity=" + ID_HEX,
         b"[RT-NODE-ID] id=" + ID_HEX + b" boot_count=1"],
    )
    if not outside_store(torn, recovered):
        raise SystemExit("torn recovery escaped the store region")
    print("torn provision: same identity re-provisioned")

    foreign = with_slot(formatted, 0, record_sector(1, 1, IDENTITY ^ 1))
    refused, _ = run(
        build, "identity-mismatch", foreign,
        [("write note nope", b"note: refused"),
         ("fs put alpha one", b"fs: refused")],
        [b"[INFO] store-identity state=mismatch identity=" + ID_HEX,
         b"store=refused",
         b" mount=read-only "],
    )
    if refused != foreign:
        raise SystemExit("mismatch twin disk bytes changed")
    print("mismatch: fail closed, disk byte-identical")

    duplicate = with_slot(foreign, 1, record_sector(2, 2, IDENTITY))
    refused, _ = run(
        build, "identity-duplicate", duplicate,
        [("write note nope", b"note: refused")],
        [b"[INFO] store-identity state=duplicate identity=" + ID_HEX,
         b"store=refused"],
    )
    if refused != duplicate:
        raise SystemExit("duplicate twin disk bytes changed")
    print("duplicate: fail closed, disk byte-identical")


if __name__ == "__main__":
    main()
