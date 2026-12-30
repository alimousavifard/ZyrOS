#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Verify visible early diagnostics and the no-VGA path on the normal serial ISO."""
import os
from pathlib import Path
import select
import subprocess
import tempfile
import time

BUILD = Path(__file__).resolve().parents[1] / "build"


def check_screen(path):
    with path.open("rb") as screen:
        if screen.readline() != b"P6\n":
            raise ValueError("expected PPM screendump")
        width, height = map(int, screen.readline().split())
        if not (480 <= width <= 8192 and 144 <= height <= 8192 and screen.readline() == b"255\n"):
            raise ValueError("unexpected display geometry or depth")
        if path.stat().st_size != screen.tell() + width * height * 3:
            raise ValueError("short screendump")
        base = screen.tell() + 3 * (((height - 144) // 2) * width + (width - 480) // 2)
        # Accent, background, first Z, rule, memory line and ACPI indicator.
        for x, y, rgb in [(0, 0, 0x48e2bf), (479, 143, 0x101b30),
                          (28, 22, 0xf0f6ff), (28, 74, 0x33465f),
                          (28, 98, 0xf0f6ff), (372, 98, 0x48e2bf)]:
            screen.seek(base + 3 * (y * width + x))
            if screen.read(3) != rgb.to_bytes(3, "big"):
                raise ValueError(f"wrong panel pixel at {x}, {y}")


def drive(proc, work, vga, serial):
    steps = [(b"[RT-SVC-START] svc=4 ", b"health\r"),
             (b"health: id=0000000000000000", b"shutdown\r"),
             (b"[RT-RESULT] terminal=clean ", None)]
    deadline = time.monotonic() + 90
    cursor = 0
    while time.monotonic() < deadline:
        if not select.select([proc.stdout], [], [], 0.25)[0]:
            continue
        data = os.read(proc.stdout.fileno(), 65536)
        if not data:
            break
        serial.extend(data)
        if len(serial) > 4 * 1024 * 1024:
            raise RuntimeError("excess serial data")
        if steps and serial.find(steps[0][0], cursor) >= 0:
            cursor = len(serial)
            _, command = steps.pop(0)
            if vga == "std" and command == b"health\r":
                # HMP is separate from operator input. Wait for the screenshot
                # file before requesting shutdown to avoid racing QEMU's exit.
                fd = os.open(work / "mon.in", os.O_WRONLY | os.O_NONBLOCK)
                with os.fdopen(fd, "wb", buffering=0) as monitor:
                    monitor.write(b"screendump screen.ppm\n")
                while not (work / "screen.ppm").exists():
                    if proc.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("screendump unavailable")
                    time.sleep(0.05)
            if command:
                proc.stdin.write(command)
                proc.stdin.flush()
    else:
        raise RuntimeError("boot panel guest timeout")
    if proc.wait(timeout=5) != 33 or steps or b"retained_bootloader_pointers=0" not in serial:
        raise RuntimeError(f"exit {proc.returncode}, pending {steps!r}")


def boot(vga):
    with tempfile.TemporaryDirectory(dir=BUILD) as tmp:
        work = Path(tmp)
        for name in ("mon.in", "mon.out"):
            os.mkfifo(work / name)
        args = ["qemu-system-x86_64", "-machine", "q35", "-smp", "1", "-m", "256M",
                "-cdrom", str(BUILD / "zyros.iso"), "-boot", "d", "-nic", "none",
                "-display", "none", "-vga", vga, "-monitor", "pipe:mon", "-serial", "stdio",
                "-debugcon", "file:debug", "-no-reboot",
                "-device", "isa-debug-exit,iobase=0x501,iosize=0x04"]
        log = bytearray()
        with subprocess.Popen(args, cwd=work, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            try:
                drive(proc, work, vga, log)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
                (BUILD / f"panel-{vga}.serial").write_bytes(log)
                if (work / "debug").exists():
                    (work / "debug").replace(BUILD / f"panel-{vga}.debug")
        lines = (BUILD / f"panel-{vga}.debug").read_bytes().splitlines()
        markers = [line for line in lines if b"ZYROS_BOOT_PANEL_" in line]
        expected = b"DRAWN" if vga == "std" else b"SKIPPED"
        if markers != [b"[DEBUG] ZYROS_BOOT_PANEL_" + expected]:
            raise RuntimeError(f"unexpected panel status {markers!r}")
        if vga == "std":
            screen = BUILD / "boot-panel.ppm"
            (work / "screen.ppm").replace(screen)
            check_screen(screen)
        print(f"VGA {vga}: {expected.decode()}, health and clean shutdown passed", flush=True)


if __name__ == "__main__":
    for device in ("std", "none"):
        boot(device)
