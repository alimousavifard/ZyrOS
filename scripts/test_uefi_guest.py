#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Boot a ZyrOS GPT image in OVMF, with no ISO, network or data disk."""
import argparse
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
FAILURES = (b"[FAIL]", b"[RT-FAIL]", b"[RT-SKIP]", b"[PANIC]", b"[EXCEPTION]")
STEPS = ((b"[RT-SVC-START] svc=4 ", b"health\r"),
         (b"health: id=0000000000000000", b"device\r"),
         (b"blk:absent", b"shutdown\r"),
         (b"[RT-RESULT] terminal=clean", None))


def drive(proc, log):
    deadline = time.monotonic() + 120
    step = cursor = 0
    while time.monotonic() < deadline:
        if not select.select([proc.stdout], [], [], 0.25)[0]:
            continue
        chunk = os.read(proc.stdout.fileno(), 65536)
        if not chunk:
            break
        log.extend(chunk)
        if len(log) > 4 * 1024 * 1024:
            raise RuntimeError("UEFI serial output exceeded 4 MiB")
        if any(marker in log for marker in FAILURES):
            raise RuntimeError("guest reported a boot or runtime failure")
        if step < len(STEPS):
            marker, command = STEPS[step]
            if log.find(marker, cursor) >= 0:
                step += 1
                cursor = len(log)
                if command:
                    proc.stdin.write(command)
                    proc.stdin.flush()
    else:
        raise RuntimeError("UEFI guest timed out")
    code = proc.wait(timeout=5)
    if (code != 33 or step != len(STEPS) or b"mount=absent" not in log
            or b"mode=production" not in log or b"power_shutdown=1" not in log):
        raise RuntimeError(f"exit={code}, completed {step}/{len(STEPS)} steps")


def boot(image, memory, code, template):
    for path in (image, code, template):
        if not path.is_file() or not path.stat().st_size:
            raise ValueError(f"missing or empty input: {path}")
    with tempfile.TemporaryDirectory(dir=BUILD) as tmp:
        # Use fixed local filenames for QEMU drive options. No path supplied by
        # the caller is interpreted as part of a QEMU option or a block URL.
        work = Path(tmp)
        shutil.copyfile(template, work / "vars.fd")
        (work / "code.fd").symlink_to(code.resolve())
        (work / "disk.img").symlink_to(image.resolve())
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1", "-m", memory,
            "-display", "none", "-monitor", "none", "-nic", "none",
            "-serial", "stdio", "-no-reboot",
            "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=code.fd",
            "-drive", "if=pflash,unit=1,format=raw,file=vars.fd",
            "-drive", "if=none,id=efi,format=raw,snapshot=on,file=disk.img",
            "-device", "ide-hd,drive=efi,bootindex=1",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
        ]
        log = bytearray()
        path = BUILD / f"uefi-{memory}.log"
        with subprocess.Popen(args, cwd=work, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as proc:
            try:
                drive(proc, log)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
                path.write_bytes(log)
        print(f"UEFI {memory}: health, absent data disk, clean shutdown ({path})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", nargs="?", type=Path, default=BUILD / "zyros-uefi.img")
    parser.add_argument("--memory", choices=("256M", "512M", "1G", "4G"), default="256M")
    args = parser.parse_args()
    BUILD.mkdir(exist_ok=True)
    code = Path(os.getenv("OVMF_CODE", "/usr/share/OVMF/OVMF_CODE_4M.fd"))
    template = Path(os.getenv("OVMF_VARS", "/usr/share/OVMF/OVMF_VARS_4M.fd"))
    try:
        boot(args.image, args.memory, code, template)
    except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as exc:
        parser.exit(1, f"UEFI {args.memory} failed: {exc}\n")


if __name__ == "__main__":
    main()
