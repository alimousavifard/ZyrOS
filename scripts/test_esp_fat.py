#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-03 (ADR-136): ESP/FAT read-only inspection guest proof.

Boots the production (serial) guest with the STO-02 GPT disk
whose ESP carries a minimal FAT32 image built here with
struct only: BPB, two FATs, and a root directory with a
volume label, one LFN entry, an EFI directory, BOOTX64.EFI
and README.TXT. The kernel must report the bounded ESP
record, keep the store `partitioned`, answer health/device,
shut down cleanly, and leave every disk byte unchanged.

A second boot with a corrupted BPB (1024-byte sectors) must
report the classed refusal and also leave the disk unchanged.

Not part of CI yet (guest-proof wiring rides the pending
manual workflow package); run after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_esp_fat.py
"""
import hashlib
import struct
from pathlib import Path

from test_gpt_discovery import SECTOR, gpt_disk
from test_storage_recovery_guest import boot, shutdown

ESP_FIRST = 2048
ESP_SECTORS = 18431 - 2048 + 1
RESERVED = 32
FAT_SECTORS = 128
DATA_START = RESERVED + 2 * FAT_SECTORS


def dir_entry(name, attr, cluster, size):
    entry = bytearray(32)
    entry[0:11] = name
    entry[11] = attr
    struct.pack_into("<H", entry, 20, cluster >> 16)
    struct.pack_into("<H", entry, 26, cluster & 0xFFFF)
    struct.pack_into("<I", entry, 28, size)
    return bytes(entry)


def esp_fat_disk(corrupt_bpb=False):
    disk = bytearray(gpt_disk())
    esp = ESP_FIRST * SECTOR
    # FAT32 boot sector.
    boot_sector = bytearray(SECTOR)
    boot_sector[0:3] = b"\xeb\x58\x90"
    boot_sector[3:11] = b"ZYROS   "
    struct.pack_into("<H", boot_sector, 11, 1024 if corrupt_bpb else 512)
    boot_sector[13] = 1  # sectors per cluster
    struct.pack_into("<H", boot_sector, 14, RESERVED)
    boot_sector[16] = 2  # FATs
    boot_sector[21] = 0xF8  # media
    struct.pack_into("<I", boot_sector, 32, ESP_SECTORS)
    struct.pack_into("<I", boot_sector, 36, FAT_SECTORS)
    struct.pack_into("<I", boot_sector, 44, 2)  # root cluster
    struct.pack_into("<H", boot_sector, 48, 1)  # FSInfo
    struct.pack_into("<H", boot_sector, 50, 6)  # backup boot
    boot_sector[510:512] = b"\x55\xaa"
    disk[esp:esp + SECTOR] = boot_sector
    # Both FATs: reserved entries + root cluster EOC.
    fat = bytearray(FAT_SECTORS * SECTOR)
    struct.pack_into("<III", fat, 0, 0x0FFFFFF8, 0xFFFFFFFF, 0x0FFFFFFF)
    for index in range(2):
        start = esp + (RESERVED + index * FAT_SECTORS) * SECTOR
        disk[start:start + len(fat)] = fat
    # Root directory at cluster 2.
    root = bytearray(SECTOR)
    entries = [
        dir_entry(b"ZYROS      ", 0x08, 0, 0),          # volume label
        dir_entry(b"\x41\x00B\x00O\x00O\x00T\x00\x00", 0x0F, 0, 0),  # LFN
        dir_entry(b"EFI        ", 0x10, 3, 0),
        dir_entry(b"BOOTX64 EFI", 0x20, 4, 1234),
        dir_entry(b"README  TXT", 0x20, 5, 42),
    ]
    for index, entry in enumerate(entries):
        root[index * 32:(index + 1) * 32] = entry
    start = esp + DATA_START * SECTOR
    disk[start:start + SECTOR] = root
    return bytes(disk)


def exercise(build, name, image, markers):
    disk_path = build / f"esp-{name}.img"
    disk_path.write_bytes(image)
    before = hashlib.sha256(image).hexdigest()
    guest = boot(build / "zyros.iso", disk_path, build, f"esp-{name}")
    try:
        guest.command("health", b"health: id=0000000000000000")
        guest.command("device", b"blk:degraded")
        guest.command("write note hello", b"note: refused")
        log = shutdown(guest, build, f"esp-{name}")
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
    print(f"{name}: ESP/FAT inspection read-only, disk unchanged, clean shutdown")


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    exercise(
        build, "valid", esp_fat_disk(),
        [b"[INFO] GPT partitions=2 p0=esp:2048-18431 "
         b"p1=data:18432-30719 store=refused",
         b"[INFO] ESP p0 fat32 cluster_sectors=1 root_entries=3 "
         b"dirs=1 lfn=1 EFI:dir:0 BOOTX64.EFI:file:1234 "
         b"README.TXT:file:42 store=refused"],
    )
    exercise(
        build, "invalid", esp_fat_disk(corrupt_bpb=True),
        [b"[INFO] ESP p0 invalid class=sector-size store=refused"],
    )


if __name__ == "__main__":
    main()
