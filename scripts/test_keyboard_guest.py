#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Drive the opt-in local operator path via QEMU's emulated keyboard."""
import os
from pathlib import Path
import select
import subprocess
import tempfile
import time

BUILD = Path(__file__).resolve().parents[1] / "build"
ISO = BUILD / "zyros-keyboard.iso"


def exercise(proc, rx, log, present, work):
    deadline = time.monotonic() + 100

    def pump():
        if select.select([rx], [], [], 0.1)[0]:
            log.extend(os.read(rx.fileno(), 65536))
        if len(log) > 4 * 1024 * 1024 or b"[RT-FAIL]" in log or b"[PANIC]" in log:
            raise RuntimeError("unexpected kernel failure or excessive output")
        if time.monotonic() >= deadline:
            raise RuntimeError("keyboard test timed out")

    def until(marker):
        while marker not in log:
            pump()
            if proc.poll() is not None and marker not in log:
                raise RuntimeError(f"guest exited before {marker!r}")

    def keys(*names):
        for name in names:
            proc.stdin.write(f"sendkey {name} 15\n".encode())
            proc.stdin.flush()
            time.sleep(0.08)

    until(b"[RT-SVC-START] svc=4 ")
    if present:
        until(b"Keyboard ready: PS/2")
    # A serial power command must never reach the keyboard operator.
    with os.fdopen(os.open(work / "com.in", os.O_WRONLY | os.O_NONBLOCK), "wb") as tx:
        tx.write(b"reboot\r")
    if not present:
        until(b"[RT-SVC-HEARTBEAT] svc=2 ")
        end = time.monotonic() + 1.5
        while time.monotonic() < end:
            pump()
        if proc.poll() is not None or b"Keyboard ready" in log or b"[RT-OP-CMD]" in log:
            raise RuntimeError("absent controller accepted input or stopped the guest")
        proc.stdin.write(b"quit\n")
        proc.stdin.flush()
        if proc.wait(timeout=5) != 0:
            raise RuntimeError("monitor quit failed")
        return

    keys(*"shutdown", "esc")
    until(b"Keyboard line cancelled")
    keys(*"heax", "backspace", *"lth", "ret")
    until(b"health: id=0000000000000000")
    keys(*"device", "ret")
    until(b"blk:absent")
    keys(*"shutdown", "ret")
    until(b"[RT-RESULT] terminal=clean ")
    if proc.wait(timeout=5) != 33:
        raise RuntimeError("expected clean debug exit")
    ops = [line.split(b" cmd=")[1].split()[0] for line in log.splitlines()
           if b"[RT-OP-CMD]" in line]
    if ops != [b"health", b"device", b"shutdown"]:
        raise RuntimeError(f"unexpected commands {ops!r}")
    lines = [line for line in log.splitlines() if b"[RT-CONSOLE-LINE]" in line]
    counts = [b"17", b"24", b"33"]  # includes the cancelled edit and backspace
    prefix = b"source=ps2 injected_bytes=0 serial_bytes=0 keyboard_bytes="
    if len(lines) != len(counts) or any(not line.endswith(prefix + count)
                                       for line, count in zip(lines, counts)):
        raise RuntimeError("wrong input provenance or key count")


def boot(present):
    name = "keyboard" if present else "no-keyboard"
    with tempfile.TemporaryDirectory(dir=BUILD) as tmp:
        work = Path(tmp)
        for path in ("com.in", "com.out"):
            os.mkfifo(work / path)
        args = ["qemu-system-x86_64", "-machine", "q35" if present else "q35,i8042=off",
                "-smp", "1", "-m", "256M", "-display", "none", "-nic", "none",
                "-monitor", "stdio", "-serial", "pipe:com", "-no-reboot",
                "-cdrom", str(ISO), "-boot", "d", "-debugcon", "file:debug",
                "-device", "isa-debug-exit,iobase=0x501,iosize=0x04"]
        log = bytearray()
        with subprocess.Popen(args, cwd=work, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as proc:
            try:
                with os.fdopen(os.open(work / "com.out", os.O_RDWR | os.O_NONBLOCK), "rb") as rx:
                    exercise(proc, rx, log, present, work)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
                (BUILD / f"{name}.serial").write_bytes(log)
                if (work / "debug").exists():
                    (work / "debug").replace(BUILD / f"{name}.debug")
        print(f"{name} passed", flush=True)


if __name__ == "__main__":
    boot(True)
    boot(False)
