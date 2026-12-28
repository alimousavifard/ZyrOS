#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""MEM-01 guest proof: boot the production ISO at several RAM sizes.

Regression for the >256 MiB buddy-capacity failure: with more than
65,536 frames the final Buddy handoff used to report WorkspaceCapacity,
restore the PMM, print [RT-SKIP] class=buddy-capacity and never start
init. Each size below must reach the operator console, answer health
with a frame count that grows with the configured RAM, and shut down
clean (QEMU debug-exit code 33). Local/manual proof; CI still boots
the 256 MiB profile until the manual ci.yml package adds sizes.
"""
import os
from pathlib import Path
import re
import select
import subprocess
import sys
import tempfile
import time

# REL-03 (ADR-127): boundary matrix around the old
# 256 MiB ceiling and the supported 64 MiB..4 GiB range.
SIZES = [("64M", 8_000), ("128M", 20_000), ("255M", 50_000),
         ("256M", 50_000), ("257M", 55_000), ("512M", 110_000),
         ("1024M", 230_000), ("2048M", 480_000), ("4G", 1_000_000)]


def boot(root: Path, mem: str) -> tuple[int, str]:
    build = root / "build"
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        disk = Path(tmp) / "blank.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1",
            "-m", mem, "-cdrom", str(build / "zyros.iso"), "-boot", "d",
            "-display", "none", "-monitor", "none", "-serial", "stdio",
            "-no-reboot", "-nic", "none",
            "-debugcon", f"file:{tmp}/debug",
            "-global", "isa-debugcon.iobase=0xe9",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
            "-drive",
            f"file={disk},format=raw,if=none,id=store,cache=writethrough",
            "-device", "virtio-blk-pci,drive=store,disable-modern=on",
        ]
        output = bytearray()
        sent = False
        deadline = time.monotonic() + 90
        with subprocess.Popen(args, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as guest:
            fd = guest.stdout.fileno()
            while time.monotonic() < deadline:
                ready, _, _ = select.select([fd], [], [], 0.5)
                if ready:
                    chunk = os.read(fd, 65536)
                    if not chunk:
                        break
                    output.extend(chunk)
                    if not sent and b"[RT-SVC-START] svc=4 " in output:
                        guest.stdin.write(b"health\rshutdown\r")
                        guest.stdin.flush()
                        sent = True
                if guest.poll() is not None:
                    break
            try:
                code = guest.wait(timeout=10)
            except subprocess.TimeoutExpired:
                guest.kill()
                code = -1
    return code, output.decode("utf-8", errors="replace")


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    previous = 0
    for mem, min_frames in SIZES:
        code, text = boot(root, mem)
        match = re.search(r"health: .* ram=0*(\d+) ", text)
        frames = int(match.group(1)) if match else 0
        ok = (code == 33 and frames >= min_frames and frames > previous
              and "[RT-SKIP]" not in text and "[RT-FAIL]" not in text
              and "terminal=clean" in text and "power_shutdown=1" in text)
        print(f"{mem}: exit={code} ram_frames={frames} "
              f"{'ok' if ok else 'FAIL'}")
        if not ok:
            print(text[-2000:])
            return 1
        previous = frames
    print("memory-size guest proof OK: 64M/256M/512M/4G clean")
    return 0


if __name__ == "__main__":
    sys.exit(main())
