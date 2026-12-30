#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-05/06 (ADR-138/139): target identity + install plan proof.

Boots the production (serial) guest with GPT disks whose ESP
carries the verified STO-04 bootloader, retargeted here to
three layouts: ESP + one 64 MiB data partition (ready
ready plan with the identity digest and confirmation
suffix computed below), ESP only (`no-data-partition`), ESP + two eligible data
partitions (`multiple-data-candidates`), ESP + data +
three reserved partitions (five partitions, ready: the
STO-06 streaming builder counts every entry and reserved
MSR/BIOS-boot partitions neither block nor target), the
same five with an unknown fifth partition
(`unknown-partition`), and ESP as the fifth entry after
four reserved partitions (ready, ESP found beyond the
bounded report). Every boot must keep the store
`partitioned`, answer health/device, refuse writes, shut
down cleanly, and leave every disk byte unchanged: no
consent line is sent, so nothing executes.

Not part of CI yet (guest-proof wiring rides the pending
manual workflow package); run after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_install_plan.py
"""
import struct
import zlib
from pathlib import Path

from test_esp_boot_file import BOOT_SIZE, boot_disk, fnv1a64, pe_bytes
from test_esp_fat import exercise
from test_gpt_discovery import ESP_GUID, LINUX_DATA_GUID, SECTOR, entry

DISK_GUID = bytes(range(0xA0, 0xB0))
MSR_GUID = bytes.fromhex("16e3c9e35c0bb84d817df92df00215ae")
BIOS_BOOT_GUID = bytes.fromhex("4861682149646e6f744e656564454649")
UNKNOWN_GUID = bytes([0x77]) * 16
ESP = (ESP_GUID, 2048, 18431, 1)
MIN_DATA = 131072  # 64 MiB in sectors


def retarget(partitions, capacity):
    """Rebuild GPT structures of the STO-04 disk for a layout."""
    disk = bytearray(boot_disk())
    if len(disk) < capacity * SECTOR:
        disk.extend(bytes(capacity * SECTOR - len(disk)))
    array = bytearray(128 * 128)
    for index, (type_guid, first, last, unique) in enumerate(partitions):
        array[index * 128:(index + 1) * 128] = entry(
            type_guid, first, last, unique)
    disk[2 * SECTOR:2 * SECTOR + len(array)] = array
    header = bytearray(SECTOR)
    header[0:8] = b"EFI PART"
    struct.pack_into("<I", header, 8, 0x00010000)
    struct.pack_into("<I", header, 12, 92)
    struct.pack_into("<Q", header, 24, 1)
    struct.pack_into("<Q", header, 32, capacity - 1)
    struct.pack_into("<Q", header, 40, 2048)
    struct.pack_into("<Q", header, 48, capacity - 34)
    header[56:72] = DISK_GUID
    struct.pack_into("<Q", header, 72, 2)
    struct.pack_into("<I", header, 80, 128)
    struct.pack_into("<I", header, 84, 128)
    struct.pack_into("<I", header, 88, zlib.crc32(bytes(array)) & 0xFFFFFFFF)
    struct.pack_into(
        "<I", header, 16, zlib.crc32(bytes(header[:92])) & 0xFFFFFFFF)
    disk[SECTOR:2 * SECTOR] = header
    return bytes(disk[:capacity * SECTOR])


def identity(capacity, partitions):
    """Mirror src/install.rs canonical FNV-1a identity."""
    # Identity v2 (STO-06): count after the tuples so the
    # kernel can stream entries before the used count is
    # known.
    data = bytearray(b"zyros-install-plan-v2\0")
    data += struct.pack("<Q", capacity)
    data += DISK_GUID
    for index, (type_guid, first, last, unique) in enumerate(partitions):
        if type_guid == ESP_GUID:
            class_code = 1
        elif type_guid == LINUX_DATA_GUID:
            class_code = 2
        elif type_guid in (MSR_GUID, BIOS_BOOT_GUID):
            class_code = 4
        else:
            class_code = 3
        data += struct.pack("<H", index)
        data += bytes([class_code])
        data += struct.pack("<QQ", first, last)
        data += type_guid
        data += bytes([unique]) + bytes(15)
    data += struct.pack("<H", len(partitions))
    data += bytes([1, 1])  # fat_ok, verified
    data += struct.pack("<I", BOOT_SIZE)
    data += struct.pack("<Q", fnv1a64(pe_bytes()))
    return fnv1a64(bytes(data))


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    data = (LINUX_DATA_GUID, 18432, 18432 + MIN_DATA - 1, 2)
    capacity = 151552
    digest = identity(capacity, [ESP, data])
    exercise(
        build, "plan-ready", retarget([ESP, data], capacity),
        [f"[INFO] install-plan identity=0x{digest:016x} "
         f"partitions=2 reserved=0 esp=p0:16384 data=p1:{MIN_DATA} ready=1 "
         "steps=verify-identity,preserve-esp,format-data,"
         "write-store-identity,verify-readback "
         f"confirm={digest & 0xFFFFFFFF:08x} "
         "execution=consent-gated store=refused".encode()],
    )
    exercise(
        build, "plan-no-data", retarget([ESP], 32768),
        [b"ready=0 blockers=no-data-partition confirm=none "
         b"execution=consent-gated store=refused"],
    )
    second = (LINUX_DATA_GUID, 18432 + MIN_DATA,
              18432 + 2 * MIN_DATA - 1, 3)
    exercise(
        build, "plan-multiple", retarget([ESP, data, second], 282624),
        [b"ready=0 blockers=multiple-data-candidates confirm=none "
         b"execution=consent-gated store=refused"],
    )
    # STO-06: five partitions, three of them reserved.
    tail = 18432 + MIN_DATA
    reserved = [
        (MSR_GUID, tail, tail + 2047, 3),
        (BIOS_BOOT_GUID, tail + 2048, tail + 4095, 4),
        (MSR_GUID, tail + 4096, tail + 6143, 5),
    ]
    five = [ESP, data] + reserved
    five_capacity = tail + 8192
    digest5 = identity(five_capacity, five)
    exercise(
        build, "plan-five-reserved", retarget(five, five_capacity),
        [f"[INFO] install-plan identity=0x{digest5:016x} "
         f"partitions=5 reserved=3 esp=p0:16384 data=p1:{MIN_DATA} ready=1 "
         "steps=verify-identity,preserve-esp,format-data,"
         "write-store-identity,verify-readback "
         f"confirm={digest5 & 0xFFFFFFFF:08x} "
         "execution=consent-gated store=refused".encode()],
    )
    unknown_five = five[:4] + [(UNKNOWN_GUID, tail + 4096, tail + 6143, 5)]
    exercise(
        build, "plan-five-unknown", retarget(unknown_five, five_capacity),
        [b"partitions=5 reserved=2 esp=p0:16384",
         b"ready=0 blockers=unknown-partition confirm=none "
         b"execution=consent-gated store=refused"],
    )
    # ESP as fifth entry: beyond the four-partition
    # report, still inspected and verified.
    late = [
        (MSR_GUID, tail, tail + 2047, 1),
        (BIOS_BOOT_GUID, tail + 2048, tail + 4095, 2),
        (MSR_GUID, tail + 4096, tail + 6143, 3),
        (BIOS_BOOT_GUID, tail + 6144, tail + 8191, 4),
        (ESP_GUID, 2048, 18431, 5),
        (LINUX_DATA_GUID, 18432, 18432 + MIN_DATA - 1, 6),
    ]
    late_capacity = tail + 12288
    digest_late = identity(late_capacity, late)
    exercise(
        build, "plan-late-esp", retarget(late, late_capacity),
        [b"[INFO] ESP p4 fat32",
         f"[INFO] install-plan identity=0x{digest_late:016x} "
         f"partitions=6 reserved=4 esp=p4:16384 data=p5:{MIN_DATA} ready=1 "
         "steps=verify-identity,preserve-esp,format-data,"
         "write-store-identity,verify-readback "
         f"confirm={digest_late & 0xFFFFFFFF:08x} "
         "execution=consent-gated store=refused".encode()],
    )


if __name__ == "__main__":
    main()
