#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""AGT-01 guest proof: the native agent observes, diagnoses,
is denied by operator intent, restarts a failed service
inside policy, and audits every decision.

Sequence on the operational serial console (no NIC):
`agent` (healthy) -> `svc stop net` -> wait one agent
cycle -> `agent` must report the operator-intent denial
and netsvc must stay stopped -> `svc start net` ->
`kill net` (the manual start already consumed the
supervisor restart budget, so the kill leaves netsvc
Failed) -> wait -> the agent must
restart netsvc autonomously ([RT-AGENT] restart-queued,
restart-spawned, then restarted only after netsvc's
start ack confirms it, FIX-AGT-03) -> `agent`/`status`
show it running with one agent restart and
task=completed -> clean shutdown (init resyncs the
agent-restarted pid before stopping services).
INT-01: the restart runs as an authorized plan
(plan=execute/5 why=first-remedy in [RT-AGENT],
plan=/mem=/tools=6 on the operator line) and the
confirmed outcome is recorded in episodic memory.
"""
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_runtime_gate import check_operational


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    # (send, wait-for marker, settle seconds after marker)
    steps = [
        (b"agent\r", b"agent: cycles=", 0.2),
        (b"svc stop net\r", b"svc stop net: stopped", 1.0),
        (b"agent\r", b"act=denied:operator-intent", 0.2),
        (b"status\r", b"net=stopped", 0.2),
        (b"svc start net\r", b"svc start net: running", 0.2),
        (b"kill net\r", b"svc: error", 1.5),
        (b"agent\r", b"task=completed", 0.2),
        (b"status\r", b"net=running", 0.2),
        (b"shutdown\r", None, 0.0),
    ]
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        disk = Path(tmp) / "blank.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1", "-m", "256M",
            "-cdrom", str(build / "zyros.iso"), "-boot", "d", "-display", "none",
            "-monitor", "none", "-serial", "stdio", "-no-reboot", "-nic", "none",
            "-debugcon", f"file:{tmp}/debug", "-global", "isa-debugcon.iobase=0xe9",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
            "-drive", f"file={disk},format=raw,if=none,id=store,cache=writethrough",
            "-device", "virtio-blk-pci,drive=store,disable-modern=on",
        ]
        output = bytearray()
        step = 0
        search_from = 0
        settle_until = None
        deadline = time.monotonic() + 60
        with subprocess.Popen(args, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as guest:
            fd = guest.stdout.fileno()
            started = False
            while True:
                ready, _, _ = select.select([fd], [], [], 0.2)
                if ready:
                    chunk = os.read(fd, 65536)
                    if not chunk:
                        break
                    output.extend(chunk)
                now = time.monotonic()
                if not started and b"[RT-SVC-START] svc=4 " in output:
                    started = True
                    settle_until = now
                elif started and step < len(steps):
                    send, marker, settle = steps[step]
                    if settle_until is not None and now >= settle_until:
                        guest.stdin.write(send)
                        guest.stdin.flush()
                        settle_until = None
                        if marker is None:
                            step += 1
                    elif marker is not None and marker in output[search_from:]:
                        # Advance past the marker so a later
                        # step cannot match the same
                        # occurrence; the full log is kept.
                        search_from += output[search_from:].index(marker) + len(marker)
                        step += 1
                        settle_until = now + settle
                if guest.poll() is not None:
                    while True:
                        chunk = os.read(fd, 65536)
                        if not chunk:
                            break
                        output.extend(chunk)
                    break
                if now > deadline:
                    guest.kill()
                    break
            code = guest.wait()
        log = build / "agent-guest.log"
        log.write_bytes(output)
        text = bytes(output).decode("utf-8", errors="replace")
        problems = []
        if code != 33:
            problems.append(f"exit code {code} != 33")
        if step != len(steps):
            problems.append(f"completed {step}/{len(steps)} steps")
        for marker in ("terminal=clean", "power_shutdown=1",
                       "[RT-AGENT]", "action=denied reason=operator-intent",
                       "detail=restart-queued",
                       "action=restart-spawned svc=4",
                       "action=restarted svc=4",
                       "act=denied:operator-intent", "restarts=1",
                       "task=completed",
                       "plan=execute/5", "why=first-remedy",
                       "tools=6"):
            if marker not in text:
                problems.append(f"missing {marker}")
        # FIX-AGT-03: spawn is recorded before, and
        # separately from, ack-confirmed completion.
        if ("action=restart-spawned svc=4" in text
                and "action=restarted svc=4" in text
                and text.index("action=restart-spawned svc=4")
                > text.index("action=restarted svc=4")):
            problems.append("restarted recorded before restart-spawned")
        try:
            check_operational(text, "production", "shutdown")
        except Exception as error:  # checker raises on mismatch
            problems.append(f"check_operational: {error}")
        if problems:
            print("AGT-01 guest proof FAILED:", "; ".join(problems))
            print(text[-4000:])
            return 1
        print("AGT-01 guest proof passed: operator-intent denial, "
              "autonomous policy-gated restart, audit, clean shutdown")
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
