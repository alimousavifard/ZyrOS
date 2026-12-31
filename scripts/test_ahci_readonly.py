#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-11 (ADR-144): AHCI read-only data path proof.

Boots the serial guest on q35 with a GPT disk attached
to the chipset AHCI controller (ich9-ahci + ide-hd) and
no virtio-blk store. Asserts the boot record
`[INFO] ahci class=ok ... boot=protective-mbr+gpt
writes=refused`, a clean shutdown, and that the disk
image is byte-identical afterwards. A second boot with
no SATA disk asserts the classified no-port path.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import hashlib
import re
from pathlib import Path

from test_install_format import ready_disk
from test_storage_recovery_guest import boot, shutdown

OK = re.compile(
    rb"\[INFO\] ahci class=ok slot=31 function=2 port=\d+ "
    rb"abar=0x[0-9a-f]+ model=.+ capacity_sectors=\d+ "
    rb"boot=protective-mbr\+gpt writes=refused")


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    image = ready_disk()
    disk = build / "ahci-gpt.img"
    disk.write_bytes(image)
    before = hashlib.sha256(image).hexdigest()
    guest = boot(
        build / "zyros.iso", None, build, "ahci-gpt",
        drives=[f"file={disk},format=raw,if=none,id=sata,"
                "cache=writethrough"],
        devices=["ide-hd,drive=sata,bus=ide.0"],
    )
    try:
        log = shutdown(guest, build, "ahci-gpt")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if not OK.search(log):
        raise SystemExit("no ahci ok record in boot log")
    if hashlib.sha256(disk.read_bytes()).hexdigest() != before:
        raise SystemExit("AHCI read-only path changed the disk")
    print("ahci gpt disk: identify + sector classify ok, byte-identical")

    guest = boot(build / "zyros.iso", None, build, "ahci-empty")
    try:
        log = shutdown(guest, build, "ahci-empty")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if b"[INFO] ahci class=no-port writes=refused" not in log:
        raise SystemExit("empty AHCI controller not classified no-port")
    print("ahci empty: no-port classified, clean shutdown")


if __name__ == "__main__":
    main()
