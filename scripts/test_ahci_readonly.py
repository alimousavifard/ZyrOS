#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-11/12 (ADR-144/145): AHCI discovery proofs.

Boots the serial guest on q35 with a GPT+ESP+bootloader
disk attached to the chipset AHCI controller (ich9-ahci
+ ide-hd) and no virtio-blk store. Asserts the AHCI ok
record, GPT/ESP/boot/install-plan discovery records
with `source=ahci` and a ready consent-gated plan
(STO-15/ADR-148 execution is proven separately in
test_ahci_format.py), that a wrong consent suffix is
refused zero-write, a clean shutdown, and that the
disk image is byte-identical afterwards. A corrupt
twin (primary and backup GPT headers damaged) asserts
the classified invalid record; a second boot with no
SATA disk asserts the classified no-port path.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import hashlib
import re
from pathlib import Path

from test_install_format import SECTOR, SUFFIX, WRONG, ready_disk
from test_storage_recovery_guest import boot, shutdown

OK = re.compile(
    rb"\[INFO\] ahci class=ok slot=31 function=2 port=\d+ "
    rb"abar=0x[0-9a-f]+ model=.+ capacity_sectors=\d+ "
    rb"boot=protective-mbr\+gpt reads=\d+ writes=consent-gated")

READY_MARKERS = [
    b"[INFO] GPT source=ahci partitions=2 ",
    b"store=refused class=ahci",
    b"[INFO] ESP source=ahci p0 fat32 ",
    b"[INFO] ESP source=ahci boot EFI/BOOT/BOOTX64.EFI ",
    b"pe=ok machine=x86_64 subsystem=efi-app",
    b"[INFO] install-plan source=ahci identity=",
    b"ready=1 confirm=" + SUFFIX.encode(),
    b"execution=consent-gated class=ahci store=refused",
    b"[INFO] install-format result=refused class=consent writes=0",
]


def run_ahci(build, name, image, commands=()):
    disk = build / f"{name}.img"
    disk.write_bytes(image)
    before = hashlib.sha256(image).hexdigest()
    guest = boot(
        build / "zyros.iso", None, build, name,
        drives=[f"file={disk},format=raw,if=none,id=sata,"
                "cache=writethrough"],
        devices=["ide-hd,drive=sata,bus=ide.0"],
    )
    try:
        for line, reply in commands:
            guest.command(line, reply)
        log = shutdown(guest, build, name)
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if hashlib.sha256(disk.read_bytes()).hexdigest() != before:
        raise SystemExit(f"{name}: AHCI discovery path changed the disk")
    return log


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    image = ready_disk()
    log = run_ahci(
        build, "ahci-gpt", image,
        commands=[(f"install INSTALL ZYROS {WRONG}",
                   b"install: refused")],
    )
    if not OK.search(log):
        raise SystemExit("no ahci ok record in boot log")
    for marker in READY_MARKERS:
        if marker not in log:
            raise SystemExit(f"missing AHCI discovery marker {marker!r}")
    print("ahci gpt disk: discovery ready consent-gated plan, "
          "wrong suffix refused, byte-identical")

    # Corrupt twin: damage primary (LBA 1) and backup
    # (last LBA) GPT header CRCs; discovery must
    # classify invalid and stay byte-identical.
    corrupt = bytearray(image)
    corrupt[SECTOR + 16] ^= 0xFF
    corrupt[len(corrupt) - SECTOR + 16] ^= 0xFF
    log = run_ahci(build, "ahci-corrupt", bytes(corrupt))
    if b"[INFO] GPT source=ahci invalid class=" not in log:
        raise SystemExit("corrupt AHCI GPT not classified invalid")
    if b"install-plan source=ahci" in log:
        raise SystemExit("corrupt AHCI GPT produced an install plan")
    print("ahci corrupt twin: GPT invalid classified, byte-identical")

    guest = boot(build / "zyros.iso", None, build, "ahci-empty")
    try:
        log = shutdown(guest, build, "ahci-empty")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    # The boot CD-ROM sits on the chipset AHCI as ATAPI,
    # so the empty boot classifies not-ata (no ATA disk);
    # no-port is the same outcome without the CD-ROM.
    if (b"[INFO] ahci class=no-port writes=refused" not in log
            and b"[INFO] ahci class=not-ata writes=refused" not in log):
        raise SystemExit("empty AHCI controller not classified")
    print("ahci empty: classified, clean shutdown")


if __name__ == "__main__":
    main()
