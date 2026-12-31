#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-01 (ADR-124): disk recovery guest proof.

Drives the operator format surface and the degraded
no-disk boot in the production (serial) guest:

1. corrupt disk (random bytes in every slot): boots
   into recovery (mount=corrupt, identity unknown),
   bare `format` only prompts and writes nothing,
   `format confirm` erases and reinitialises
   (format: done), note write works again, clean
   shutdown;
2. reboot on the formatted disk: same new identity,
   boot_count 2, mount=healthy, note survives, and
   `format confirm` on the healthy disk is refused
   (identity never reset), clean shutdown;
3. no disk at all: degraded boot (mount=absent,
   identity unknown), console/services answer,
   note write and format refuse classed, clean
   shutdown.

Not part of CI (operator-paced serial guest, like the
fs guest proof); run after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_storage_recovery_guest.py
"""
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import time

NODE_ID = re.compile(
    rb"\[RT-NODE-ID\] id=(0x[0-9a-f]{16}) boot_count=(\d+) "
    rb"generated=([01]) persisted=([01])")


class Guest:
    def __init__(self, iso, disk, *, devices=(), drives=()):
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1",
            "-m", "256M", "-cdrom", str(iso), "-boot", "d",
            "-display", "none", "-monitor", "none",
            "-serial", "stdio", "-no-reboot", "-nic", "none",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
        ]
        for drive in drives:
            args.extend(["-drive", drive])
        for device in devices:
            args.extend(["-device", device])
        if disk is not None:
            args += [
                "-drive", f"file={disk},format=raw,if=none,"
                          "id=store,cache=writethrough",
                "-device", "virtio-blk-pci,drive=store,"
                           "disable-modern=on",
            ]
        self.proc = subprocess.Popen(
            args, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.fd = self.proc.stdout.fileno()
        self.output = bytearray()

    def pump_until(self, predicate, timeout=30.0):
        deadline = time.monotonic() + timeout
        while not predicate():
            if time.monotonic() >= deadline \
                    or self.proc.poll() is not None:
                return False
            ready, _, _ = select.select([self.fd], [], [], 0.2)
            if ready:
                chunk = os.read(self.fd, 65536)
                if not chunk:
                    return False
                self.output.extend(chunk)
        return True

    def command(self, line, marker):
        before = self.output.count(marker)
        self.proc.stdin.write(line.encode() + b"\r")
        self.proc.stdin.flush()
        if not self.pump_until(
                lambda: self.output.count(marker) > before):
            tail = self.output[-2000:].decode(
                "utf-8", errors="replace")
            raise SystemExit(
                f"no {marker!r} reply to {line!r}:\n{tail}")
        return marker

    def finish(self):
        self.proc.stdin.write(b"shutdown\r")
        self.proc.stdin.flush()
        try:
            code = self.proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            code = self.proc.wait()
        while True:
            ready, _, _ = select.select([self.fd], [], [], 0.2)
            if not ready:
                break
            chunk = os.read(self.fd, 65536)
            if not chunk:
                break
            self.output.extend(chunk)
        return code


def boot(iso, disk, build, name, *, devices=(), drives=()):
    guest = Guest(iso, disk, devices=devices, drives=drives)
    try:
        if not guest.pump_until(
                lambda: b"[RT-SVC-START] svc=4 " in guest.output):
            raise SystemExit(f"{name}: guest never reached netsvc")
        return guest
    except BaseException:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
        (build / f"sto-guest-{name}.log").write_bytes(guest.output)
        raise


def shutdown(guest, build, name):
    code = guest.finish()
    (build / f"sto-guest-{name}.log").write_bytes(guest.output)
    if code != 33 or b"terminal=clean" not in guest.output \
            or b"[RT-FAIL]" in guest.output:
        raise SystemExit(
            f"{name}: exit {code}, see build/sto-guest-{name}.log")
    return guest.output


def node_id(output, name):
    match = NODE_ID.search(output)
    if match is None:
        raise SystemExit(f"{name}: no [RT-NODE-ID] record")
    return match


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    iso = build / "zyros.iso"
    if not iso.exists():
        raise SystemExit("build/zyros.iso missing; build the "
                         "serial scenario first")
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        work = Path(tmp)
        disk = work / "corrupt.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
            stream.seek(0)
            # Deterministic garbage in every storage slot.
            stream.write(bytes(
                (index * 37 + 11) % 256
                for index in range(16 * 512)))
        before = disk.read_bytes()[:16 * 512]

        # Boot 1: corrupt recovery, prompt, confirmed
        # format, storage usable again.
        guest = boot(iso, disk, build, "corrupt")
        guest.command("health", b"health: id=0000000000000000")
        guest.command("write note nope", b"note: refused")
        guest.command(
            "format",
            b"format: type 'format confirm' to erase disk")
        if disk.read_bytes()[:16 * 512] != before:
            raise SystemExit(
                "bare format wrote to the disk, "
                "see build/sto-guest-corrupt.log")
        guest.command("format confirm", b"format: done")
        guest.command("write note after-format", b"note: stored")
        guest.command("read note", b"note: after-format")
        guest.command("fs put alpha one", b"fs: stored")
        out1 = shutdown(guest, build, "corrupt")
        first = node_id(out1, "corrupt")
        if b"mount=corrupt" not in out1 \
                or first.group(1) != b"0x0000000000000000" \
                or first.group(4) != b"0" \
                or b"[RT-STORE-FORMAT] result=start mount=corrupt" \
                not in out1 \
                or b"[RT-STORE-FORMAT] result=ok seq=2" not in out1 \
                and b"[RT-STORE-FORMAT] result=ok seq=1" not in out1:
            raise SystemExit(
                "corrupt format evidence wrong, "
                "see build/sto-guest-corrupt.log")

        # Boot 2: formatted disk is healthy, identity
        # persists, healthy format is refused.
        guest = boot(iso, disk, build, "formatted")
        guest.command("read note", b"note: after-format")
        guest.command("fs get alpha", b"fs: alpha=one")
        guest.command("format confirm", b"format: refused")
        guest.command("read note", b"note: after-format")
        out2 = shutdown(guest, build, "formatted")
        second = node_id(out2, "formatted")
        if second.group(1) == b"0x0000000000000000" \
                or second.group(2) != b"2" \
                or b"mount=healthy" not in out2 \
                or b"[RT-STORE-FORMAT] result=refused mount=healthy" \
                not in out2:
            raise SystemExit(
                "formatted reboot wrong, "
                "see build/sto-guest-formatted.log")

        # Boot 3: identity survived the refused format.
        guest = boot(iso, disk, build, "refused-kept")
        out3 = shutdown(guest, build, "refused-kept")
        third = node_id(out3, "refused-kept")
        if third.group(1) != second.group(1) \
                or third.group(2) != b"3":
            raise SystemExit(
                "refused format reset identity, "
                "see build/sto-guest-refused-kept.log")

        # Boot 4: no disk, degraded but serving.
        guest = boot(iso, None, build, "nodisk")
        guest.command("health", b"health: id=0000000000000000")
        guest.command("status", b"status:")
        guest.command("device", b"blk:absent")
        guest.command("write note nope", b"note: refused")
        guest.command("read note", b"note: empty")
        guest.command("format confirm", b"format: refused")
        guest.command(
            "help",
            b"commands: help health status device agent fabric "
            b"spawn kill svc net ping udp tcp dhcp dns read write fs format "
            b"reboot shutdown")
        out4 = shutdown(guest, build, "nodisk")
        fourth = node_id(out4, "nodisk")
        if b"mount=absent" not in out4 \
                or b"dma_frames=0" not in out4 \
                or b"retained=0" not in out4 \
                or fourth.group(1) != b"0x0000000000000000" \
                or fourth.group(4) != b"0" \
                or b"[RT-STORE-FORMAT] result=refused mount=absent" \
                not in out4 \
                or b"[RT-STORE-IO-FAIL]" in out4:
            raise SystemExit(
                "no-disk degraded boot wrong, "
                "see build/sto-guest-nodisk.log")
    print("STO guest passed: corrupt recovery prompt + "
          "confirmed format, reboot persistence (boot 2/3, "
          "healthy format refused, identity kept), no-disk "
          "degraded boot serving with classed refusals, "
          "clean shutdowns")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
