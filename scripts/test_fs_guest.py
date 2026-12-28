#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""FS-01 (ADR-118): named-object guest proof.

Drives the operator fs surface in the production
(serial) guest over one disk image:

1. fresh boot: `fs ls` empty, put two objects, get,
   list, overwrite, delete, missing-get refusal, note
   write alongside, help carries `fs`, clean shutdown;
2. reboot on the same disk: same node identity,
   boot_count 2, surviving object and note read back,
   delete the last object, list empty;
3. torn newest append (one flipped byte in the last
   record): degraded mount, last-good objects served,
   a new put overwrites the torn slot;
4. corrupt disk and unsupported-version disk:
   recovery mounts refuse `fs put` classed
   (`fs: refused`), serve empty reads, mint no
   identity, write nothing to the disk, and still
   shut down clean (FIX-02 preserved for objects).

Not part of CI (operator-paced serial guest, like the
quota guest proof); run after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_fs_guest.py
"""
import binascii
import os
from pathlib import Path
import re
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import time

NODE_ID = re.compile(
    rb"\[RT-NODE-ID\] id=(0x[0-9a-f]{16}) boot_count=(\d+) "
    rb"generated=([01]) persisted=([01])")


class Guest:
    def __init__(self, iso, disk):
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1",
            "-m", "256M", "-cdrom", str(iso), "-boot", "d",
            "-display", "none", "-monitor", "none",
            "-serial", "stdio", "-no-reboot", "-nic", "none",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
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


def boot(iso, disk, build, name):
    guest = Guest(iso, disk)
    try:
        if not guest.pump_until(
                lambda: b"[RT-SVC-START] svc=4 " in guest.output):
            raise SystemExit(f"{name}: guest never reached netsvc")
        return guest
    except BaseException:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
        (build / f"fs-guest-{name}.log").write_bytes(guest.output)
        raise


def shutdown(guest, build, name):
    code = guest.finish()
    (build / f"fs-guest-{name}.log").write_bytes(guest.output)
    if code != 33 or b"terminal=clean" not in guest.output \
            or b"[RT-FAIL]" in guest.output:
        raise SystemExit(
            f"{name}: exit {code}, see build/fs-guest-{name}.log")
    return guest.output


def node_id(output, name):
    match = NODE_ID.search(output)
    if match is None:
        raise SystemExit(f"{name}: no [RT-NODE-ID] record")
    return match


def craft_record(version, seq=1, boot_count=1, note=b"hello-zyros",
                 node=0x0123456789ABCDEF):
    sector = bytearray(512)
    sector[0:8] = b"ZYROSFS1"
    struct.pack_into("<I", sector, 8, version)
    struct.pack_into("<I", sector, 12, len(note))
    struct.pack_into("<Q", sector, 16, seq)
    struct.pack_into("<Q", sector, 24, boot_count)
    sector[32:32 + len(note)] = note
    struct.pack_into("<Q", sector, 100, node)
    crc = binascii.crc32(bytes(sector[:96])) & 0xFFFFFFFF
    crc = binascii.crc32(bytes(sector[100:]), crc) & 0xFFFFFFFF
    struct.pack_into("<I", sector, 96, crc)
    return bytes(sector)


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    iso = build / "zyros.iso"
    if not iso.exists():
        raise SystemExit("build/zyros.iso missing; build the "
                         "serial scenario first")
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        work = Path(tmp)
        disk = work / "fs.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)

        # Boot 1: create/overwrite/delete on a fresh disk.
        guest = boot(iso, disk, build, "boot1")
        guest.command("fs ls", b"fs: empty")
        guest.command("fs put alpha one", b"fs: stored")
        guest.command("fs put beta.txt two two", b"fs: stored")
        guest.command("fs get alpha", b"fs: alpha=one")
        guest.command("fs ls", b"fs: alpha:3 beta.txt:7")
        guest.command("fs put alpha ONE!", b"fs: stored")
        guest.command("fs get alpha", b"fs: alpha=ONE!")
        guest.command("fs rm beta.txt", b"fs: removed")
        guest.command("fs get beta.txt", b"fs: missing")
        guest.command("write note hello-zyros", b"note: stored")
        guest.command(
            "help",
            b"commands: help health status device agent fabric spawn kill svc net "
            b"ping udp tcp dhcp dns read write fs format reboot shutdown")
        out1 = shutdown(guest, build, "boot1")
        first = node_id(out1, "boot1")
        if first.group(2) != b"1" or first.group(3) != b"1" \
                or b"mount=fresh" not in out1 \
                or b"[RT-STORE-FS] op=put result=ok" not in out1 \
                or b"objects=2" not in out1 \
                or b"[RT-STORE-FS] op=delete result=ok" not in out1 \
                or b"class=missing errno=2" not in out1:
            raise SystemExit("boot1 fs evidence wrong, "
                             "see build/fs-guest-boot1.log")
        shutil.copyfile(disk, work / "torn.img")

        # Boot 2: persistence across reboot, same identity.
        guest = boot(iso, disk, build, "boot2")
        guest.command("fs get alpha", b"fs: alpha=ONE!")
        guest.command("fs ls", b"fs: alpha:4")
        guest.command("read note", b"note: hello-zyros")
        guest.command("fs rm alpha", b"fs: removed")
        guest.command("fs ls", b"fs: empty")
        out2 = shutdown(guest, build, "boot2")
        second = node_id(out2, "boot2")
        if second.group(1) != first.group(1) \
                or second.group(2) != b"2" \
                or second.group(3) != b"0" \
                or b"mount=healthy" not in out2:
            raise SystemExit("boot2 persistence wrong, "
                             "see build/fs-guest-boot2.log")

        # Torn newest append on the boot-1 disk copy: the
        # note append is damaged, last-good objects win.
        torn = work / "torn.img"
        data = bytearray(torn.read_bytes())
        best_slot, best_seq = None, -1
        for slot in range(16):
            sector = data[slot * 512:(slot + 1) * 512]
            if sector[:8] == b"ZYROSFS1":
                seq = struct.unpack_from("<Q", sector, 16)[0]
                if seq > best_seq:
                    best_slot, best_seq = slot, seq
        data[best_slot * 512 + 200] ^= 0xFF
        torn.write_bytes(data)
        guest = boot(iso, torn, build, "torn")
        guest.command("fs get alpha", b"fs: alpha=ONE!")
        guest.command("read note", b"note: empty")
        guest.command("fs put gamma three", b"fs: stored")
        guest.command("fs get gamma", b"fs: gamma=three")
        out3 = shutdown(guest, build, "torn")
        third = node_id(out3, "torn")
        if third.group(1) != first.group(1) \
                or b"mount=degraded" not in out3:
            raise SystemExit("torn-append recovery wrong, "
                             "see build/fs-guest-torn.log")

        # Recovery disks: corrupt and unsupported-version.
        for name, sector, mount in (
                ("corrupt", bytes(
                    bytearray(craft_record(2))[:40] + b"\xff"
                    + bytearray(craft_record(2))[41:]), b"mount=corrupt"),
                ("unsupported", craft_record(99),
                 b"mount=unsupported-version")):
            image = work / f"{name}.img"
            with image.open("wb") as stream:
                stream.truncate(16 * 1024 * 1024)
                stream.seek(0)
                stream.write(sector)
            before = image.read_bytes()[:16 * 512]
            guest = boot(iso, image, build, name)
            guest.command("fs put alpha one", b"fs: refused")
            guest.command("fs get alpha", b"fs: missing")
            guest.command("fs ls", b"fs: empty")
            guest.command("read note", b"note: empty")
            out = shutdown(guest, build, name)
            record = node_id(out, name)
            if mount not in out \
                    or b"class=read-only" not in out \
                    or record.group(4) != b"0" \
                    or image.read_bytes()[:16 * 512] != before:
                raise SystemExit(
                    f"{name} recovery wrong, "
                    f"see build/fs-guest-{name}.log")
    print("FS guest passed: put/get/ls/rm + overwrite, "
          "reboot persistence (same identity, boot 2), "
          "torn-append last-good, corrupt/unsupported "
          "recovery refusal with disk unchanged, clean "
          "shutdowns")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
