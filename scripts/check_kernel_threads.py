#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay KT-01 cooperative kernel-threads evidence and isolation.

The thread records must appear exactly once in the kernel-threads
profile log and nowhere else. Expected switches, yields, runs and
results are recomputed here from the scripted workload parameters
(ADR-074), not trusted from the log.
"""

import argparse
from pathlib import Path
import re
import sys

THREADS_PROFILE = "qemu-kernel-threads"
WORKERS = 4
CAPACITY = 8
YIELDS_PER_WORKER = 64
STACK_BYTES = 16 * 1024
STACK_CANARY_BYTES = 256
MIN_HEADROOM_BYTES = 2048
ARENA_FRAMES = 64
EXPECTED_SWITCHES = 2 * WORKERS * (YIELDS_PER_WORKER + 1)
EXPECTED_YIELDS = WORKERS * YIELDS_PER_WORKER
EXPECTED_RUNS = WORKERS * (YIELDS_PER_WORKER + 1)
EXPECTED_RESULTS_SUM = sum(
    worker_id * 1000 + YIELDS_PER_WORKER
    for worker_id in range(1, WORKERS + 1)
)

BASE = re.compile(
    r"\[THREAD-BASE\] workers=(\d+) capacity=(\d+) stack_bytes=(\d+) "
    r"arena_frames=(\d+) buddy_free_before=(\d+) buddy_alloc_before=(\d+)"
)
RESULT = re.compile(
    r"\[THREAD-RESULT\] switches=(\d+) yields=(\d+) runs=(\d+) "
    r"results_sum=(\d+) capacity_rejected=1 misuse_rejected=1 "
    r"heap_allocs=(\d+) heap_frees=(\d+) heap_accounting_equal=1 "
    r"max_watermark=(\d+) min_headroom=(\d+) buddy_free_after=(\d+)"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_threads(serial):
    """Validate one kernel-threads serial log; return parsed evidence."""
    require("[THREAD-FAIL]" not in serial, "thread failure record present")
    require(serial.count("[THREAD-BASE]") == 1, "wrong THREAD-BASE count")
    require(serial.count("[THREAD-RESULT]") == 1, "wrong THREAD-RESULT count")
    base = BASE.search(serial)
    result = RESULT.search(serial)
    require(base is not None, "malformed THREAD-BASE record")
    require(result is not None, "malformed THREAD-RESULT record")

    workers, capacity, stack_bytes, arena_frames, free_before, alloc_before = (
        int(value) for value in base.groups()
    )
    retained = re.search(
        r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=\d+ used=(\d+) "
        r"retained=(\d+) returned=\d+ root_active_production=1", serial)
    require(retained is not None, "missing retained-table record")
    require(alloc_before == int(retained.group(2)),
            "buddy baseline allocated != retained table frames")
    require(workers == WORKERS, "script worker count mismatch")
    require(capacity == CAPACITY, "thread capacity mismatch")
    require(stack_bytes == STACK_BYTES, "stack size mismatch")
    require(arena_frames == ARENA_FRAMES, "arena frame count mismatch")
    # Arena plus one order-2 stack claim per capacity worker.
    require(
        free_before > ARENA_FRAMES + CAPACITY * (STACK_BYTES // 4096),
        "buddy baseline too small for arena and stacks",
    )

    (switches, yields, runs, results_sum, heap_allocs, heap_frees,
     max_watermark, min_headroom, free_after) = (
        int(value) for value in result.groups()
    )
    require(switches == EXPECTED_SWITCHES, "switch total does not recompute")
    require(yields == EXPECTED_YIELDS, "yield total does not recompute")
    require(runs == EXPECTED_RUNS, "run total does not recompute")
    # Boot handoffs (runs) plus worker yields plus one exit handoff
    # per script worker account for every switch.
    require(
        switches == yields + runs + WORKERS,
        "switches do not equal yields plus handoffs plus exits",
    )
    require(results_sum == EXPECTED_RESULTS_SUM, "results sum mismatch")
    require(heap_allocs == CAPACITY, "TCB allocation count mismatch")
    require(heap_frees == heap_allocs, "heap accounting not exact")
    require(0 < max_watermark < STACK_BYTES - STACK_CANARY_BYTES,
            "stack watermark out of bounds")
    require(
        min_headroom >= STACK_CANARY_BYTES + MIN_HEADROOM_BYTES,
        "stack headroom below canary plus minimum",
    )
    require(
        max_watermark + min_headroom >= STACK_BYTES,
        "watermark/headroom pair inconsistent",
    )
    require(free_after == free_before, "buddy free frames not restored")
    return {
        "switches": switches,
        "yields": yields,
        "max_watermark": max_watermark,
        "min_headroom": min_headroom,
    }


def replay(directory, require_threads):
    directory = Path(directory)
    threads_log = directory / f"{THREADS_PROFILE}-serial.log"
    logs = sorted(directory.glob("qemu-*-serial.log"))
    for path in logs:
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != threads_log.name:
            require(
                "[THREAD-" not in data,
                f"thread records outside probe in {path.name}",
            )
    if require_threads or threads_log.exists():
        require(threads_log.exists(), "kernel-threads serial log missing")
        evidence = check_threads(
            threads_log.read_text(encoding="utf-8", errors="replace")
        )
        print(
            "kernel-threads replay OK: switches={switches} yields={yields} "
            "max_watermark={max_watermark} min_headroom={min_headroom}".format(
                **evidence
            )
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-threads", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_threads)
    except CheckError as error:
        print(f"kernel-threads check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
