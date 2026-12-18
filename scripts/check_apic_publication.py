#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Boot the terminal q35 image and independently walk its halted page tables."""

import argparse
import json
from pathlib import Path
import re
import signal
import subprocess
import time


BASE = 0xfffffe0000000000
PAGES = (0xfee00000, 0xfec00000)
FLAGS = (1 << 63) | 3
ACCESSED = 1 << 5
DONE = "[DEBUG] ZYROS_APIC_LIVE_VERIFIED"
PREFIX = "build/qemu-apic-publication-"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_log(serial, debug):
    require(debug.splitlines().count(DONE) == 1, "missing or repeated debug completion")
    for bad in ("[FAIL]", "[PANIC]", "_FAILED", "[APIC-RETAINED-ABORT]",
                "[APIC-PARENT-CAS-PROBE]", "buddy_apic_offline_subtree_frames_cleared"):
        require(bad not in serial + debug, f"unexpected terminal evidence {bad}")
    rows = [s for s in serial.splitlines() if s.startswith((
        "[APIC-LIVE-", "[STACK-CHECKPOINT] phase=buddy_apic_published "))]
    require(len(rows) == 5 and serial.splitlines()[-1] == rows[-1], "unexpected terminal sequence")
    entry, index, _ = check_mapping(serial, rows, terminal=True)
    return entry, index


# The host chooses the expected cut independently of guest output.
CUTS = {
    "qemu-exception": 1,
    "qemu-ist": 2,
    "qemu-cr3-rollback": 3,
    "qemu-hhdm-nx-rollback": 4,
    "qemu-buddy-capacity-free-blocks": 5,
    "qemu-buddy-capacity-bitmap": 0,
    "qemu-buddy-capacity-committed-descriptors": 0,
    "qemu-buddy-capacity-prepared-descriptors": 0,
}


CANCELLATIONS = {
    "qemu-buddy-capacity-bitmap": ("install", 0),
    "qemu-ist": ("partial", 1),
    "qemu-cr3-rollback": ("partial", 2),
    "qemu-hhdm-nx-rollback": ("partial", 3),
    "qemu-buddy-capacity-prepared-descriptors": ("flush", 4),
}


# Independent final-flush expectations. Each differs from the install cut.
FINAL_CUTS = {
    "qemu-buddy-capacity-bitmap": 2,
    "qemu-ist": 3,
    "qemu-cr3-rollback": 4,
    "qemu-hhdm-nx-rollback": 0,
    "qemu-buddy-capacity-prepared-descriptors": 1,
}


def check_cycle(serial, profile=None):
    """Require live proof, then unmap, then scrub and release in this order."""
    stack = "[STACK-CHECKPOINT] phase=buddy_apic_"
    clear = stack + "offline_subtree_frames_cleared "
    release = stack + "active_plan_frames_released "
    rows = [line for line in serial.splitlines() if line.startswith((
        "[APIC-LIVE-", stack + "published ", clear, release, "[APIC-RETAINED-ABORT]"))]
    require(profile is None or profile in CUTS, "unknown APIC cycle profile")
    cut = CUTS.get(profile, 0)
    cancel = CANCELLATIONS.get(profile)
    final_cut = FINAL_CUTS.get(profile)
    require(len(rows) == 9 + bool(cut) + 2 * bool(cancel) + 2 * (final_cut is not None) and "[FAIL]" not in serial,
            "missing or duplicate APIC cycle record")
    if cancel:
        stage, completed = cancel
        require(rows.pop(1) == f"[APIC-LIVE-CANCELLED] after={stage} "
                f"completed_invlpg={completed} held_tokens=3",
                "wrong cancellation boundary or incomplete TLB batch")
        require(rows.pop(1) == f"[APIC-LIVE-FLUSH-COMPLETE] prefix={completed} "
                f"suffix={4-completed} total=4 root_unchanged=1 held_tokens=3",
                "wrong post-install invalidation suffix or missing root proof")
    _, _, before = check_mapping(serial, rows, terminal=False, rollback=bool(cancel))
    if cut:
        active = before + 3 - max(0, cut - 2)
        require(rows.pop(5) == f"[APIC-LIVE-RESUMED] cleared={cut} remaining={5-cut} "
                f"active_tables={active} checked_words=1536 held_tokens=3 attempts=1",
                "incorrect APIC resume position or inventory")
    if final_cut is not None:
        require(rows.pop(5) == f"[APIC-LIVE-UNMAP-PAUSED] cleared=5 prefix={final_cut} held_tokens=3",
                "missing final invalidation pause or wrong prefix")
        require(rows.pop(5) == f"[APIC-LIVE-UNMAP-FLUSH] prefix={final_cut} suffix={4-final_cut} "
                "total=4 root_zero=1 zero_entries=1536 held_tokens=3",
                "incomplete final invalidation or detached-page proof")
    require(re.fullmatch(
        r"\[APIC-LIVE-UNMAPPED\] leaves=2 parents=3 zero_entries=1536 retries=[0-5] "
        rf"unmap_invlpg=4 tables_restored={before} target_aliases=0 guards=2 "
        r"held_tokens=3 root_zero=1 cpu_unchanged=1", rows[5]), "bad teardown proof")
    require(rows[6].startswith(clear) and rows[7].startswith(release)
            and rows[8].startswith("[APIC-RETAINED-ABORT] frames_cleared=3 zero_entries=1536 "
                                   "frames_released=3 free_frames=16 ")
            and rows[8].endswith(" status=passed"), "out-of-order reclaim")


def check_mapping(serial, rows, terminal, rollback=False):
    pub = re.fullmatch(r"\[APIC-LIVE-PUBLISHED\] parent_level=4 parent_index=508 "
                       r"entry=(0x[0-9a-f]{16}) publications=1 retries=0 pre_invlpg=4", rows[0])
    require(pub, "bad publication")
    entry = int(pub[1], 16)
    physical = entry & ~FLAGS
    require(entry == physical | FLAGS and 0x100000 <= physical < 256 << 20
            and physical % 4096 == 0, "invalid root child")
    pat = re.findall(r"^\[CPU-PAT\] available=1 raw=(0x[0-9a-f]+) uc_index=([0-7])\r?$",
                     serial, re.M)
    require(len(pat) == 1, "ambiguous PAT snapshot")
    raw, index = int(pat[0][0], 16), int(pat[0][1])
    require((raw >> (8 * index)) & 255 == 0, "selector is not exact UC")
    for i, pa in enumerate(PAGES):
        require(rows[1+i] == f"[APIC-LIVE-LEAF] va={BASE+4096*i:#018x} pa={pa:#018x} "
                f"pat_uc_index={index} bytes=4096 rw=1 supervisor=1 nx=1 global=0 aliases=1",
                "wrong q35 target, permissions or alias count")
    stack = re.fullmatch(r"\[STACK-CHECKPOINT\] phase=buddy_apic_published .+ stack_bytes=65536 "
                         r".+ high_water_bytes=(\d+) headroom_bytes=(\d+) canary_bytes=256", rows[3])
    require(stack and sum(map(int, stack.groups())) + 256 == 65536 and int(stack[2]) >= 32768,
            "invalid terminal stack checkpoint")
    require(not (terminal and rollback), "terminal image must hold a verified mapping")
    proof = ("[APIC-LIVE-ROLLBACK-ONLY] checked_words=1536" if rollback
             else "[APIC-LIVE-VERIFIED]")
    verified = re.fullmatch(re.escape(proof) + r" targets=2 guards=2 post_invlpg=4 "
                            r"tables_before=(\d+) tables_after=(\d+) held_tokens=3 free_frames=13 "
                            rf"cpu_unchanged=1 mmio_dereferences=0 terminal={int(terminal)}", rows[4])
    require(verified and int(verified[2]) == int(verified[1]) + 3 and int(verified[1]) > 0,
            "bad final inventory")
    return entry, index, int(verified[1])


def walk(root, installed, index, read):
    # Bound every monitor read to a RAM table. Never follow an MMIO leaf.
    seen = set()

    def table(address):
        require(0x100000 <= address < 256 << 20 and address % 4096 == 0
                and address not in seen, "invalid or shared table")
        seen.add(address)
        words = read(address)
        require(len(words) == 512, "short page")
        return words

    words = table(root)
    require(words[507] == 0 and words[508] & ~ACCESSED == installed, "root mismatch")
    entry = installed
    for level in (3, 2, 1):
        address = entry & ~FLAGS
        require(entry == address | FLAGS, "bad parent flags")
        words = table(address)
        if level > 1:
            require(not any(words[1:]), "extra intermediate entry")
            entry = words[0] & ~ACCESSED
        else:
            pat = ((index & 3) << 3) | ((index & 4) << 5)
            for i, pa in enumerate(PAGES):
                require(words[i] & ~ACCESSED == pa | FLAGS | pat, "bad hardware leaf")
            require(not any(words[2:]), "nonzero guard or unused slot")


def qmp(proc, command, **arguments):
    proc.stdin.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
    proc.stdin.flush()
    while True:
        msg = json.loads(proc.stdout.readline())
        if "event" not in msg:
            require("return" in msg, str(msg))
            return msg["return"]


def inspect(proc, installed, index, log):
    def monitor(command):
        reply = qmp(proc, "human-monitor-command", **{"command-line": command})
        print(command, reply, sep="\n", file=log, flush=True)
        return reply

    def read(address):
        words = []
        for line in monitor(f"xp /512gx {address:#x}").splitlines():
            location, values = line.split(":", 1)
            require(int(location, 16) == address + len(words)*8, "discontinuous table dump")
            words.extend(int(v, 16) for v in values.split())
        return words

    regs = monitor("info registers")
    fields = dict(re.findall(r"\b(CR3|HLT|CPL|RFL)=([0-9a-fA-F]+)", regs))
    require(fields["HLT"] == "1" and fields["CPL"] == "0"
            and not int(fields["RFL"], 16) & 512, "expected halted BSP with IF clear")
    walk(int(fields["CR3"], 16) & ~4095, installed, index, read)


def boot(iso, firmware):
    serial, debug, trace = [Path(PREFIX + s + ".log") for s in ("serial", "debugcon", "walk")]
    for path in (serial, debug, trace):
        path.unlink(missing_ok=True)
    cmd = ["qemu-system-x86_64"]
    for directory in firmware:
        cmd.extend(["-L", directory])
    cmd += ["-machine", "q35", "-smp", "1", "-m", "256M", "-nic", "none", "-boot", "d",
            "-cdrom", iso, "-display", "none", "-monitor", "none", "-serial", f"file:{serial}",
            "-debugcon", f"file:{debug}", "-global", "isa-debugcon.iobase=0xe9",
            "-no-reboot", "-no-shutdown", "-qmp", "stdio"]
    with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as proc:
        try:
            require("QMP" in json.loads(proc.stdout.readline()), "missing QMP greeting")
            qmp(proc, "qmp_capabilities")
            text = ""
            while proc.poll() is None:
                time.sleep(0.05)
                text = debug.read_text() if debug.exists() else ""
                if DONE in text or "_FAILED" in text or "[PANIC]" in text:
                    break
            require(proc.poll() is None, "QEMU exited before inspection")
            # Debug output precedes CLI/HLT. Wait until the BSP reaches it
            # instead of pausing between the last OUT and the HLT.
            if DONE in text:
                while "HLT=1" not in qmp(proc, "human-monitor-command",
                                         **{"command-line": "info registers"}):
                    time.sleep(0.01)
            qmp(proc, "stop")
            installed, index = check_log(serial.read_text(), debug.read_text())
            with trace.open("w") as log:
                inspect(proc, installed, index, log)
            qmp(proc, "quit")
            require(proc.wait(timeout=5) == 0, "QEMU shutdown failed")
        finally:
            if proc.poll() is None:
                proc.kill()
    print("QEMU APIC publication passed. Halted CR3 walk verified both guards and 1536 suffix entries.")


def timeout(*_):
    raise TimeoutError("terminal APIC test exceeded 45 seconds")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("iso", nargs="?")
    mode.add_argument("--cycle-log", type=Path)
    parser.add_argument("--firmware", action="append", default=[])
    parser.add_argument("--profile", choices=CUTS)
    args = parser.parse_args()
    signal.signal(signal.SIGALRM, timeout)
    signal.alarm(45)
    if args.cycle_log:
        check_cycle(args.cycle_log.read_text(), args.profile or args.cycle_log.name.removesuffix("-serial.log"))
    else:
        boot(args.iso, args.firmware)
