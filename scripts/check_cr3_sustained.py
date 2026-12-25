#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay CR3-01 sustained candidate-root evidence; enforce isolation.

Records must appear exactly once in the cr3-sustained profile log and
nowhere else. Accounting is recomputed from the scripted workload
parameters (ADR-078), and candidate-frame reclamation is joined with
the normal retained record that follows the switch back and
the GATE-01 production activation.
"""

import argparse
from pathlib import Path
import re
import sys

PROFILE = "qemu-cr3-sustained"
EXPECTED_BLOCKER_MASK = 1 << 19
ZONE_FRAMES = 32
HEAP_BLOCKS = 64
BUDDY_PAIRS = 8
GUARD_CR2 = "0x00007ffffffff000"

BASE = re.compile(
    r"\[CR3S-BASE\] blocker_mask=(\d+) blockers=21 candidate_capacity=(\d+) "
    r"candidate_used=(\d+) mappings=(\d+) pmm_allocated=(\d+) zone_frames=(\d+) "
    r"guard_unmapped=1 smep_advertised=([01]) smap_advertised=([01]) "
    r"production_no_go=1"
)
LOAD = re.compile(
    r"\[CR3S-LOAD\] candidate_active=1 if=0 smep_enabled=([01]) "
    r"smap_enabled=([01]) serial_under_candidate=1"
)
UNDER = re.compile(
    r"\[CR3S-UNDER\] heap_allocations=(\d+) heap_frees=(\d+) heap_live=0 "
    r"double_free_rejected=1 buddy_pairs=(\d+) buddy_free=(\d+) "
    r"hhdm_readback=1"
)
FAULT = re.compile(
    r"\[CR3S-FAULT\] vector=14 error=0 cr2=(0x[0-9a-f]+) "
    r"candidate_active=1 authorized=1 status=resume"
)
RESULT = re.compile(
    r"\[CR3S-RESULT\] switches_to_candidate=1 switches_back=1 "
    r"heap_allocations=(\d+) heap_frees=(\d+) buddy_claims=(\d+) "
    r"buddy_returns=(\d+) guard_faults=1 fault_error=0 "
    r"old_root_restored=1 pmm_allocated=(\d+) candidate_capacity=(\d+) "
    r"reclaim_pending=1 production_no_go=1 retained=0"
)
RETAINED = re.compile(
    r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=(\d+) used=(\d+) "
    r"retained=(\d+) returned=(\d+) root_active_production=1 root_was_active_sustained=1 "
    r"returned_after_switch_back=1"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_sustained(serial):
    require("[CR3S-FAIL]" not in serial, "sustained failure record present")
    require("[CR3G-" not in serial,
            "CR3-02 records inside the sustained profile")
    require("[UMODE-" not in serial,
            "UM-01 records inside the sustained profile")
    require("[UPROC-" not in serial,
            "UM-02a records inside the sustained profile")
    require("[UPRE-" not in serial,
            "UM-02b records inside the sustained profile")
    require("[USCHED-" not in serial,
            "NV-01a records inside the sustained profile")
    for prefix in ("[CR3S-BASE]", "[CR3S-LOAD]", "[CR3S-UNDER]",
                   "[CR3S-FAULT]", "[CR3S-RESULT]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    base = BASE.search(serial)
    load = LOAD.search(serial)
    under = UNDER.search(serial)
    fault = FAULT.search(serial)
    result = RESULT.search(serial)
    retained_rec = RETAINED.search(serial)
    for name, match in (("BASE", base), ("LOAD", load), ("UNDER", under),
                        ("FAULT", fault), ("RESULT", result),
                        ("RETAINED", retained_rec)):
        require(match is not None, f"malformed or missing {name} record")
    order = [m.start() for m in (base, load, under, fault, result, retained_rec)]
    require(order == sorted(order), "records out of order")

    (mask, capacity, used, mappings, pmm_allocated, zone_frames,
     smep_adv, smap_adv) = (int(v) for v in base.groups())
    require(mask == EXPECTED_BLOCKER_MASK,
            "blocker mask is not exactly the production NO-GO bit")
    require(capacity > 0 and 0 < used <= capacity, "candidate geometry invalid")
    require(mappings > 0, "candidate has no mappings")
    require(pmm_allocated == capacity,
            "PMM baseline is not exactly the candidate frames")
    require(zone_frames == ZONE_FRAMES, "zone frame count mismatch")

    smep_enabled, smap_enabled = (int(v) for v in load.groups())
    require(smep_enabled == smep_adv, "SMEP enable does not match advertisement")
    require(smap_enabled == smap_adv, "SMAP enable does not match advertisement")

    heap_allocs, heap_frees, buddy_pairs, buddy_free = (
        int(v) for v in under.groups())
    require(heap_allocs == HEAP_BLOCKS and heap_frees == HEAP_BLOCKS,
            "heap accounting does not recompute")
    require(buddy_pairs == BUDDY_PAIRS, "buddy pair count mismatch")
    require(buddy_free == ZONE_FRAMES, "buddy zone not restored")

    require(fault.group(1) == GUARD_CR2, "guard fault CR2 mismatch")

    (r_heap_allocs, r_heap_frees, claims, returns, r_pmm,
     r_capacity) = (int(v) for v in result.groups())
    require(r_heap_allocs == HEAP_BLOCKS and r_heap_frees == HEAP_BLOCKS,
            "result heap accounting mismatch")
    require(claims == BUDDY_PAIRS and returns == BUDDY_PAIRS,
            "result buddy accounting mismatch")
    require(r_pmm == pmm_allocated, "PMM baseline not restored")
    require(r_capacity == capacity, "result capacity mismatch")

    rcap, rused, retained, returned = (int(v) for v in retained_rec.groups())
    require(rcap == capacity and rused == used, "retained geometry mismatch")
    require(retained == used and retained + returned == capacity,
            "live candidate frames not exactly retained")
    return {
        "capacity": capacity,
        "used": used,
        "mappings": mappings,
        "heap_allocations": heap_allocs,
        "buddy_pairs": buddy_pairs,
    }


def replay(directory, require_sustained):
    directory = Path(directory)
    profile_log = directory / f"{PROFILE}-serial.log"
    for path in sorted(directory.glob("qemu-*-serial.log")):
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != profile_log.name:
            require("[CR3S-" not in data,
                    f"sustained records outside probe in {path.name}")
            require("[CR3G-" not in data or path.name == "qemu-cr3-scheduler-serial.log",
                    f"cr3-scheduler records outside probe in {path.name}")
            require("[UMODE-" not in data or path.name == "qemu-user-mode-serial.log",
                    f"user-mode records outside probe in {path.name}")
            require("[UPROC-" not in data or path.name == "qemu-user-process-serial.log",
                    f"user-process records outside probe in {path.name}")
            require("[UPRE-" not in data or path.name == "qemu-user-preempt-serial.log",
                    f"user-preempt records outside probe in {path.name}")
            require("[USCHED-" not in data or path.name == "qemu-unified-sched-serial.log",
                    f"unified-sched records outside probe in {path.name}")
    if require_sustained or profile_log.exists():
        require(profile_log.exists(), "cr3-sustained serial log missing")
        evidence = check_sustained(
            profile_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "cr3-sustained replay OK: capacity={capacity} used={used} "
            "mappings={mappings} heap_allocations={heap_allocations} "
            "buddy_pairs={buddy_pairs}".format(**evidence)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-cr3-sustained", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_cr3_sustained)
    except CheckError as error:
        print(f"cr3-sustained check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
