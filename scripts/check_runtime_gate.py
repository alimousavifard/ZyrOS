#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay GATE-02a live production runtime evidence; enforce isolation.

Normal boot (ADR-084) publishes the APIC window permanently into
the GATE-01 production root, calibrates and audits the LAPIC with
IF clear, installs permanent 0x40/0xFF gates, runs the schedpol
policy engine (Q=4, four kernel workers on guarded stacks,
sleep/yield/heap-lock script, boot idle) and stops controlled:
terminal=clean, tick stopped, everything retained, return to the
one terminal path. Evidence is count-based only: tick/EOI/ISR
identities, classification sum, preemption floors, sleep lower
bounds (slack recorded, never capped), exact Buddy delta, and
the 512-tick watchdog cap. No elapsed-time bound is replayed.

Isolation is inverted: every isolated profile must carry zero
[RT- records, except the four Buddy capacity-fallback profiles,
which must carry exactly one [RT-SKIP] class=buddy-capacity and
nothing else. [RT-SKIP] in the normal log is a failure.
"""

import argparse
from pathlib import Path
import re
import sys

NORMAL_LOG = "qemu-normal-serial.log"
CAPACITY_LOGS = {
    "qemu-buddy-capacity-free-blocks-serial.log",
    "qemu-buddy-capacity-bitmap-serial.log",
    "qemu-buddy-capacity-prepared-descriptors-serial.log",
    "qemu-buddy-capacity-committed-descriptors-serial.log",
}
APIC_WINDOW = "0xfffffe0000000000"
STACK_WINDOW = "0xfffffe0200000000"
WORKERS = 4
QUANTUM = 4
TICK_CAP = 512
MIN_PREEMPTIONS = 4
YIELDS_PER_WORKER = 8
SLEEPS_PER_WORKER = 2
HEAP_BLOCKS_PER_WORKER = 16
CAPACITY = 8
WORK_UNITS = 6_000_000
BUDDY_DELTA = 64 + 16 + 5
SKIP = "[RT-SKIP] class=buddy-capacity retained=1"

BASE = re.compile(
    r"\[RT-BASE\] root=(0x[0-9a-f]{16}) gate_retained=(\d+) "
    r"arena_frames=(\d+) table_frames=(\d+) buddy_free_before=(\d+) "
    r"buddy_alloc_before=(\d+) workers=(\d+) quantum=(\d+) "
    r"tick_cap=(\d+) apic_window=(0x[0-9a-f]{16}) "
    r"stack_window=(0x[0-9a-f]{16}) if=0"
)
APIC = re.compile(
    r"\[RT-APIC\] window=(0x[0-9a-f]{16}) apic_phys=(0x[0-9a-f]{16}) "
    r"aliases=(\d+) pat_uc_index=(\d+) exact_uc=1 "
    r"calibration_lower=(\d+) calibration_upper=(\d+) "
    r"initial_count=(\d+) pred_min_pm=(\d+) pred_max_pm=(\d+) "
    r"svr=(\d+) tpr=(\d+) lvtt=(\d+) unmasked_lvt=(\d+) "
    r"published=1 retained=1 if=0"
)
LIVE = re.compile(
    r"\[RT-LIVE\] lvtt=131136 vector=64 spurious_vector=255 "
    r"quantum=4 workers=4 tick_cap=512 masked_lvt=(\d+) "
    r"svr_writes=(\d+) gates_permanent=1 retained=1"
)
WAKE = re.compile(r"\[RT-WAKE\] seq=(\d+) id=(\d+) source=wake-sequence")
RESULT = re.compile(
    r"\[RT-RESULT\] terminal=clean ticks=(\d+) eois=(\d+) "
    r"isr_evidence=(\d+) spurious=(\d+) kernel_ticks=(\d+) "
    r"quantum_ticks=(\d+) solo_ticks=(\d+) idle_ticks=(\d+) "
    r"stop_ticks=(\d+) preemptions=(\d+) deferred_preemptions=(\d+) "
    r"preempt_min=(\d+) preempt_max=(\d+) switches=(\d+) yields=(\d+) "
    r"sleeps=(\d+) wakes=(\d+) wake_sequence=(\d+) "
    r"sleep_min_slack=(\d+) sleep_max_slack=(\d+) idle_entries=(\d+) "
    r"exits=(\d+) work_total=(\d+) lock_acquisitions=(\d+) "
    r"lock_releases=(\d+) lock_max_depth=(\d+) heap_allocs=(\d+) "
    r"heap_frees=(\d+) heap_live=(\d+) worker_heap_allocs=(\d+) "
    r"worker_heap_frees=(\d+) buddy_free_before=(\d+) "
    r"buddy_free_after=(\d+) buddy_delta=(\d+) arena_frames=(\d+) "
    r"stack_frames=(\d+) table_frames=(\d+) guard_pages=(\d+) "
    r"max_watermark=(\d+) min_headroom=(\d+) closure_latched=(\d+) "
    r"masked_lvt=(\d+) svr_writes=(\d+) retained=1 if=0"
)
GATE_ACTIVE = re.compile(
    r"\[GATE-ACTIVE\] active_root=(0x[0-9a-f]{16}) "
    r"active_cr3=(0x[0-9a-f]{16}) old_root_retained=1 "
    r"interrupts_disabled=1"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_runtime(serial):
    """Verify one complete GATE-02a record set; return evidence."""
    for forbidden in ("[RT-FAIL]", "[RT-SKIP]", "[PANIC]"):
        require(forbidden not in serial,
                f"forbidden record {forbidden} in runtime boot")
    for prefix in ("[RT-BASE]", "[RT-APIC]", "[RT-LIVE]", "[RT-RESULT]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    require(serial.count("[RT-WAKE]") == WORKERS * SLEEPS_PER_WORKER,
            "wrong [RT-WAKE] count")
    require(serial.count("[RT-") == 4 + WORKERS * SLEEPS_PER_WORKER,
            "unexpected extra [RT- records")

    base = BASE.search(serial)
    apic = APIC.search(serial)
    live = LIVE.search(serial)
    result = RESULT.search(serial)
    gate = GATE_ACTIVE.search(serial)
    wakes = list(WAKE.finditer(serial))
    for name, match in (("BASE", base), ("APIC", apic), ("LIVE", live),
                        ("RESULT", result), ("GATE-ACTIVE", gate)):
        require(match is not None, f"malformed or missing {name} record")
    order = [gate.start(), base.start(), apic.start(), live.start(),
             wakes[0].start(), result.start()]
    require(order == sorted(order), "runtime records out of order")
    require(result.start() > wakes[-1].start(),
            "RT-RESULT precedes last RT-WAKE")

    root = base.group(1)
    require(root == gate.group(1) == gate.group(2),
            "RT-BASE root is not the GATE-ACTIVE production root")
    (gate_retained, arena, table_frames, free_before, alloc_before,
     workers, quantum, tick_cap) = (int(v) for v in base.groups()[1:9])
    require(base.group(10) == APIC_WINDOW
            and base.group(11) == STACK_WINDOW,
            "runtime windows differ from the reserved windows")
    require(workers == WORKERS and quantum == QUANTUM
            and tick_cap == TICK_CAP, "script geometry mismatch")
    require(arena == 64 and table_frames == 5,
            "arena/table frame geometry mismatch")
    require(alloc_before == gate_retained and gate_retained > 0,
            "Buddy baseline is not exactly the retained gate frames")

    require(apic.group(1) == APIC_WINDOW, "APIC window mismatch")
    require(int(apic.group(2), 16) % 4096 == 0
            and int(apic.group(2), 16) != 0, "APIC page unaligned")
    aliases, pat_uc = int(apic.group(3)), int(apic.group(4))
    require(aliases == 1, "APIC alias count is not exactly one")
    require(0 <= pat_uc < 8, "PAT UC index out of range")
    lower, upper, initial, pred_min, pred_max = (
        int(v) for v in apic.groups()[4:9])
    svr, tpr, lvtt, unmasked = (int(v) for v in apic.groups()[9:13])
    require(0 < lower <= upper and (upper - lower) * 100 <= lower * 3,
            "calibration interval implausible")
    require(100_000 <= initial <= 10_000_000,
            "calibration plan count out of range")
    require(0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15,
            "prediction span exceeds the ADR-070 cap")
    require(tpr < 0x40, "TPR blocks the timer vector")
    require(not (svr & 0x100) or (svr & 0xff) == 0xff,
            "enabled SVR carries the wrong spurious vector")
    require(lvtt & (1 << 16), "LVTT was not masked at baseline audit")
    require(unmasked <= 5, "unmasked LVT count implausible")

    masked_lvt, svr_writes = int(live.group(1)), int(live.group(2))
    require(masked_lvt == unmasked, "masked LVT count != baseline")
    require(svr_writes == (0 if svr & 0x100 else 1),
            "SVR write count inconsistent with baseline")

    v = [int(x) for x in result.groups()]
    (ticks, eois, isr_evidence, spurious, kernel_ticks, quantum_ticks,
     solo_ticks, idle_ticks, stop_ticks, preemptions, deferred,
     preempt_min, preempt_max, switches, yields, sleeps, wakes_n,
     wake_sequence, slack_min, slack_max, idle_entries, exits,
     work_total, lock_acq, lock_rel, lock_depth, heap_allocs,
     heap_frees, heap_live, worker_allocs, worker_frees,
     res_free_before, free_after, buddy_delta, res_arena,
     stack_frames, res_table, guard_pages, max_watermark,
     min_headroom, closure_latched, res_masked, res_svr) = v

    require(0 < ticks < TICK_CAP, "ticks outside the watchdog cap")
    require(eois == ticks and isr_evidence == ticks,
            "tick/EOI/ISR identity broken")
    require(spurious == 0, "spurious entries are a classed failure")
    require(kernel_ticks == 0, "kernel_ticks must be zero")
    require(stop_ticks == 0, "stop tick in a clean run")
    require(deferred <= preemptions, "deferred exceeds preemptions")
    require(ticks == (preemptions - deferred) + quantum_ticks
            + solo_ticks + idle_ticks,
            "tick classification does not sum to ticks")
    require(quantum_ticks > 0 and idle_ticks > 0 and idle_entries > 0,
            "quantum/idle evidence missing")
    require(preempt_min >= MIN_PREEMPTIONS
            and preempt_max >= preempt_min,
            "preemption floor not met")
    require(exits == WORKERS, "worker exits incomplete")
    require(yields == WORKERS * YIELDS_PER_WORKER, "yield total wrong")
    require(sleeps == WORKERS * SLEEPS_PER_WORKER
            and wakes_n == sleeps, "sleep/wake totals wrong")
    require(slack_max >= slack_min, "sleep slack interval inverted")
    require(work_total == WORKERS * WORK_UNITS, "work total wrong")
    require(lock_acq == lock_rel
            and lock_acq == 2 * CAPACITY
            + 2 * WORKERS * HEAP_BLOCKS_PER_WORKER
            and lock_depth >= 1, "heap lock accounting wrong")
    require(heap_allocs == heap_frees
            == CAPACITY + WORKERS * HEAP_BLOCKS_PER_WORKER
            and heap_live == 0, "heap accounting wrong")
    require(worker_allocs == worker_frees
            == WORKERS * HEAP_BLOCKS_PER_WORKER,
            "worker heap accounting wrong")
    require(res_free_before == free_before
            and free_before - free_after == buddy_delta == BUDDY_DELTA,
            "Buddy delta is not the exact retained geometry")
    require(res_arena == 64 and stack_frames == 16 and res_table == 5
            and guard_pages == WORKERS + 1,
            "retained geometry mismatch")
    require(0 < max_watermark < 16 * 1024 - 256
            and min_headroom >= 256 + 2048,
            "worker stack watermark/headroom implausible")
    require(closure_latched in (0, 1), "closure latch not boolean")
    require(res_masked == masked_lvt and res_svr == svr_writes,
            "arm evidence differs between LIVE and RESULT")
    require(switches >= preemptions + yields + sleeps + exits,
            "switch total below its named components")

    wake_ids = []
    for index, match in enumerate(wakes, start=1):
        require(int(match.group(1)) == index, "RT-WAKE seq out of order")
        wake_ids.append(int(match.group(2)))
    require(all(1 <= i <= WORKERS for i in wake_ids),
            "RT-WAKE id out of range")
    require(all(wake_ids.count(i) == SLEEPS_PER_WORKER
                for i in range(1, WORKERS + 1)),
            "per-worker wake count wrong")
    require(int("".join(str(i) for i in wake_ids)) == wake_sequence,
            "RT-WAKE records differ from wake_sequence")

    return {
        "root": root,
        "ticks": ticks,
        "preemptions": preemptions,
        "deferred": deferred,
        "idle_ticks": idle_ticks,
        "buddy_delta": buddy_delta,
        "initial_count": initial,
    }


def replay(directory, require_runtime):
    directory = Path(directory)
    logs = sorted(directory.glob("qemu-*-serial.log"))
    names = {path.name for path in logs}
    if require_runtime:
        require(NORMAL_LOG in names, "normal serial log missing")
    for path in logs:
        serial = path.read_text(encoding="utf-8", errors="replace")
        if path.name == NORMAL_LOG:
            evidence = check_runtime(serial)
            print(
                "runtime-gate replay OK: root={root} ticks={ticks} "
                "preemptions={preemptions} deferred={deferred} "
                "idle_ticks={idle_ticks} buddy_delta={buddy_delta} "
                "initial_count={initial_count}".format(**evidence)
            )
        elif path.name in CAPACITY_LOGS:
            require(serial.count("[RT-") == 1 and SKIP in serial,
                    f"capacity profile {path.name} must carry exactly "
                    "one [RT-SKIP] class=buddy-capacity")
        else:
            require("[RT-" not in serial,
                    f"runtime records contaminate isolated profile "
                    f"{path.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-runtime", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_runtime)
    except CheckError as error:
        print(f"runtime-gate check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
