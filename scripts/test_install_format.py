#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-07 (ADR-140): consent-gated journaled format proof.

Boots the production (serial) guest on the ready STO-05
layout (ESP with verified bootloader + one 64 MiB data
partition):

1. wrong consent suffix: refused, disk byte-identical;
2. exact `install INSTALL ZYROS <suffix>`: formatted,
   only the two data-partition header sectors change
   (GPT/ESP/reserved and the rest of the data partition
   byte-identical), a repeat consent is busy;
3. reboot: journal recognised `formatted`, consent busy,
   disk unchanged;
4. crafted intent-only journal (simulated power loss
   after intent A): classified `intent`, consent
   completes it to committed A+B;
5. corrupt header CRC: classified `corrupt`, consent
   busy, disk byte-identical.

Not part of CI yet (guest-proof wiring rides the pending
manual workflow package); run after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_install_format.py
"""
import hashlib
import struct
import zlib
from pathlib import Path

from test_esp_boot_file import BOOT_SIZE, fnv1a64, pe_bytes
from test_gpt_discovery import ESP_GUID, LINUX_DATA_GUID, SECTOR
from test_install_plan import ESP, MIN_DATA, identity, retarget
from test_storage_recovery_guest import boot, shutdown

DATA_FIRST = 18432
CAPACITY = 151552
PARTITIONS = [ESP, (LINUX_DATA_GUID, DATA_FIRST, DATA_FIRST + MIN_DATA - 1, 2)]
IDENTITY = identity(CAPACITY, PARTITIONS)
SUFFIX = f"{IDENTITY & 0xFFFFFFFF:08x}"
WRONG = "00000000" if SUFFIX != "00000000" else "ffffffff"


def header(state, slot, generation=1):
    """Mirror src/install.rs encode_format_header."""
    sector = bytearray(SECTOR)
    sector[0:8] = b"ZYROSDAT"
    struct.pack_into("<H", sector, 8, 1)
    sector[10] = state
    sector[11] = slot
    struct.pack_into("<Q", sector, 12, generation)
    struct.pack_into("<Q", sector, 20, IDENTITY)
    struct.pack_into("<Q", sector, 28, DATA_FIRST)
    struct.pack_into("<Q", sector, 36, DATA_FIRST + MIN_DATA - 1)
    struct.pack_into("<H", sector, 44, 0)
    struct.pack_into("<I", sector, 46, BOOT_SIZE)
    struct.pack_into("<Q", sector, 50, fnv1a64(pe_bytes()))
    struct.pack_into("<I", sector, 58, 1024)  # STO-18 recorded capacity
    struct.pack_into(
        "<I", sector, 508, zlib.crc32(bytes(sector[:508])) & 0xFFFFFFFF)
    return bytes(sector)


def ready_disk():
    return retarget(PARTITIONS, CAPACITY)


def with_headers(image, slot_a=None, slot_b=None):
    disk = bytearray(image)
    if slot_a is not None:
        start = DATA_FIRST * SECTOR
        disk[start:start + SECTOR] = slot_a
    if slot_b is not None:
        start = (DATA_FIRST + 1) * SECTOR
        disk[start:start + SECTOR] = slot_b
    return bytes(disk)


def run(build, name, image, commands, markers, mounted=False):
    disk_path = build / f"install-format-{name}.img"
    disk_path.write_bytes(image)
    guest = boot(build / "zyros.iso", disk_path, build, f"install-{name}")
    try:
        if not mounted:
            guest.command("health", b"health: id=0000000000000000")
        for line, reply in commands:
            guest.command(line, reply)
        log = shutdown(guest, build, f"install-{name}")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    for marker in markers:
        if marker not in log:
            raise SystemExit(f"{name}: missing {marker!r} in guest log")
    if not mounted and b" mount=partitioned " not in log:
        raise SystemExit(f"{name}: store not mounted partitioned")
    return disk_path.read_bytes(), log


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    # Wrong suffix refuses zero-write, exact consent
    # formats, repeat consent is already-formatted busy.
    formatted, _ = run(
        build, "format", original,
        [(f"install INSTALL ZYROS {WRONG}", b"install: refused"),
         (consent, b"install: formatted"),
         (consent, b"install: busy")],
        [b"[INFO] install-state state=none generation=0 identity=match",
         b"[INFO] install-format result=refused class=consent writes=0",
         b"[INFO] install-format result=formatted generation=1",
         b"readback=ok store=mounted-data",
         b"[INFO] install-format result=refused "
         b"class=already-formatted writes=0"],
    )
    head = DATA_FIRST * SECTOR
    tail = (DATA_FIRST + 2) * SECTOR
    if formatted[:head] != original[:head]:
        raise SystemExit("format changed GPT/ESP region")
    if formatted[tail:] != original[tail:]:
        raise SystemExit("format changed data beyond header sectors")
    if formatted[head:head + SECTOR] != header(2, 0):
        raise SystemExit("slot A is not the committed header")
    if formatted[head + SECTOR:tail] != header(2, 1):
        raise SystemExit("slot B is not the committed header")
    print("format: consent-gated, only header sectors changed")

    # Reboot recognises the journal and refuses again.
    again, _ = run(
        build, "reboot", formatted,
        [(consent, b"install: busy")],
        [b"[INFO] install-state state=formatted generation=1 identity=match",
         b"store=mounted-data"],
        mounted=True,
    )
    # STO-08: reboot mounts the store and appends the
    # boot record in slot 0; headers and GPT/ESP and
    # every other sector stay byte-identical.
    slot0 = (DATA_FIRST + 2) * SECTOR
    if again[:slot0] != formatted[:slot0] \
            or again[slot0 + SECTOR:] != formatted[slot0 + SECTOR:]:
        raise SystemExit("reboot changed bytes outside store slot 0")
    print("reboot: formatted recognised, store mounted, boot append in slot 0")

    # Simulated power loss after intent A.
    intent = with_headers(original, slot_a=header(1, 0))
    completed, _ = run(
        build, "intent", intent,
        [(consent, b"install: formatted")],
        [b"[INFO] install-state state=intent generation=1 identity=match",
         b"[INFO] install-format result=formatted generation=1"],
    )
    if completed[head:head + SECTOR] != header(2, 0) \
            or completed[head + SECTOR:tail] != header(2, 1):
        raise SystemExit("intent completion did not commit both slots")
    if completed[:head] != original[:head] or completed[tail:] != original[tail:]:
        raise SystemExit("intent completion changed non-header bytes")
    print("intent: power-loss state completed by consent")

    # Corrupt header blocks every write.
    torn = bytearray(header(2, 1))
    torn[20] ^= 1
    corrupt = with_headers(original, slot_b=bytes(torn))
    after, _ = run(
        build, "corrupt", corrupt,
        [(consent, b"install: busy")],
        [b"[INFO] install-state state=corrupt generation=0 "
         b"identity=unknown slots=0 class=header-crc",
         b"[INFO] install-format result=refused class=header-crc writes=0"],
    )
    if after != corrupt:
        raise SystemExit("corrupt journal disk bytes changed")
    print("corrupt: blocked, disk unchanged")


if __name__ == "__main__":
    main()
