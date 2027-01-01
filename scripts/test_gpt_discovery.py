#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-02 (ADR-135): GPT partition discovery guest proof.

Boots the production (serial) guest with a GPT-partitioned
virtio-blk disk built here with struct/zlib only (no host
partitioning tools). The kernel must report the partitions
read-only, mount the store as `partitioned` (refusing the
raw append-slot store), answer health/device, shut down
cleanly, and leave every disk byte unchanged: no boot
append, no format, no flush side effects on GPT media.

A second boot with a protective MBR but a corrupted GPT
header must also refuse writes (classed invalid record)
and leave the disk unchanged.

Not part of CI yet (guest-proof wiring rides the pending
manual workflow package); run after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_gpt_discovery.py
"""
import hashlib
import struct
import zlib
from pathlib import Path

from test_storage_recovery_guest import boot, shutdown

SECTOR = 512
CAPACITY = 32768  # 16 MiB
ESP_GUID = bytes.fromhex("28732ac11ff8d211ba4b00a0c93ec93b")
LINUX_DATA_GUID = bytes.fromhex("af3dc60f838472478e793d69d8477de4")


def entry(type_guid, first, last, unique):
    data = bytearray(128)
    data[0:16] = type_guid
    data[16] = unique
    struct.pack_into("<QQ", data, 32, first, last)
    return bytes(data)


def gpt_disk(corrupt_header=False):
    disk = bytearray(CAPACITY * SECTOR)
    # Protective MBR.
    disk[446 + 4] = 0xEE
    struct.pack_into("<I", disk, 446 + 8, 1)
    struct.pack_into("<I", disk, 446 + 12, 0xFFFFFFFF)
    disk[510:512] = b"\x55\xaa"
    # Partition entry array at LBA 2: ESP + Linux data.
    array = bytearray(128 * 128)
    array[0:128] = entry(ESP_GUID, 2048, 18431, 1)
    array[128:256] = entry(LINUX_DATA_GUID, 18432, 30719, 2)
    disk[2 * SECTOR:2 * SECTOR + len(array)] = array
    # GPT header at LBA 1.
    header = bytearray(SECTOR)
    header[0:8] = b"EFI PART"
    struct.pack_into("<I", header, 8, 0x00010000)
    struct.pack_into("<I", header, 12, 92)
    struct.pack_into("<Q", header, 24, 1)
    struct.pack_into("<Q", header, 32, CAPACITY - 1)
    struct.pack_into("<Q", header, 40, 2048)
    struct.pack_into("<Q", header, 48, CAPACITY - 34)
    header[56:72] = bytes(range(0xA0, 0xB0))  # disk GUID
    struct.pack_into("<Q", header, 72, 2)
    struct.pack_into("<I", header, 80, 128)
    struct.pack_into("<I", header, 84, 128)
    struct.pack_into("<I", header, 88, zlib.crc32(bytes(array)) & 0xFFFFFFFF)
    if corrupt_header:
        header[40] ^= 1  # break header CRC coverage
    struct.pack_into(
        "<I", header, 16, zlib.crc32(bytes(header[:92])) & 0xFFFFFFFF)
    if corrupt_header:
        # Re-corrupt after CRC so validation must reject.
        header[40] ^= 1
    disk[SECTOR:2 * SECTOR] = header
    return bytes(disk)


def exercise(build, name, image, markers):
    disk_path = build / f"gpt-{name}.img"
    disk_path.write_bytes(image)
    before = hashlib.sha256(image).hexdigest()
    guest = boot(build / "zyros.iso", disk_path, build, f"gpt-{name}")
    try:
        guest.command("health", b"health: id=0000000000000000")
        guest.command("device", b"blk:degraded")
        guest.command("write note hello", b"note: refused")
        log = shutdown(guest, build, f"gpt-{name}")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    for marker in markers:
        if marker not in log:
            raise SystemExit(f"{name}: missing {marker!r} in guest log")
    if b" mount=partitioned " not in log:
        raise SystemExit(f"{name}: store not mounted partitioned")
    # STO-20: the power-stop flush record and the
    # refused-write record are accounting only; a real
    # store write carries seq= and a real flush is not
    # class=power-stop.
    if b"[RT-STORE-WRITE] seq=" in log or (
            b"[RT-STORE-FLUSH]" in log
            and b"[RT-STORE-FLUSH] seq=0 boot_count=0 "
                b"class=power-stop" not in log):
        raise SystemExit(f"{name}: store write/flush reached GPT disk")
    after = hashlib.sha256(disk_path.read_bytes()).hexdigest()
    if after != before:
        raise SystemExit(f"{name}: GPT disk bytes changed during boot")
    print(f"{name}: GPT discovery read-only, disk unchanged, clean shutdown")


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    exercise(
        build, "valid", gpt_disk(),
        [b"[INFO] GPT partitions=2 p0=esp:2048-18431 "
         b"p1=data:18432-30719 store=refused"],
    )
    exercise(
        build, "invalid", gpt_disk(corrupt_header=True),
        [b"[INFO] GPT invalid class=header-crc store=refused"],
    )


if __name__ == "__main__":
    main()
