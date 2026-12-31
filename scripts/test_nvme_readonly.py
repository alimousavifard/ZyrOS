#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-13 (ADR-146): NVMe read-only proof.

Boots the serial guest on q35 with a GPT disk attached
to an emulated NVMe controller and no virtio-blk
store. Asserts the NVMe ok record (model, serial,
capacity, protective-mbr+gpt classification), a clean
shutdown, and that the disk image is byte-identical
afterwards. A second boot with no NVMe device asserts
the classified absent path.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import hashlib
import re
from pathlib import Path

from test_install_format import ready_disk
from test_storage_recovery_guest import boot, shutdown

OK = re.compile(
    rb"\[INFO\] nvme class=ok slot=\d+ function=\d+ "
    rb"bar0=0x[0-9a-f]+ model=.+ serial=.+ "
    rb"capacity_sectors=\d+ boot=protective-mbr\+gpt "
    rb"writes=refused")


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    image = ready_disk()
    disk = build / "nvme-gpt.img"
    disk.write_bytes(image)
    before = hashlib.sha256(image).hexdigest()
    guest = boot(
        build / "zyros.iso", None, build, "nvme-gpt",
        drives=[f"file={disk},format=raw,if=none,id=nvme0,"
                "cache=writethrough"],
        devices=["nvme,drive=nvme0,serial=zyros-nvme-1"],
    )
    try:
        log = shutdown(guest, build, "nvme-gpt")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if not OK.search(log):
        raise SystemExit("no nvme ok record in boot log")
    if hashlib.sha256(disk.read_bytes()).hexdigest() != before:
        raise SystemExit("NVMe read-only path changed the disk")
    print("nvme gpt disk: identify + sector classify ok, "
          "byte-identical")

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
