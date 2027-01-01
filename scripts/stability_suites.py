#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STB-01 (ADR-109) stability suites, strengthened by
TEST-01 (ADR-114).

Four separate suites over the production (serial)
kernel, each boot judged by the strict FIX-01 verdict
(`check_stability_boot.verdict`: QEMU debug-exit status
33, `terminal=clean`, `power_shutdown=1`, no
`[RT-FAIL]`, shared operational checker), the suite's
own reply-marker counts, and semantic checks on the
parsed replies (TEST-01): health node id/boot/uptime
must be consistent and actually advance, mixed ping
must report 4/4 replies, status must show netsvc
running, churn must reap what it spawns within a
bounded retained-frame delta, and boot-loop boots on
one disk must keep the node id while the boot count
increments by exactly one per boot. Marker presence
alone previously accepted an idle log whose two health
replies carried identical uptime and a mixed log whose
ping reported 0/4. A failed boot log is preserved
under `build/` and the suite stops there.

  boot-loop  N clean boots back to back on one disk
             (identity/boot-count persistence across
             boots), or boots until a seconds budget
             elapses (the long-run profile).
  idle       one boot: health, idle `--seconds`, health
             again, clean shutdown. Proves the
             operational idle/watchdog path over time.
  mixed      one boot, `--count` cycles of the operator
             surface: help/health/status/spawn, note
             write+read, net status, ping, service
             restart. (`udp` is excluded: without a host
             peer it only proves a deadline, and the
             demo peer proof already covers echoes.)
  churn      one boot, `--count` cycles of process
             spawn/reap (`spawn`, ELF exit 42 reaped)
             plus a netsvc restart each cycle, then a
             stop/start pair and one operator `kill`
             cycle (killsvc budget exhausts by design,
             so exactly once), clean shutdown.

Examples:
  python3 scripts/stability_suites.py --suite all --count 3
  python3 scripts/stability_suites.py --suite idle --seconds 600
  python3 scripts/stability_suites.py --suite boot-loop --seconds 3600

Not part of CI (wall-clock QEMU); the bounded in-CI
proofs stay the host tests and the serial production
test. `scripts/stability-long-run.sh` delegates to the
boot-loop budget mode.
"""
import argparse
import os
from pathlib import Path
import re
import select
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_stability_boot import verdict

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
READY_MARKER = b"[RT-SVC-START] svc=4 "
HEALTH_MARKER = "health: id="
SUITES = ("boot-loop", "idle", "mixed", "churn")


class Step:
    """One operator step: optional idle, optional command
    line, optional reply marker that must appear once
    more than before the command was sent."""

    def __init__(self, command=None, expect=None, sleep=0.0):
        self.command = command
        self.expect = expect
        self.sleep = sleep

    def __repr__(self):
        return (f"Step(command={self.command!r}, "
                f"expect={self.expect!r}, sleep={self.sleep!r})")

    def __eq__(self, other):
        return (isinstance(other, Step)
                and (self.command, self.expect, self.sleep)
                == (other.command, other.expect, other.sleep))


def _shutdown():
    return Step("shutdown")


def plan_boot(suite, count=1, seconds=0.0):
    """Steps for one boot of `suite` (pure; host-tested).

    `count` is cycles for mixed/churn and ignored by
    boot-loop/idle; `seconds` is the idle duration.
    Every plan ends with exactly one shutdown and no
    step after it.
    """
    if suite == "boot-loop":
        return [Step("health", HEALTH_MARKER), _shutdown()]
    if suite == "idle":
        return [Step("health", HEALTH_MARKER),
                Step(sleep=float(seconds)),
                Step("health", HEALTH_MARKER),
                _shutdown()]
    if suite == "mixed":
        steps = []
        for _ in range(count):
            steps += [
                Step("help", "commands: help health status"),
                Step("health", HEALTH_MARKER),
                Step("status", "status: fault="),
                Step("spawn", "spawn: exit=42"),
                Step("write note stb-mixed", "note: stored"),
                Step("read note", "note: stb-mixed"),
                Step("net status", "net: mac="),
                Step("ping 10.0.2.2", "ping: replies="),
                Step("svc restart net", "svc restart net: running"),
            ]
        return steps + [_shutdown()]
    if suite == "churn":
        steps = []
        for _ in range(count):
            steps += [
                Step("spawn", "spawn: exit=42"),
                Step("svc restart net", "svc restart net: running"),
            ]
        steps += [
            Step("svc stop net", "svc stop net: stopped"),
            Step("svc start net", "svc start net: running"),
            Step("kill", "kill: status=265 restarted=1"),
            Step("health", HEALTH_MARKER),
            Step("status", "status: fault="),
            _shutdown(),
        ]
        return steps
    raise ValueError(f"unknown suite {suite!r}")


def expected_markers(suite, count=1):
    """Reply-marker counts one clean boot log must carry
    (pure; the suite-level verdict on top of FIX-01)."""
    if suite == "boot-loop":
        return {HEALTH_MARKER: 1}
    if suite == "idle":
        return {HEALTH_MARKER: 2}
    if suite == "mixed":
        return {
            "commands: help health status": count,
            HEALTH_MARKER: count,
            "status: fault=": count,
            "spawn: exit=42": count,
            "note: stored": count,
            "note: stb-mixed": count,
            "net: mac=": count,
            "ping: replies=": count,
            "svc restart net: running": count,
        }
    if suite == "churn":
        return {
            "spawn: exit=42": count,
            "svc restart net: running": count,
            "svc stop net: stopped": 1,
            "svc start net: running": 1,
            "kill: status=265 restarted=1": 1,
            HEALTH_MARKER: 1,
            "status: fault=": 1,
        }
    raise ValueError(f"unknown suite {suite!r}")


# No line anchor: console replies can interleave with
# [RT-] records on the same serial line.
HEALTH_RE = re.compile(
    r"health: id=([0-9a-f]{16}) boot=(\d+) up=(\d+) ")
STATUS_RE = re.compile(r"status: ([^\r\n]*)")
PING_RE = re.compile(
    r"ping: replies=(\d+)/4 arp=(\w+) drops=(\d+) "
    r"timeout=(\d+)")
RESULT_RE = re.compile(r"^\[RT-RESULT\] terminal=clean (.*)$",
                       re.MULTILINE)
# Churn retained-frame bound: a clean production boot
# retains the running services' frames (buddy_delta 95
# in the serial proof); churn cycles must not leak
# beyond a generous multiple of that.
CHURN_BUDDY_DELTA_MAX = 512


def parse_health(serial):
    """Health replies as (node_id, boot, uptime) tuples
    in log order (pure)."""
    return [(node, int(boot), int(up))
            for node, boot, up in HEALTH_RE.findall(serial)]


def _result_fields(serial):
    match = RESULT_RE.search(serial)
    if not match:
        return {}
    fields = {}
    for token in match.group(1).split():
        if "=" in token:
            name, _, value = token.partition("=")
            fields[name] = value
    return fields


def _check_health_identity(health):
    if not health:
        return "no parseable health reply"
    node, boot, _ = health[0]
    if node == "0" * 16:
        return "health node id is zero (recovery identity)"
    if boot < 1:
        return f"health boot count {boot} < 1"
    for other_node, other_boot, _ in health[1:]:
        if other_node != node:
            return "health node id changed within one boot"
        if other_boot != boot:
            return "health boot count changed within one boot"
    return None


def check_suite_log(suite, count, serial, qemu_exit,
                    seconds=0.0):
    """Strict verdict for one suite boot: the FIX-01
    boot verdict, exact suite marker counts, and the
    TEST-01 semantic reply checks. `seconds` is the
    idle duration (idle suite only)."""
    ok, reason = verdict(serial, qemu_exit)
    if not ok:
        return False, reason
    for marker, want in expected_markers(suite, count).items():
        got = serial.count(marker)
        if got != want:
            return False, f"marker {marker!r} count {got} != {want}"
    health = parse_health(serial)
    problem = _check_health_identity(health)
    if problem:
        return False, problem
    if suite == "idle":
        if len(health) != 2:
            return False, f"idle health replies {len(health)} != 2"
        gained = health[1][2] - health[0][2]
        # Nominal 1 tick = 1 ms; require at least half
        # the idle duration in ticks so a frozen or
        # replayed uptime cannot pass, without making
        # host scheduling jitter a failure.
        minimum = max(1, int(seconds * 500))
        if gained < minimum:
            return False, (f"idle uptime gained {gained} ticks "
                           f"< {minimum} for {seconds:g}s idle")
    elif suite == "mixed":
        pings = PING_RE.findall(serial)
        if len(pings) != count:
            return False, f"mixed ping replies {len(pings)} != {count}"
        for replies, arp, _drops, timeout in pings:
            if replies != "4" or arp != "ok" or timeout != "0":
                return False, (f"mixed ping replies={replies}/4 "
                               f"arp={arp} timeout={timeout}, "
                               "want 4/4 arp=ok timeout=0")
        for status in STATUS_RE.findall(serial):
            if "net=running/" not in status:
                return False, f"mixed status netsvc not running: {status!r}"
        ups = [up for _, _, up in health]
        if any(later <= earlier
               for earlier, later in zip(ups, ups[1:])):
            return False, f"mixed health uptime not increasing: {ups}"
    elif suite == "churn":
        fields = _result_fields(serial)
        try:
            spawn_ok = int(fields["spawn_ok"])
            reaps = int(fields["reaps"])
            buddy_delta = int(fields["buddy_delta"])
        except (KeyError, ValueError):
            return False, "churn result lacks spawn/reap/buddy fields"
        if spawn_ok < count or reaps < count:
            return False, (f"churn spawn_ok={spawn_ok} reaps={reaps} "
                           f"< {count} cycles")
        if reaps > spawn_ok:
            return False, f"churn reaps={reaps} > spawn_ok={spawn_ok}"
        if buddy_delta > CHURN_BUDDY_DELTA_MAX:
            return False, (f"churn buddy_delta={buddy_delta} > "
                           f"{CHURN_BUDDY_DELTA_MAX} (frame leak?)")
        statuses = STATUS_RE.findall(serial)
        if len(statuses) != 1 or "net=running/" not in statuses[0]:
            return False, "churn final status netsvc not running"
    return True, "clean"


def check_boot_sequence(previous, serial):
    """Boot-loop cross-boot identity (TEST-01): on one
    shared disk the node id must persist and the boot
    count must increment by exactly one. `previous` is
    the prior boot's (node_id, boot) or None for the
    first boot. Returns (ok, reason, current)."""
    health = parse_health(serial)
    problem = _check_health_identity(health)
    if problem:
        return False, problem, previous
    current = (health[0][0], health[0][1])
    if previous is not None:
        if current[0] != previous[0]:
            return False, ("boot-loop node id changed "
                           f"{previous[0]} -> {current[0]}"), current
        if current[1] != previous[1] + 1:
            return False, ("boot-loop boot count "
                           f"{previous[1]} -> {current[1]}, "
                           "want exactly +1"), current
    return True, "clean", current


def qemu_args(iso, disk):
    """Production QEMU shape, identical to the former
    stability-long-run.sh invocation (pure)."""
    return [
        "qemu-system-x86_64", "-machine", "q35", "-smp", "1",
        "-m", "256M", "-cdrom", str(iso), "-boot", "d",
        "-serial", "stdio", "-display", "none",
        "-monitor", "none", "-no-reboot",
        "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
        "-drive", f"file={disk},format=raw,if=none,"
                  "id=nv07disk,cache=writethrough",
        "-device", "virtio-blk-pci,drive=nv07disk,disable-modern=on",
        "-netdev", "user,id=nw02net",
        "-device", "virtio-net-pci,netdev=nw02net,"
                   "disable-modern=on,mac=52:54:00:12:34:56",
    ]


def run_boot(steps, iso, disk, step_timeout, boot_timeout):
    """Drive one boot; return (qemu_exit, log_bytes,
    failure_reason_or_None)."""
    output = bytearray()
    deadline = time.monotonic() + boot_timeout
    failure = None
    with subprocess.Popen(qemu_args(iso, disk),
                          stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as guest:
        fd = guest.stdout.fileno()

        def pump(until):
            while time.monotonic() < until:
                if guest.poll() is not None:
                    break
                ready, _, _ = select.select([fd], [], [], 0.1)
                if ready:
                    chunk = os.read(fd, 65536)
                    if not chunk:
                        break
                    output.extend(chunk)

        def wait_marker(marker, want, timeout):
            until = min(deadline, time.monotonic() + timeout)
            while output.count(marker) < want:
                if guest.poll() is not None or time.monotonic() >= until:
                    return False
                pump(min(until, time.monotonic() + 0.2))
            return True

        # Firmware may eat input sent before init starts
        # services; wait for netsvc start like the serial
        # production test does.
        if not wait_marker(READY_MARKER, 1, step_timeout):
            failure = "guest never reached netsvc start"
        else:
            for step in steps:
                if step.sleep:
                    pump(min(deadline, time.monotonic() + step.sleep))
                if step.command is None:
                    continue
                marker = step.expect.encode() if step.expect else None
                before = output.count(marker) if marker else 0
                try:
                    guest.stdin.write(step.command.encode() + b"\r")
                    guest.stdin.flush()
                except BrokenPipeError:
                    failure = f"guest exited before {step.command!r}"
                    break
                if marker and not wait_marker(marker, before + 1,
                                              step_timeout):
                    failure = (f"no reply {step.expect!r} to "
                               f"{step.command!r}")
                    break
        if guest.poll() is None:
            pump(deadline)
        try:
            # EOF on stdout can precede the reap by a
            # moment; wait for the exit status instead of
            # racing poll() against it.
            code = guest.wait(
                timeout=max(0.0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            failure = failure or "boot timeout, guest still running"
            guest.kill()
            code = guest.wait()
        # Drain whatever the guest printed while exiting.
        while True:
            ready, _, _ = select.select([fd], [], [], 0.1)
            if not ready:
                break
            chunk = os.read(fd, 65536)
            if not chunk:
                break
            output.extend(chunk)
    return code, bytes(output), failure


def build_kernel():
    env = dict(os.environ)
    env["PATH"] = f"{Path.home() / '.cargo' / 'bin'}:{env['PATH']}"
    env["ZYROS_SCENARIO"] = "serial"
    subprocess.run(["cargo", "build", "--locked", "--release"],
                   cwd=ROOT, env=env, check=True)
    subprocess.run(["bash", "scripts/make-iso.sh"], cwd=ROOT,
                   env=env, check=True, stdout=subprocess.DEVNULL)


def run_suite(suite, count, seconds, disk, step_timeout,
              boot_timeout):
    """Run one suite; return True when every boot is
    clean under the strict verdict."""
    iso = BUILD / "zyros.iso"
    if disk is None:
        disk = BUILD / f"stability-{suite}.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
    elif not disk.exists():
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
    steps = plan_boot(suite, count=count, seconds=seconds)
    budget_deadline = None
    boots_wanted = count if suite == "boot-loop" else 1
    if suite == "boot-loop" and seconds:
        # Long-run profile: boots back to back until the
        # budget elapses, always at least one boot.
        budget_deadline = time.monotonic() + seconds
        boots_wanted = None
    boot = 0
    previous_identity = None
    while boots_wanted is None or boot < boots_wanted:
        boot += 1
        started = time.monotonic()
        code, log, failure = run_boot(
            steps, iso, disk, step_timeout,
            boot_timeout or max(120.0, seconds + 120.0))
        serial = log.decode("utf-8", errors="replace")
        ok, reason = check_suite_log(
            suite, count if suite in ("mixed", "churn") else 1,
            serial, code, seconds=seconds)
        if ok and suite == "boot-loop":
            ok, reason, previous_identity = check_boot_sequence(
                previous_identity, serial)
        if failure:
            ok, reason = False, failure
        elapsed = time.monotonic() - started
        if not ok:
            preserved = BUILD / f"stability-failed-{suite}-boot{boot}.log"
            preserved.write_bytes(log)
            print(f"FAIL: {suite} boot {boot} not clean "
                  f"(qemu exit {code}): {reason}; "
                  f"log preserved at {preserved}", file=sys.stderr)
            tail = serial.splitlines()[-20:]
            print("\n".join(tail), file=sys.stderr)
            return False
        print(f"{suite} boot {boot}: clean shutdown "
              f"({elapsed:.1f}s, qemu exit {code})")
        if budget_deadline is not None \
                and time.monotonic() >= budget_deadline:
            break
    print(f"PASS: {suite} {boot} clean boot(s)")
    return True


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", default="all",
                        choices=SUITES + ("all",))
    parser.add_argument("--count", type=int, default=None,
                        help="boots (boot-loop) or cycles "
                             "(mixed/churn); defaults 5/3/10")
    parser.add_argument("--seconds", type=float, default=0.0,
                        help="idle duration, or boot-loop "
                             "budget when set")
    parser.add_argument("--disk", type=Path, default=None,
                        help="disk image to keep/reuse instead "
                             "of a fresh per-suite image")
    parser.add_argument("--step-timeout", type=float, default=30.0)
    parser.add_argument("--boot-timeout", type=float, default=0.0,
                        help="per-boot cap (0 = derived)")
    parser.add_argument("--no-build", action="store_true",
                        help="reuse build/zyros.iso as-is")
    parser.add_argument("--dry-run", action="store_true",
                        help="print the plan and exit")
    args = parser.parse_args(argv)
    suites = SUITES if args.suite == "all" else (args.suite,)
    defaults = {"boot-loop": 5, "idle": 1, "mixed": 3, "churn": 10}
    BUILD.mkdir(exist_ok=True)
    if args.dry_run:
        for suite in suites:
            count = args.count or defaults[suite]
            print(f"{suite} count={count} seconds={args.seconds:g}")
            for step in plan_boot(suite, count=count,
                                  seconds=args.seconds):
                print(f"  {step!r}")
        return 0
    if not args.no_build:
        build_kernel()
    for suite in suites:
        count = args.count or defaults[suite]
        seconds = args.seconds
        if suite == "idle" and not seconds:
            seconds = 30.0
        if suite != "boot-loop" and suite != "idle":
            seconds = 0.0
        if not run_suite(suite, count, seconds, args.disk,
                         args.step_timeout, args.boot_timeout):
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
