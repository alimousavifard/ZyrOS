#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-04 (ADR-137): ESP bootloader verification guest proof.

Boots the production (serial) guest with a GPT disk whose ESP
carries EFI/BOOT/BOOTX64.EFI: a synthetic minimal PE32+ EFI
application spanning three clusters, built here with struct
only. The kernel must report the bounded boot record with the
FNV-1a digest computed below, keep the store `partitioned`,
answer health/device, shut down cleanly, and leave every disk
byte unchanged.

Twins: a BOOT directory without the file must report
`class=not-found`, and a corrupted MZ magic must report
`class=bad-pe-magic`; both disks also stay byte-identical.

Not part of CI yet (guest-proof wiring rides the pending
manual workflow package); run after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_esp_boot_file.py
"""
import struct
from pathlib import Path

from test_esp_fat import DATA_START, ESP_FIRST, FAT_SECTORS, RESERVED, dir_entry, esp_fat_disk, exercise
from test_gpt_discovery import SECTOR

BOOT_SIZE = 1500  # three 512-byte clusters: 5 -> 6 -> 7


def pe_bytes(corrupt_magic=False):
    image = bytearray(BOOT_SIZE)
    for index in range(BOOT_SIZE):
        image[index] = (index * 31 + 7) & 0xFF
    image[0:2] = b"ZZ" if corrupt_magic else b"MZ"
    struct.pack_into("<I", image, 0x3C, 128)          # e_lfanew
    image[128:132] = b"PE\0\0"
    struct.pack_into("<H", image, 132, 0x8664)        # machine x86-64
    struct.pack_into("<H", image, 134, 2)             # sections
    struct.pack_into("<H", image, 148, 240)           # optional header size
    struct.pack_into("<H", image, 152, 0x20B)         # PE32+
    struct.pack_into("<I", image, 152 + 56, 8192)     # size_of_image
    struct.pack_into("<H", image, 152 + 68, 10)       # subsystem EFI app
    return bytes(image)


def fnv1a64(data):
    digest = 0xCBF29CE484222325
    for byte in data:
        digest ^= byte
        digest = (digest * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return digest


def cluster_sector(cluster):
    return ESP_FIRST + DATA_START + (cluster - 2)


def write_cluster(disk, cluster, payload):
    start = cluster_sector(cluster) * SECTOR
    disk[start:start + len(payload)] = payload


def boot_disk(variant="valid"):
    disk = bytearray(esp_fat_disk())
    esp = ESP_FIRST * SECTOR
    # FATs: root/EFI/BOOT/README single-cluster EOC, file 5->6->7 EOC.
    fat = bytearray(FAT_SECTORS * SECTOR)
    entries = [0x0FFFFFF8, 0xFFFFFFFF, 0x0FFFFFFF, 0x0FFFFFFF,
               0x0FFFFFFF, 6, 7, 0x0FFFFFFF, 0x0FFFFFFF]
    struct.pack_into(f"<{len(entries)}I", fat, 0, *entries)
    for index in range(2):
        start = esp + (RESERVED + index * FAT_SECTORS) * SECTOR
        disk[start:start + len(fat)] = fat
    # Root (cluster 2): label, LFN, EFI dir, README.
    root = bytearray(SECTOR)
    root_entries = [
        dir_entry(b"ZYROS      ", 0x08, 0, 0),
        dir_entry(b"\x41\x00B\x00O\x00O\x00T\x00\x00", 0x0F, 0, 0),
        dir_entry(b"EFI        ", 0x10, 3, 0),
        dir_entry(b"README  TXT", 0x20, 8, 42),
    ]
    for index, entry in enumerate(root_entries):
        root[index * 32:(index + 1) * 32] = entry
    write_cluster(disk, 2, bytes(root))
    # EFI (cluster 3): dot entries + BOOT dir.
    efi = bytearray(SECTOR)
    for index, entry in enumerate([
        dir_entry(b".          ", 0x10, 3, 0),
        dir_entry(b"..         ", 0x10, 2, 0),
        dir_entry(b"BOOT       ", 0x10, 4, 0),
    ]):
        efi[index * 32:(index + 1) * 32] = entry
    write_cluster(disk, 3, bytes(efi))
    # BOOT (cluster 4): dot entries + the loader (unless missing).
    boot = bytearray(SECTOR)
    boot_entries = [
        dir_entry(b".          ", 0x10, 4, 0),
        dir_entry(b"..         ", 0x10, 3, 0),
    ]
    if variant != "missing":
        boot_entries.append(dir_entry(b"BOOTX64 EFI", 0x20, 5, BOOT_SIZE))
    for index, entry in enumerate(boot_entries):
        boot[index * 32:(index + 1) * 32] = entry
    write_cluster(disk, 4, bytes(boot))
    # Loader bytes across clusters 5..7.
    write_cluster(disk, 5, pe_bytes(corrupt_magic=variant == "corrupt"))
    return bytes(disk)


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    digest = fnv1a64(pe_bytes())
    exercise(
        build, "boot-valid", boot_disk(),
        [b"[INFO] ESP p0 fat32 cluster_sectors=1 root_entries=2 "
         b"dirs=1 lfn=1 EFI:dir:0 README.TXT:file:42 store=refused",
         f"[INFO] ESP boot EFI/BOOT/BOOTX64.EFI size={BOOT_SIZE} "
         f"fnv1a64=0x{digest:016x} pe=ok machine=x86_64 "
         "subsystem=efi-app sections=2 store=refused".encode()],
    )
    exercise(
        build, "boot-missing", boot_disk("missing"),
        [b"[INFO] ESP boot invalid class=not-found store=refused"],
    )
    exercise(
        build, "boot-corrupt", boot_disk("corrupt"),
        [b"[INFO] ESP boot invalid class=bad-pe-magic store=refused"],
    )


if __name__ == "__main__":
    main()
