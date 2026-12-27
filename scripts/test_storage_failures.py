#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Check that the demo never acknowledges a failed disk write or flush."""
from pathlib import Path
import subprocess
import sys
import tempfile


# A fresh disk gets a boot record at sector 0 and the note at sector 1.
# Count write events to target the note's explicit flush under writeback.
WRITE_ERROR = """[inject-error]
event = "write_aio"
sector = "1"
"""
FLUSH_ERROR = """[set-state]
event = "write_aio"
state = "1"
new_state = "2"
[set-state]
event = "write_aio"
state = "2"
new_state = "3"
[inject-error]
event = "flush_to_disk"
state = "3"
"""
IO_ERROR = """errno = "5"
once = "on"
immediately = "off"
"""


def exercise(iso, work, name, config, cache, failure):
    disk = work / f"{name}.img"
    with disk.open("wb") as stream:
        stream.truncate(16 * 1024 * 1024)
    (work / "fault.conf").write_text(config + IO_ERROR)
    args = [
        "timeout", "30s", "qemu-system-x86_64", "-machine", "q35", "-smp", "1",
        "-m", "256M", "-cdrom", str(iso), "-boot", "d", "-display", "none",
        "-monitor", "none", "-serial", "stdio", "-no-reboot", "-nic", "none",
        "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
        "-drive", f"file=blkdebug:fault.conf:{disk.name},format=raw,if=none,id=store,cache={cache}",
        "-device", "virtio-blk-pci,drive=store,disable-modern=on",
    ]
    log = bytearray()
    with subprocess.Popen(args, cwd=work, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE) as guest:
        for line in guest.stdout:
            log.extend(line)
            # Failure is a retained halt. Stop only our own emulator.
            if b"[RT-FAIL]" in line:
                guest.terminate()
                break
        guest.wait()
    path = work.parent / f"runtime-{name}-failure.log"
    path.write_bytes(log)
    marker = f"[RT-FAIL] class={failure} domain=storage detail=2 retained=1".encode()
    if (marker not in log or b"cmd=write-note " not in log
            or b"[RT-STORE-WRITE]" in log or b"[RT-RESULT]" in log):
        raise SystemExit(f"Wrong {name} failure semantics, see {path}")
    with disk.open("rb") as stream:
        boot, note = stream.read(512), stream.read(512)
    # A rejected write leaves the target blank. A failed flush has no
    # such guarantee, even when the kernel never published the note.
    if not boot.startswith(b"ZYROSFS1") or (name == "write" and any(note)):
        raise SystemExit(f"Unexpected disk contents after {name} failure")
    print(f"{failure} passed without a false success record")


def main():
    if len(sys.argv) != 2:
        raise SystemExit("Pass the path to the Node v0 demo ISO")
    iso = Path(sys.argv[1]).resolve(strict=True)
    build = Path(__file__).resolve().parents[1] / "build"
    build.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        exercise(iso, Path(tmp), "write", WRITE_ERROR, "writethrough", "store-write-failed")
        exercise(iso, Path(tmp), "flush", FLUSH_ERROR, "writeback", "store-flush-uncertain")


if __name__ == "__main__":
    main()
