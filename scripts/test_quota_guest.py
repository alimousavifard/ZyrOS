#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""TEST-02 (ADR-114): guest quota boundary proof.

Drives the RES-01 storage quotas to their exact
boundary in the production (serial) guest, through the
operator surface only: epoch-aligned bursts of
`write note` (32 writes / 1024 ticks) and `read note`
(128 reads / 1024 ticks) must admit exactly the quota,
refuse the rest with the classed `note: busy` reply
(init's -EAGAIN mapping, FIX-06), keep serving, and
admit again after the window rolls over. The boot is
then judged by the shared operational checker with the
exact expected storage-reject count; every other quota
counter stays pinned at zero.

The other RES-01 quotas are not reachable from the
operator surface by design: child quota needs
concurrent unreaped children (proven in the validation
demo, `quota_child_rejects=1` pinned there), CPU/IPC/
net/log quotas need a misbehaving service (proven by
the host boundary tests in `src/quotas.rs` /
`src/process.rs`). This script covers the quota class
an operator can actually drive to the boundary.

Not part of CI (wall-clock window alignment); run
after building the serial ISO:

  ZYROS_SCENARIO=serial bash scripts/build.sh
  bash scripts/make-iso.sh
  python3 scripts/test_quota_guest.py
"""
import os
from pathlib import Path
import re
import select
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_runtime_gate import check_operational
from stability_suites import parse_health

WRITE_QUOTA = 32
WRITE_BURST = 48
READ_QUOTA = 128
READ_BURST = 160
WINDOW_TICKS = 1024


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

    def command(self, line, markers):
        """Send one operator command; return the reply
        marker that appeared, or None on timeout."""
        before = {marker: self.output.count(marker)
                  for marker in markers}
        self.proc.stdin.write(line.encode() + b"\r")
        self.proc.stdin.flush()
        if not self.pump_until(
                lambda: any(self.output.count(marker) > before[marker]
                            for marker in markers)):
            return None
        for marker in markers:
            if self.output.count(marker) > before[marker]:
                return marker
        return None

    def health_uptime(self):
        """Send `health`; wait for the full reply line
        (it arrives in console chunks, and the
        [RT-HEALTH] record precedes it); return uptime."""
        before = len(parse_health(
            self.output.decode("utf-8", errors="replace")))
        self.proc.stdin.write(b"health\r")
        self.proc.stdin.flush()
        if not self.pump_until(lambda: len(parse_health(
                self.output.decode("utf-8",
                                   errors="replace"))) > before):
            tail = self.output[-2000:].decode(
                "utf-8", errors="replace")
            raise SystemExit(f"no health reply:\n{tail}")
        return parse_health(
            self.output.decode("utf-8", errors="replace"))[-1][2]

    def align_to_window(self):
        """Wait until just after a quota epoch boundary
        (health uptime, nominal 1 tick = 1 ms) so the
        burst fits inside one 1024-tick window."""
        uptime = self.health_uptime()
        wait_ticks = WINDOW_TICKS - (uptime % WINDOW_TICKS) + 50
        time.sleep(wait_ticks / 1000.0)
        self.pump_until(lambda: False, timeout=0.2)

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


def burst(guest, line, ok_marker, count):
    """Run `count` sequential commands; return the list
    of reply markers in order."""
    replies = []
    for _ in range(count):
        reply = guest.command(
            line, [ok_marker, b"note: busy", b"note: error"])
        if reply is None:
            raise SystemExit(f"no reply to {line!r} "
                             f"after {len(replies)} replies")
        replies.append(reply)
    return replies


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    iso = build / "zyros.iso"
    if not iso.exists():
        raise SystemExit("build/zyros.iso missing; build the "
                         "serial scenario first")
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        disk = Path(tmp) / "blank.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
        guest = Guest(iso, disk)
        try:
            return run(guest, build)
        finally:
            if guest.proc.poll() is None:
                guest.proc.kill()
                guest.proc.wait()


def run(guest, build):
        if not guest.pump_until(
                lambda: b"[RT-SVC-START] svc=4 " in guest.output):
            raise SystemExit("guest never reached netsvc start")

        guest.align_to_window()
        writes = burst(guest, "write note quota",
                       b"note: stored", WRITE_BURST)
        if writes[:WRITE_QUOTA] != [b"note: stored"] * WRITE_QUOTA \
                or writes[WRITE_QUOTA:] != \
                [b"note: busy"] * (WRITE_BURST - WRITE_QUOTA):
            raise SystemExit(
                f"write quota boundary wrong: "
                f"stored={writes.count(b'note: stored')} "
                f"busy={writes.count(b'note: busy')}")

        guest.align_to_window()
        reads = burst(guest, "read note", b"note: quota",
                      READ_BURST)
        if reads[:READ_QUOTA] != [b"note: quota"] * READ_QUOTA \
                or reads[READ_QUOTA:] != \
                [b"note: busy"] * (READ_BURST - READ_QUOTA):
            raise SystemExit(
                f"read quota boundary wrong: "
                f"ok={reads.count(b'note: quota')} "
                f"busy={reads.count(b'note: busy')}")

        # Recovery: after the window rolls over the same
        # commands succeed again and init kept serving.
        time.sleep(2.5)
        guest.pump_until(lambda: False, timeout=0.2)
        if guest.command("write note after",
                         [b"note: stored", b"note: busy"]) \
                != b"note: stored":
            raise SystemExit("write quota did not recover")
        if guest.command("read note",
                         [b"note: after", b"note: busy"]) \
                != b"note: after":
            raise SystemExit("read quota did not recover")
        guest.health_uptime()
        code = guest.finish()
        log = build / "quota-guest.log"
        log.write_bytes(guest.output)
        serial = guest.output.decode("utf-8", errors="replace")
        expected_rejects = (WRITE_BURST - WRITE_QUOTA) \
            + (READ_BURST - READ_QUOTA)
        evidence = check_operational(
            serial, "production", "shutdown",
            expected_storage_rejects=expected_rejects)
        if code != 33:
            raise SystemExit(f"quota guest exit {code} != 33, "
                             f"see {log}")
        print(f"Quota guest passed: writes {WRITE_QUOTA} stored / "
              f"{WRITE_BURST - WRITE_QUOTA} busy, reads "
              f"{READ_QUOTA} ok / {READ_BURST - READ_QUOTA} busy, "
              f"recovered after window, storage rejects "
              f"{expected_rejects} exact, clean shutdown; "
              f"ticks={evidence['ticks']} "
              f"dispatches={evidence['dispatches']}")


if __name__ == "__main__":
    main()
