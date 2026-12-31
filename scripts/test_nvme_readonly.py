#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-13/14 (ADR-146/147): NVMe read-only proofs.

Boots the serial guest on q35 with a GPT+ESP+bootloader
disk attached to an emulated NVMe controller and no
virtio-blk store. Asserts the NVMe ok record (model,
serial, capacity, protective-mbr+gpt classification,
read count), GPT/ESP/boot/install-plan discovery
records with `source=nvme` and a ready plan refused
`class=nvme-readonly`, that the exact consent command
is refused zero-write, a clean shutdown, and that the
disk image is byte-identical afterwards. A corrupt
twin (primary and backup GPT headers damaged) asserts
the classified invalid record; a boot with no NVMe
device asserts the classified absent path.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import hashlib
import re
from pathlib import Path

from test_install_format import SECTOR, SUFFIX, ready_disk
from test_storage_recovery_guest import boot, shutdown

OK = re.compile(
    rb"\[INFO\] nvme class=ok slot=\d+ function=\d+ "
    rb"bar0=0x[0-9a-f]+ model=.+ serial=.+ "
    rb"capacity_sectors=\d+ boot=protective-mbr\+gpt "
    rb"reads=\d+ writes=refused")

READY_MARKERS = [
    b"[INFO] GPT source=nvme partitions=2 ",
    b"store=refused class=nvme-readonly",
    b"[INFO] ESP source=nvme p0 fat32 ",
    b"[INFO] ESP source=nvme boot EFI/BOOT/BOOTX64.EFI ",
    b"pe=ok machine=x86_64 subsystem=efi-app",
    b"[INFO] install-plan source=nvme identity=",
    b"ready=1 confirm=" + SUFFIX.encode(),
    b"execution=refused class=nvme-readonly store=refused",
    b"[INFO] install-format result=refused "
    b"class=nvme-readonly writes=0",
]


def run_nvme(build, name, image, commands=()):
    disk = build / f"{name}.img"
    disk.write_bytes(image)
    before = hashlib.sha256(image).hexdigest()
    guest = boot(
        build / "zyros.iso", None, build, name,
        drives=[f"file={disk},format=raw,if=none,id=nvme0,"
                "cache=writethrough"],
        devices=["nvme,drive=nvme0,serial=zyros-nvme-1"],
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
        raise SystemExit(f"{name}: NVMe read-only path changed the disk")
    return log


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    image = ready_disk()
    log = run_nvme(
        build, "nvme-gpt", image,
        commands=[(f"install INSTALL ZYROS {SUFFIX}",
                   b"install: refused")],
    )
    if not OK.search(log):
        raise SystemExit("no nvme ok record in boot log")
    for marker in READY_MARKERS:
        if marker not in log:
            raise SystemExit(f"missing NVMe discovery marker {marker!r}")
    print("nvme gpt disk: discovery ready plan, consent "
          "refused nvme-readonly, byte-identical")

    # Corrupt twin: damage primary (LBA 1) and backup
    # (last LBA) GPT header CRCs; discovery must
    # classify invalid and stay byte-identical.
    corrupt = bytearray(image)
    corrupt[SECTOR + 16] ^= 0xFF
    corrupt[len(corrupt) - SECTOR + 16] ^= 0xFF
    log = run_nvme(build, "nvme-corrupt", bytes(corrupt))
    if b"[INFO] GPT source=nvme invalid class=" not in log:
        raise SystemExit("corrupt NVMe GPT not classified invalid")
    if b"install-plan source=nvme" in log:
        raise SystemExit("corrupt NVMe GPT produced an install plan")
    print("nvme corrupt twin: GPT invalid classified, byte-identical")

    guest = boot(build / "zyros.iso", None, build, "nvme-absent")
    try:
        log = shutdown(guest, build, "nvme-absent")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if b"[INFO] nvme class=absent writes=refused" not in log:
        raise SystemExit("absent NVMe not classified absent")
    print("nvme absent: classified, clean shutdown")


if __name__ == "__main__":
    main()
