#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay KH-01 kernel-heap evidence and enforce profile isolation.

The heap records must appear exactly once in the kernel-heap profile log
and nowhere else. Expected phase-A accounting is recomputed here from the
scripted workload parameters (ADR-073), not trusted from the log.
"""

import argparse
from pathlib import Path
import re
import sys

HEAP_PROFILE = "qemu-kernel-heap"
ARENA_FRAMES = 64
ARENA_BYTES = 256 * 1024
SIZE_CLASSES = (16, 32, 64, 128, 256, 512, 1024, 2048, 4096)
CLASS_COUNTS = (64, 64, 32, 32, 16, 8, 4, 2, 1)
PHASE_A_BLOCKS = sum(CLASS_COUNTS)
PHASE_A_PEAK_BYTES = sum(
    count * size for count, size in zip(CLASS_COUNTS, SIZE_CLASSES)
)
# Phase A allocates PHASE_A_BLOCKS, frees every other block, reallocs the
# freed half, then frees all; phase C adds one probe alloc/free. Phase B
# page count is arena/algorithm dependent and bounded, not exact.
PHASE_A_ALLOCS = PHASE_A_BLOCKS + (PHASE_A_BLOCKS + 1) // 2

BASE = re.compile(
    r"\[HEAP-BASE\] arena_frames=(\d+) arena_bytes=(\d+) classes=(\d+) "
    r"buddy_free_before=(\d+) buddy_alloc_before=(\d+)"
)
RESULT = re.compile(
    r"\[HEAP-RESULT\] ops=(\d+) allocs=(\d+) frees=(\d+) "
    r"phase_a_blocks=(\d+) peak_blocks=(\d+) peak_bytes=(\d+) "
    r"exhaustion_pages=(\d+) exhaustion_rejected=1 double_free_rejected=1 "
    r"foreign_rejected=1 invalid_rejected=1 accounting_equal=1 "
    r"arena_returned=1 buddy_free_after=(\d+)"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_heap(serial):
    """Validate one kernel-heap serial log; return parsed evidence."""
    require("[HEAP-FAIL]" not in serial, "heap failure record present")
    require(serial.count("[HEAP-BASE]") == 1, "wrong HEAP-BASE count")
    require(serial.count("[HEAP-RESULT]") == 1, "wrong HEAP-RESULT count")
    base = BASE.search(serial)
    result = RESULT.search(serial)
    require(base is not None, "malformed HEAP-BASE record")
    require(result is not None, "malformed HEAP-RESULT record")

    arena_frames, arena_bytes, classes, free_before, alloc_before = (
        int(value) for value in base.groups()
    )
    # GATE-01: committed Buddy baseline allocated == retained tables.
    retained = re.search(
        r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=\d+ used=(\d+) "
        r"retained=(\d+) returned=\d+ root_active_production=1", serial)
    require(retained is not None, "missing retained-table record")
    require(alloc_before == int(retained.group(2)),
            "buddy baseline allocated != retained table frames")
    require(arena_frames == ARENA_FRAMES, "arena frame count mismatch")
    require(arena_bytes == ARENA_BYTES, "arena byte count mismatch")
    require(classes == len(SIZE_CLASSES), "size class count mismatch")
    require(free_before > ARENA_FRAMES, "buddy baseline too small for arena")

    (ops, allocs, frees, phase_a_blocks, peak_blocks, peak_bytes,
     exhaustion_pages, free_after) = (int(value) for value in result.groups())
    require(phase_a_blocks == PHASE_A_BLOCKS, "phase A block count mismatch")
    require(allocs == frees, "alloc/free accounting not exact")
    require(ops == allocs + frees, "ops does not equal allocs+frees")
    require(
        allocs == PHASE_A_ALLOCS + exhaustion_pages + 1,
        "allocation total does not recompute from workload parameters",
    )
    require(peak_blocks >= PHASE_A_BLOCKS, "peak blocks below phase A")
    require(peak_bytes >= PHASE_A_PEAK_BYTES, "peak bytes below phase A")
    require(peak_bytes <= ARENA_BYTES, "peak bytes exceed arena")
    # Each exhausted page block needs a page plus header/canary/alignment
    # slack, so the count is bounded well below the raw page count.
    require(16 <= exhaustion_pages <= 62, "exhaustion page count out of bounds")
    require(free_after == free_before, "buddy free frames not restored")
    return {
        "allocs": allocs,
        "peak_blocks": peak_blocks,
        "peak_bytes": peak_bytes,
        "exhaustion_pages": exhaustion_pages,
    }


def replay(directory, require_heap):
    directory = Path(directory)
    heap_log = directory / f"{HEAP_PROFILE}-serial.log"
    logs = sorted(directory.glob("qemu-*-serial.log"))
    for path in logs:
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != heap_log.name:
            require("[HEAP-" not in data, f"heap records outside probe in {path.name}")
    if require_heap or heap_log.exists():
        require(heap_log.exists(), "kernel-heap serial log missing")
        evidence = check_heap(heap_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "kernel-heap replay OK: allocs={allocs} peak_blocks={peak_blocks} "
            "peak_bytes={peak_bytes} exhaustion_pages={exhaustion_pages}".format(
                **evidence
            )
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-heap", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_heap)
    except CheckError as error:
        print(f"kernel-heap check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
