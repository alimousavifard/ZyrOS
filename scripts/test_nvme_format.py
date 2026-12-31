#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-16 (ADR-149): NVMe consent-gated install format.

Boots the serial guest on q35 with the ready
GPT+ESP+bootloader disk on an emulated NVMe controller
and no virtio-blk store:

1. wrong consent suffix: refused, disk byte-identical;
2. exact consent: journal format executes over NVMe
   Write + Flush, only the two header sectors
   and the recorded store slots may change, the store mounts
   in the same boot and note/object writes land inside
   the data partition;
3. reboot: journal `formatted`, store identity reused,
   note/object persist, boot_count increments, and
   only store-slot sectors change;
4. repeat consent on the formatted disk: busy,
   zero writes beyond the boot append.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import hashlib
from pathlib import Path

from test_install_format import DATA_FIRST, SECTOR, SUFFIX, WRONG, ready_disk
from test_storage_recovery_guest import boot, shutdown

HEADER_FIRST = DATA_FIRST
STORE_FIRST = DATA_FIRST + 2
STORE_END = STORE_FIRST + 1024  # STO-18 recorded capacity


def run(build, name, image, commands, markers):
    disk = build / f"nvme-format-{name}.img"
    disk.write_bytes(image)
    guest = boot(
        build / "zyros.iso", None, build, f"nvme-format-{name}",
        drives=[f"file={disk},format=raw,if=none,id=nvme0,"
                "cache=writethrough"],
        devices=["nvme,drive=nvme0,serial=zyros-nvme-1"],
    )
    try:
        for line, reply in commands:
            guest.command(line, reply)
        log = shutdown(guest, build, f"nvme-format-{name}")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    for marker in markers:
        if marker not in log:
            raise SystemExit(f"{name}: missing {marker!r} in guest log")
    return disk.read_bytes(), log


def changed_sectors(before, after):
    return [i for i in range(len(before) // SECTOR)
            if before[i * SECTOR:(i + 1) * SECTOR]
            != after[i * SECTOR:(i + 1) * SECTOR]]


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    refused, _ = run(
        build, "wrong", original,
        [(f"install INSTALL ZYROS {WRONG}", b"install: refused")],
        [b"[INFO] install-plan source=nvme identity=",
         b"execution=consent-gated class=nvme",
         b"[INFO] install-state source=nvme state=none",
         b"writes=consent-gated",
         b"[INFO] install-format result=refused class=consent writes=0"],
    )
    if hashlib.sha256(refused).hexdigest() != \
            hashlib.sha256(original).hexdigest():
        raise SystemExit("wrong suffix changed the NVMe disk")
    print("wrong suffix: refused, NVMe disk byte-identical")

    formatted, _ = run(
        build, "format", original,
        [(consent, b"install: formatted"),
         ("write note hello-nvme", b"note: stored"),
         ("fs put alpha one", b"fs: stored"),
         ("read note", b"note: hello-nvme"),
         ("fs get alpha", b"fs: alpha=one")],
        [b"[INFO] install-format result=formatted generation=1",
         b"readback=ok store=mounted-data"],
    )
    escaped = [i for i in changed_sectors(original, formatted)
               if not HEADER_FIRST <= i < STORE_END]
    if escaped:
        raise SystemExit(f"format writes escaped the window: {escaped}")
    print("format: consent executed over NVMe, store mounted, "
          "note/object written inside the data partition")

    again, log = run(
        build, "reboot", formatted,
        [("read note", b"note: hello-nvme"),
         ("fs get alpha", b"fs: alpha=one"),
         (consent, b"install: busy")],
        [b"[INFO] install-state source=nvme state=formatted",
         b"store=mounted-data",
         b"[INFO] store-identity source=nvme state=reused",
         b"writes=mounted-data",
         b"[INFO] install-format result=refused "
         b"class=already-formatted writes=0"],
    )
    escaped = [i for i in changed_sectors(formatted, again)
               if not STORE_FIRST <= i < STORE_END]
    if escaped:
        raise SystemExit(f"reboot writes escaped store slots: {escaped}")
    if b"boot_count=2" not in log:
        raise SystemExit("boot_count did not increment across NVMe reboot")
    print("reboot: identity reused, note/object persist, "
          "boot_count=2, headers/GPT/ESP untouched")


if __name__ == "__main__":
    main()
