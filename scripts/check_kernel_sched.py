#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay KS-01a preemptive kernel-thread scheduling evidence.

The scheduler records must appear exactly once in the kernel-sched
profile log and nowhere else. Calibration, the one-millisecond load
and its PM prediction are recomputed here from the calibration
samples (ADR-076), as are every accounting identity: ticks, EOIs and
ISR evidence agree; switches decompose into preemptions, exits and
boot dispatches; each worker's preemptions, work and result are
exact; heap and Buddy accounting return to baseline. The one named
closure allowance is a latched IRR bit for vector 0x40, recorded as
closure_latched/irr_pending in {0, 1}.
"""

import argparse
from pathlib import Path
import re
import sys

SCHED_PROFILE = "qemu-kernel-sched"
WORKERS = 4
CAPACITY = 8
QUANTUM = 1
MIN_PREEMPTIONS = 4
WORK_UNITS = 6_000_000
TICK_CAP = 512
STACK_BYTES = 16 * 1024
STACK_CANARY_BYTES = 256
MIN_HEADROOM_BYTES = 2048
ZONE_FRAMES = 32
STALL_SLACK_PERIODS = 16
REFERENCE_HZ = 3579545

BASE = re.compile(
    r"\[SCHED-BASE\] svr=0x00000000([0-9a-f]{8}) tpr=0x00000000([0-9a-f]{8}) "
    r"lvt_thermal=0x00000000([0-9a-f]{8}) lvt_perf=0x00000000([0-9a-f]{8}) "
    r"lvt_lint0=0x00000000([0-9a-f]{8}) lvt_lint1=0x00000000([0-9a-f]{8}) "
    r"lvt_error=0x00000000([0-9a-f]{8}) lvtt=65536 unmasked_lvt=([0-9]) "
    r"irr_idle=1 isr_idle=1 workers=(\d+) capacity=(\d+) quantum=(\d+) "
    r"min_preemptions=(\d+) work_units=(\d+) tick_cap=(\d+) stack_bytes=(\d+) "
    r"buddy_free_before=(\d+) buddy_alloc_before=0"
)
LOAD = re.compile(
    r"\[SCHED-LOAD\] lvtt=131136 staged_lvtt=196672 initial=([0-9]{1,10}) "
    r"before=([0-9]{1,10}) after=([0-9]{1,10}) "
    r"pred_min_pm=([0-9]{1,10}) pred_max_pm=([0-9]{1,10})"
)
RESULT = re.compile(
    r"\[SCHED-RESULT\] masked=0 periodic=1 vector=64 ticks=(\d+) "
    r"hardware_eoi=(\d+) spurious=0 isr_evidence=(\d+) need_resched=0 "
    r"switches=(\d+) preemptions=(\d+) solo_ticks=(\d+) stop_ticks=0 "
    r"exits=(\d+) boot_dispatches=(\d+) first_runs=(\d+) work_total=(\d+) "
    r"preempt_min=(\d+) preempt_max=(\d+) preempt1=(\d+) preempt2=(\d+) "
    r"preempt3=(\d+) preempt4=(\d+) run_sum=(\d+) results_sum=(\d+) "
    r"capacity_rejected=1 misuse_rejected=1 heap_allocs=(\d+) "
    r"heap_frees=(\d+) heap_live=0 buddy_free_after=(\d+) "
    r"max_watermark=(\d+) min_headroom=(\d+) closure_latched=([01]) "
    r"irr_pending=([01]) isr_active=0 if=0 gates_restored=1 "
    r"initial=([0-9]{1,10}) elapsed_min_pm=([0-9]{1,10}) "
    r"elapsed_max_pm=([0-9]{1,10}) pred_min_pm=([0-9]{1,10}) "
    r"pred_max_pm=([0-9]{1,10}) masked_lvt=([0-9]) svr_writes=([0-9]) "
    r"count_writes=4 lvtt_writes=3 stopped=1 restored=1"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_calibration(serial):
    """Recompute the LAPIC rate interval from the PM brackets."""
    tables = re.findall(
        r"^\[ACPI-FADT\] available=1 physical=0x[0-9a-f]{16} revision=[0-9]+ "
        r"length=([0-9]+) pm_timer_width=(24|32) pm_timer_available=1 "
        r"hw_reduced=0 checksum=valid\r?$",
        serial, re.M)
    require(len(tables) == serial.count("[ACPI-FADT]") == 1
            and serial.index("[ACPI-FADT]") < serial.index("[APIC-LIVE-")
            and 116 <= int(tables[0][0]) <= 4096
            and not 208 < int(tables[0][0]) < 220,
            "sched calibration requires a validated FADT")
    mask = (1 << int(tables[0][1])) - 1
    records = [line for line in serial.splitlines()
               if line.startswith("[APIC-LIVE-CAL")]
    require(len(records) == 4, "wrong calibration record count")
    samples = []
    for i, row in enumerate(records[:3]):
        match = re.fullmatch(
            rf"\[APIC-LIVE-CAL-SAMPLE\] index={i} before=([0-9]{{1,10}}) "
            r"count=([0-9]{1,10}) after=([0-9]{1,10}) polls=([0-9]{1,6})",
            row)
        require(match, "missing or reordered LAPIC sample")
        before, count, after, polls = map(int, match.groups())
        require(0 < count <= 0x7fffffff and max(before, after) <= mask
                and (polls == 0 if i == 0 else 1 <= polls <= 131072),
                "invalid calibration sample")
        samples.append((before, count, after))
    low, high = 0, 1 << 64
    for (a, first, b), (c, last, d) in zip(samples, samples[1:]):
        gap, left, right = (c - b) & mask, (b - a) & mask, (d - c) & mask
        n = first - last
        require(14320 <= gap <= 357954 and 20 * max(left, right) <= gap
                and n >= 2, "invalid bracket or countdown")
        low = max(low, (n - 1) * REFERENCE_HZ // (gap + left + right + 1))
        high = min(high, -(-((n + 1) * REFERENCE_HZ) // (gap - 1)))
    require(0 < low <= high and high * 100 <= low * 103,
            "inconsistent or imprecise clock")
    require(records[3] == "[APIC-LIVE-CAL-RATE] masked=1 "
            "initial=2147483647 reference_hz=3579545 "
            f"min_hz={low} max_hz={high} writes=2 stopped=1 restored=1 "
            "hardware_eoi=0",
            "incorrect LAPIC rate or cleanup evidence")
    return low, high, mask


def check_sched(serial):
    """Validate one kernel-sched serial log; return parsed evidence."""
    require("[SCHED-FAIL]" not in serial, "scheduler failure record present")
    for marker in ("[SCHED-BASE]", "[SCHED-LOAD]", "[SCHED-RESULT]"):
        require(serial.count(marker) == 1, f"wrong {marker} count")
    require(serial.index("[SCHED-BASE]") < serial.index("[SCHED-LOAD]")
            < serial.index("[SCHED-RESULT]"),
            "scheduler records out of order")

    low, high, mask = check_calibration(serial)
    initial = low * 3580 // REFERENCE_HZ
    require(100000 <= initial <= 10000000, "sched load outside bounded range")
    pred_min = -(-(REFERENCE_HZ * initial) // high) - 1
    pred_max = REFERENCE_HZ * initial // low + 1
    require(0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15,
            "sched prediction interval too wide")

    base = BASE.search(serial)
    load = LOAD.search(serial)
    result = RESULT.search(serial)
    require(base is not None, "malformed SCHED-BASE record")
    require(load is not None, "malformed SCHED-LOAD record")
    require(result is not None, "malformed SCHED-RESULT record")

    svr, tpr, *lvt = (int(raw, 16) for raw in base.groups()[:7])
    unmasked = int(base[8])
    (workers, capacity, quantum, min_preemptions, work_units, tick_cap,
     stack_bytes, free_before) = (int(value) for value in base.groups()[8:])
    require(not svr & ~0x1bff and not tpr & ~0xff and tpr < 0x40,
            "reserved or delivery-blocking SVR/TPR in sched audit")
    require(not svr & 0x100 or svr & 0xff == 0xff,
            "enabled SVR names a spurious vector without a gate")
    counted = 0
    for index, entry in enumerate(lvt):
        defined = 0x1f7ff if index in (2, 3) else 0x117ff
        require(not entry & ~defined, "reserved LVT bits in sched audit")
        if not entry & 0x10000:
            require(entry & 0xff >= 0x10,
                    "unmasked LVT with undeliverable vector in sched audit")
            counted += 1
    require(unmasked == counted, "incorrect unmasked LVT count in sched audit")
    require((workers, capacity, quantum, min_preemptions, work_units,
             tick_cap, stack_bytes)
            == (WORKERS, CAPACITY, QUANTUM, MIN_PREEMPTIONS, WORK_UNITS,
                TICK_CAP, STACK_BYTES),
            "scheduler script parameters mismatch")
    require(free_before == ZONE_FRAMES, "dedicated zone baseline mismatch")

    load_initial, load_before, load_after, load_min, load_max = (
        int(value) for value in load.groups())
    require(load_initial == initial and (load_min, load_max) == (pred_min, pred_max)
            and max(load_before, load_after) <= mask
            and (load_after - load_before) & mask <= pred_min // 10,
            "incorrect sched load or prediction")

    values = [int(value) for value in result.groups()]
    (ticks, eois, evidence, switches, preemptions, solo_ticks, exits,
     boot_dispatches, first_runs, work_total, preempt_min, preempt_max,
     preempt1, preempt2, preempt3, preempt4, run_sum, results_sum,
     heap_allocs, heap_frees, free_after, max_watermark, min_headroom,
     closure_latched, irr_pending, r_initial, elapsed_min, elapsed_max,
     r_min, r_max, masked_lvt, svr_writes) = values
    per_worker = [preempt1, preempt2, preempt3, preempt4]

    require(ticks == eois == evidence, "ticks, EOIs and ISR evidence differ")
    require(0 < ticks < TICK_CAP, "tick count outside the cap")
    require(ticks == preemptions + solo_ticks,
            "ticks do not decompose into preemptions plus solo ticks")
    require(exits == boot_dispatches == first_runs == WORKERS,
            "exit/dispatch/first-run accounting mismatch")
    require(switches == preemptions + exits + boot_dispatches,
            "switches do not equal preemptions plus exits plus dispatches")
    require(all(count >= MIN_PREEMPTIONS for count in per_worker),
            "a worker exited below the preemption minimum")
    require(sum(per_worker) == preemptions
            and min(per_worker) == preempt_min
            and max(per_worker) == preempt_max,
            "per-worker preemptions do not recompute")
    require(run_sum == preemptions + WORKERS, "run total does not recompute")
    require(work_total == WORKERS * WORK_UNITS, "work total mismatch")
    require(results_sum == sum((worker_id << 32) | WORK_UNITS
                                for worker_id in range(1, WORKERS + 1)),
            "results sum mismatch")
    require(heap_allocs == CAPACITY and heap_frees == heap_allocs,
            "heap accounting not exact")
    require(free_after == free_before, "buddy free frames not restored")
    require(0 < max_watermark < STACK_BYTES - STACK_CANARY_BYTES,
            "stack watermark out of bounds")
    require(min_headroom >= STACK_CANARY_BYTES + MIN_HEADROOM_BYTES,
            "stack headroom below canary plus minimum")
    require(max_watermark + min_headroom >= STACK_BYTES,
            "watermark/headroom pair inconsistent")
    # The single named closure allowance: one latched IRR bit for
    # vector 0x40 may remain after the final stop (ADR-076).
    require(closure_latched == irr_pending,
            "closure latch and pending IRR evidence differ")
    require(r_initial == initial and (r_min, r_max) == (pred_min, pred_max),
            "result load or prediction mismatch")
    require(elapsed_min <= elapsed_max, "elapsed interval inverted")
    # Early bound is stall-immune; the late bound allows the named
    # host-stall slack plus the one-period exit tail.
    require(elapsed_max >= ticks * pred_min,
            "elapsed time below the tick prediction (early)")
    require(elapsed_min <= ticks * pred_max
            + (STALL_SLACK_PERIODS + 1) * pred_max,
            "elapsed time above the tick prediction (late)")
    require(masked_lvt == unmasked, "masked LVT count mismatch")
    require(svr_writes == (0 if svr & 0x100 else 2), "SVR write count mismatch")
    return {
        "ticks": ticks,
        "switches": switches,
        "preemptions": preemptions,
        "per_worker": per_worker,
        "solo_ticks": solo_ticks,
        "closure_latched": closure_latched,
        "max_watermark": max_watermark,
        "min_headroom": min_headroom,
    }


def replay(directory, require_sched):
    directory = Path(directory)
    sched_log = directory / f"{SCHED_PROFILE}-serial.log"
    logs = sorted(directory.glob("qemu-*-serial.log"))
    for path in logs:
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != sched_log.name:
            require("[SCHED-" not in data,
                    f"scheduler records outside probe in {path.name}")
    if require_sched or sched_log.exists():
        require(sched_log.exists(), "kernel-sched serial log missing")
        evidence = check_sched(
            sched_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "kernel-sched replay OK: ticks={ticks} switches={switches} "
            "preemptions={preemptions} per_worker={per_worker} "
            "solo_ticks={solo_ticks} closure_latched={closure_latched} "
            "max_watermark={max_watermark} "
            "min_headroom={min_headroom}".format(**evidence)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-sched", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_sched)
    except CheckError as error:
        print(f"kernel-sched check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
