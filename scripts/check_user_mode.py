#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay UM-01 ring-3 entry/exit evidence; enforce isolation.

Records must appear exactly once in the user-mode profile log and
nowhere else. Accounting is recomputed from the scripted parameters
(ADR-080): exactly six user leaves, two entries, one clean exit, one
isolation-probe kill, and candidate-frame reclamation is joined with
the normal retained record that follows the switch back and
the GATE-01 production activation.
"""

import argparse
from pathlib import Path
import re
import sys

PROFILE = "qemu-user-mode"
EXPECTED_BLOCKER_MASK = 1 << 19
USER_LEAVES = 6
WINDOW_FRAMES = 6
EXPECTED_SUM = 500500
CODE_VA = 0x400000
STACK_BASE = 0x403000
STACK_TOP = 0x407000

BASE = re.compile(
    r"\[UMODE-BASE\] blocker_mask=(\d+) blockers=21 candidate_capacity=(\d+) "
    r"candidate_used=(\d+) mappings=(\d+) guards=(\d+) user_leaves=0 "
    r"pmm_allocated=(\d+) smep_advertised=([01]) smap_advertised=([01]) "
    r"production_no_go=1"
)
LOAD = re.compile(
    r"\[UMODE-LOAD\] candidate_active=1 if=0 user_cs=(0x[0-9a-f]{16}) "
    r"user_ss=(0x[0-9a-f]{16}) mappings=(\d+) guards=(\d+) user_leaves=(\d+) "
    r"smep_enabled=([01]) smap_enabled=([01])"
)
EXIT = re.compile(
    r"\[UMODE-EXIT\] code=0 sum=(\d+) cs=(0x[0-9a-f]{16}) "
    r"ss=(0x[0-9a-f]{16}) user_rsp=(0x[0-9a-f]{16}) entries=1 exits=1"
)
KILL = re.compile(
    r"\[UMODE-KILL\] vector=14 error=5 cr2=(0x[0-9a-f]{16}) "
    r"rip=(0x[0-9a-f]{16}) cs=(0x[0-9a-f]{16}) entries=2 kills=1 resumed=0"
)
RESULT = re.compile(
    r"\[UMODE-RESULT\] entries=2 exits=1 kills=1 faults=1 sum=(\d+) "
    r"mappings=(\d+) guards=(\d+) user_leaves=0 frames_claimed=(\d+) "
    r"frames_returned=(\d+) pmm_allocated=(\d+) candidate_capacity=(\d+) "
    r"entry_watermark=(\d+) old_root_restored=1 descriptors_removed=1 "
    r"rsp0_restored=1 gate_removed=1 reclaim_pending=1 "
    r"production_no_go=1 retained=0"
)
RETAINED = re.compile(
    r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=(\d+) used=(\d+) "
    r"retained=(\d+) returned=(\d+) root_active_production=1 root_was_active_user=1 "
    r"returned_after_switch_back=1 additions_removed=1"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_user_mode(serial):
    require("[UMODE-FAIL]" not in serial, "user-mode failure record present")
    # APIC-LIVE publication records come from the buddy page-table
    # experiment every buddy profile runs; timer/scheduler records
    # would mean the profile was not isolated.
    for foreign in ("[CR3S-", "[CR3G-", "[SCHEDPOL-", "[SCHED-",
                    "[APIC-PERIODIC-", "[UPROC-", "[UPRE-", "[USCHED-"):
        require(foreign not in serial,
                f"foreign records {foreign} inside the user-mode profile")
    for prefix in ("[UMODE-BASE]", "[UMODE-LOAD]", "[UMODE-EXIT]",
                   "[UMODE-KILL]", "[UMODE-RESULT]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    base = BASE.search(serial)
    load = LOAD.search(serial)
    exit_ = EXIT.search(serial)
    kill = KILL.search(serial)
    result = RESULT.search(serial)
    retained_rec = RETAINED.search(serial)
    for name, match in (("BASE", base), ("LOAD", load), ("EXIT", exit_),
                        ("KILL", kill), ("RESULT", result),
                        ("RETAINED", retained_rec)):
        require(match is not None, f"malformed or missing {name} record")
    order = [m.start() for m in (base, load, exit_, kill, result, retained_rec)]
    require(order == sorted(order), "records out of order")

    (mask, capacity, used, mappings, guards, pmm_allocated,
     smep_adv, smap_adv) = (int(v) for v in base.groups())
    require(mask == EXPECTED_BLOCKER_MASK,
            "blocker mask is not exactly the production NO-GO bit")
    require(capacity > 0 and 0 < used <= capacity, "candidate geometry invalid")
    require(mappings > 0, "candidate has no mappings")
    require(pmm_allocated == capacity,
            "PMM baseline is not exactly the candidate frames")

    user_cs = int(load.group(1), 16)
    user_ss = int(load.group(2), 16)
    load_mappings, load_guards, load_leaves = (int(v) for v in load.groups()[2:5])
    smep_enabled, smap_enabled = (int(v) for v in load.groups()[5:7])
    require(user_cs & 0x3 == 0x3 and user_ss & 0x3 == 0x3,
            "user selectors are not RPL 3")
    require(user_ss == user_cs + 8, "user data selector is not code + 8")
    require(load_mappings == mappings + USER_LEAVES,
            "mapping delta is not exactly the user window")
    require(load_guards == guards + 1, "guard delta is not exactly one")
    require(load_leaves == USER_LEAVES, "user leaf count mismatch")
    require(smep_enabled == smep_adv, "SMEP enable does not match advertisement")
    require(smap_enabled == smap_adv, "SMAP enable does not match advertisement")

    exit_sum = int(exit_.group(1))
    require(exit_sum == EXPECTED_SUM, "blob sum does not recompute")
    require(int(exit_.group(2), 16) == user_cs, "exit CS mismatch")
    require(int(exit_.group(3), 16) == user_ss, "exit SS mismatch")
    exit_rsp = int(exit_.group(4), 16)
    require(STACK_BASE < exit_rsp <= STACK_TOP, "exit user RSP outside stack")

    kill_cr2 = int(kill.group(1), 16)
    kill_rip = int(kill.group(2), 16)
    require(kill_cr2 >= 0xFFFF800000000000, "probe CR2 is not a kernel-half VA")
    require(CODE_VA <= kill_rip < CODE_VA + 0x1000,
            "probe RIP outside the blob code page")
    require(int(kill.group(3), 16) == user_cs, "kill CS mismatch")

    (r_sum, r_mappings, r_guards, claimed, returned, r_pmm,
     r_capacity, watermark) = (int(v) for v in result.groups())
    require(r_sum == EXPECTED_SUM, "result sum mismatch")
    require(r_mappings == mappings and r_guards == guards,
            "additions not removed to baseline")
    require(claimed == WINDOW_FRAMES and returned == WINDOW_FRAMES,
            "window frame accounting mismatch")
    require(r_pmm == pmm_allocated, "PMM baseline not restored")
    require(r_capacity == capacity, "result capacity mismatch")
    require(0 < watermark < 16 * 1024, "entry-stack watermark invalid")

    rcap, rused, retained, rreturned = (int(v) for v in retained_rec.groups())
    require(rcap == capacity and rused == used, "retained geometry mismatch")
    require(retained == used and retained + rreturned == capacity,
            "live candidate frames not exactly retained")
    return {
        "capacity": capacity,
        "used": used,
        "mappings": mappings,
        "user_cs": user_cs,
        "sum": exit_sum,
        "entry_watermark": watermark,
    }


def replay(directory, require_user_mode):
    directory = Path(directory)
    profile_log = directory / f"{PROFILE}-serial.log"
    for path in sorted(directory.glob("qemu-*-serial.log")):
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != profile_log.name:
            require("[UMODE-" not in data,
                    f"user-mode records outside probe in {path.name}")
            require("[UPROC-" not in data or path.name == "qemu-user-process-serial.log",
                    f"user-process records outside probe in {path.name}")
            require("[UPRE-" not in data or path.name == "qemu-user-preempt-serial.log",
                    f"user-preempt records outside probe in {path.name}")
            require("[USCHED-" not in data or path.name == "qemu-unified-sched-serial.log",
                    f"unified-sched records outside probe in {path.name}")
    if require_user_mode or profile_log.exists():
        require(profile_log.exists(), "user-mode serial log missing")
        evidence = check_user_mode(
            profile_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "user-mode replay OK: capacity={capacity} used={used} "
            "mappings={mappings} user_cs=0x{user_cs:x} sum={sum} "
            "entry_watermark={entry_watermark}".format(**evidence)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-user-mode", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_user_mode)
    except CheckError as error:
        print(f"user-mode check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
