#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""q35 PCI discovery smoke test. No NVMe namespace or writable data drive."""
from pathlib import Path
import re

from test_storage_recovery_guest import boot, shutdown


def exercise(build, name, devices, expected):
    guest = boot(build / "zyros.iso", None, build, name, devices=devices)
    try:
        guest.command("device", b"blk:absent")
        log = shutdown(guest, build, name)
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    summaries = re.findall(rb"\[INFO\] PCI bus=0 ahci=(\d+) nvme=(\d+) xhci=(\d+)", log)
    first = re.findall(rb"\[INFO\] PCI first=(\w+) bus=0 slot=(\d+) function=(\d+) "
                       rb"device_vendor=0x[0-9a-f]+", log)
    counts = [tuple(map(int, row)) for row in summaries]
    storage = re.findall(rb"\[RT-STORE-BASE\] [^\r\n]*", log)
    if (counts != [(1, int(bool(devices)), int(bool(devices)))]
            or first != expected or len(storage) != 1
            or b" mount=absent " not in storage[0]
            or b" dma_frames=0 " not in storage[0]
            or b" retained=0" not in storage[0]
            or b"[RT-STORE-IO-FAIL]" in log):
        raise SystemExit(f"{name}: unexpected controllers or storage state: "
                         f"{counts!r}, {first!r}")
    print(f"{name}: {counts[0]}, data disk absent, clean shutdown")


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    chipset = [(b"ahci", b"31", b"2")]
    exercise(build, "pci-chipset", (), chipset)
    exercise(build, "pci-extra",
             ("nvme,serial=ZYROSTEST,addr=0x5", "qemu-xhci,addr=0x6"),
             chipset + [(b"nvme", b"5", b"0"), (b"xhci", b"6", b"0")])


if __name__ == "__main__":
    main()
