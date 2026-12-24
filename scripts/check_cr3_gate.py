#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay GATE-01 production CR3 activation evidence; enforce isolation.

Every non-rollback boot runs the production gate (ADR-083): the
pre-gate readiness audit is NO-GO with blocker 19 only
(mask 524288), the production rollback probe restores the old root,
the gate re-evaluates to GO (mask 0, 21 passed checks), the
candidate root is committed permanently, and its live table frames
are retained (retained == used, retained + returned == capacity)
instead of reclaimed. The cr3-rollback profile is unchanged: it
stays NO-GO and emits no GATE records at all. The terminal
apic-publication profile halts inside the Buddy page-table
experiment before the gate point, so it is the only other log
allowed to have no GATE records; any other log present in the
replay directory must carry the complete gate set exactly once.
"""

import argparse
from pathlib import Path
import re
import sys

NORMAL_LOG = "qemu-normal-serial.log"
ROLLBACK_LOG = "qemu-cr3-rollback-serial.log"
TERMINAL_APIC_LOG = "qemu-apic-publication-serial.log"
PRE_GATE_BLOCKER_MASK = 1 << 19
EXPECTED_PASSED_CHECKS = 21

PENDING = "[GATE-PENDING] Pre-gate readiness is NO-GO with blocker 19 only"
BASE = re.compile(
    r"\[GATE-BASE\] old_root=(0x[0-9a-f]{16}) "
    r"candidate_root=(0x[0-9a-f]{16}) blocker_mask=(\d+) "
    r"mappings=(\d+) capacity=(\d+) used=(\d+)"
)
ROLLBACK = re.compile(
    r"\[GATE-ROLLBACK\] candidate_active=1 restored=1 "
    r"old_cr3=(0x[0-9a-f]{16}) candidate_cr3=(0x[0-9a-f]{16}) "
    r"rollback_verified=1"
)
GO = re.compile(
    r"\[GATE-GO\] decision=GO blockers=0 passed_checks=(\d+) "
    r"blocker_mask=0"
)
ACTIVE = re.compile(
    r"\[GATE-ACTIVE\] active_root=(0x[0-9a-f]{16}) "
    r"active_cr3=(0x[0-9a-f]{16}) old_root_retained=1 "
    r"interrupts_disabled=1"
)
RETAINED = re.compile(
    r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=(\d+) used=(\d+) "
    r"retained=(\d+) returned=(\d+) root_active_production=1"
    r"(?: root_was_active_\w+=1 returned_after_switch_back=1"
    r"(?: additions_removed=1)?)?"
)
BUDDY_RETAINED = re.compile(
    r"\[BUDDY-RETAINED-TABLES\] retained=(\d+) reserve_exact=1"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_gate(serial, require_buddy_retained=False):
    """Verify one complete GATE-01 record set; return its evidence."""
    for forbidden in ("[GATE-FAIL]", "[GATE-NO-GO]", "[NO-GO]",
                      "[PMM-CRITICAL-TABLES-RECLAIMED]"):
        require(forbidden not in serial,
                f"forbidden record {forbidden} in gate boot")
    for prefix in ("[GATE-PENDING]", "[GATE-BASE]", "[GATE-ROLLBACK]",
                   "[GATE-GO]", "[GATE-ACTIVE]",
                   "[PMM-CRITICAL-TABLES-RETAINED]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    require(PENDING in serial, "malformed GATE-PENDING record")
    base = BASE.search(serial)
    rollback = ROLLBACK.search(serial)
    go = GO.search(serial)
    active = ACTIVE.search(serial)
    retained = RETAINED.search(serial)
    for name, match in (("BASE", base), ("ROLLBACK", rollback),
                        ("GO", go), ("ACTIVE", active),
                        ("RETAINED", retained)):
        require(match is not None, f"malformed or missing GATE-{name} record")
    order = [serial.index(PENDING), base.start(), rollback.start(),
             go.start(), active.start(), retained.start()]
    require(order == sorted(order), "gate records out of order")

    old_root, candidate_root = base.group(1), base.group(2)
    mask, mappings, capacity, used = (int(v) for v in base.groups()[2:])
    require(mask == PRE_GATE_BLOCKER_MASK,
            "pre-gate blocker mask is not exactly blocker 19")
    require(old_root != candidate_root, "old and candidate roots coincide")
    require(int(old_root, 16) % 4096 == 0
            and int(candidate_root, 16) % 4096 == 0,
            "gate roots are not frame aligned")
    require(mappings > 0, "candidate root has no mappings")
    require(capacity > 0 and 0 < used <= capacity,
            "candidate table geometry invalid")

    require(rollback.group(1) == old_root
            and rollback.group(2) == candidate_root,
            "rollback probe roots differ from GATE-BASE")
    require(int(go.group(1)) == EXPECTED_PASSED_CHECKS,
            "GO passed-check count mismatch")
    require(active.group(1) == candidate_root
            and active.group(2) == candidate_root,
            "active root is not the committed candidate root")

    rcap, rused, kept, returned = (int(v) for v in retained.groups())
    require(rcap == capacity and rused == used,
            "retained geometry differs from GATE-BASE")
    require(kept == used, "retained frames are not exactly the live tables")
    require(kept + returned == capacity,
            "retained plus returned does not close the workspace")

    buddy = BUDDY_RETAINED.search(serial)
    if require_buddy_retained:
        require(serial.count("[BUDDY-RETAINED-TABLES]") == 1
                and buddy is not None,
                "malformed or missing BUDDY-RETAINED-TABLES record")
    if buddy is not None:
        require(int(buddy.group(1)) == kept,
                "Buddy retained count differs from PMM retained count")
        require(buddy.start() > retained.start(),
                "Buddy retained record precedes PMM retained record")
    return {
        "old_root": old_root,
        "candidate_root": candidate_root,
        "mappings": mappings,
        "capacity": capacity,
        "used": used,
        "retained": kept,
        "returned": returned,
    }


def replay(directory, require_gate):
    directory = Path(directory)
    logs = sorted(directory.glob("qemu-*-serial.log"))
    names = {path.name for path in logs}
    if require_gate:
        require(NORMAL_LOG in names, "normal serial log missing")
        require(ROLLBACK_LOG in names, "cr3-rollback serial log missing")
    for path in logs:
        serial = path.read_text(encoding="utf-8", errors="replace")
        if path.name == ROLLBACK_LOG:
            require("[GATE-" not in serial,
                    "GATE records inside the NO-GO rollback profile")
            require("[PMM-CRITICAL-TABLES-RETAINED]" not in serial
                    and "[BUDDY-RETAINED-TABLES]" not in serial,
                    "retained records inside the NO-GO rollback profile")
            continue
        if "[GATE-BASE]" not in serial:
            # The terminal APIC profile prints GATE-PENDING, then halts
            # inside the Buddy experiment before the gate point.
            require(path.name == TERMINAL_APIC_LOG,
                    f"gate records absent outside terminal APIC profile "
                    f"in {path.name}")
            for prefix in ("[GATE-ROLLBACK]", "[GATE-GO]", "[GATE-ACTIVE]",
                           "[PMM-CRITICAL-TABLES-RETAINED]"):
                require(prefix not in serial,
                        f"partial gate set {prefix} in {path.name}")
            continue
        evidence = check_gate(
            serial, require_buddy_retained=path.name == NORMAL_LOG)
        if path.name == NORMAL_LOG:
            print(
                "cr3-gate replay OK: old_root={old_root} "
                "candidate_root={candidate_root} mappings={mappings} "
                "capacity={capacity} used={used} retained={retained} "
                "returned={returned}".format(**evidence)
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-gate", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_gate)
    except CheckError as error:
        print(f"cr3-gate check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
