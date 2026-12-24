#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay CR3-02 scheduler-under-candidate evidence; enforce isolation.

Records must appear exactly once, in order, in the cr3-scheduler
profile log and nowhere else; [SCHEDPOL- and [CR3S- records must
not appear in the cr3-scheduler log either (contamination is
checked both ways). The full KS-01b accounting identities are
recomputed with the one killed victim added (ADR-079): ticks
decompose into preempt, quantum, solo, idle and stop ticks;
switches decompose into preemptions, yields, sleep switches,
exits, the kill, boot dispatches and idle dispatches; the victim
runs exactly its preemptions plus one; candidate additions and
removals close exactly (mappings +21 then restored, guards +6
then restored, used table frames restored); the kill CR2 is the
victim guard page; candidate-frame retention is joined with
the normal retained record after switch-back and the GATE-01
production activation that follows it. At probe time production
activation is still NO-GO: the blocker mask must be exactly the
one production blocker.
"""

import argparse
from pathlib import Path
import re
import sys

PROFILE = "qemu-cr3-scheduler"
EXPECTED_BLOCKER_MASK = 1 << 19
WORKERS = 4
CAPACITY = 8
QUANTUM = 4
YIELDS_PER_WORKER = 8
SLEEPS_PER_WORKER = 2
HEAP_BLOCKS_PER_WORKER = 16
MIN_PREEMPTIONS = 4
WORK_UNITS = 6_000_000
TICK_CAP = 512
STACK_BYTES = 16 * 1024
STACK_CANARY_BYTES = 256
MIN_HEADROOM_BYTES = 2048
ZONE_FRAMES = 32
STALL_SLACK_PERIODS = 16
REFERENCE_HZ = 3579545
STACK_WINDOW = "0xfffffe0200000000"
VICTIM_GUARD = "0xfffffe0200014000"
MAPPING_ADDITIONS = 21
GUARD_PAGES = 6

BASE = re.compile(
    r"\[CR3G-BASE\] blocker_mask=(\d+) blockers=21 workers=4 victim=5 "
    r"capacity=8 quantum=4 candidate_capacity=(\d+) mappings_before=(\d+) "
    r"mappings_after=(\d+) guards_before=(\d+) guards_after=(\d+) "
    r"used_before=(\d+) used_after=(\d+) apic_aliases=(\d+) "
    r"smep_advertised=([01]) smap_advertised=([01]) "
    r"stack_window=(0x[0-9a-f]{16}) guard_pages=6 stack_pages=20 "
    r"apic_pages=1 production_no_go=1"
)
LOAD = re.compile(
    r"\[CR3G-LOAD\] candidate_active=1 if=0 lvtt=131136 "
    r"armed_under_candidate=1 smep_enabled=([01]) smap_enabled=([01]) "
    r"serial_under_candidate=1"
)
KILL = re.compile(
    r"\[CR3G-KILL\] victim=5 vector=14 error=0 cr2=(0x[0-9a-f]{16}) "
    r"rip=(0x[0-9a-f]{16}) candidate_active=1 lock_depth=0 tick=(\d+) "
    r"kills=1 queue_len=(\d+) resumed=0"
)
RESULT = re.compile(
    r"\[CR3G-RESULT\] masked=0 periodic=1 vector=64 ticks=(\d+) "
    r"hardware_eoi=(\d+) spurious=0 isr_evidence=(\d+) need_resched=0 "
    r"switches=(\d+) preemptions=(\d+) deferred_preemptions=(\d+) "
    r"quantum_ticks=(\d+) solo_ticks=(\d+) idle_ticks=(\d+) "
    r"stop_ticks=0 yields=(\d+) yield_to_boot=(\d+) "
    r"sleep_switches=(\d+) sleep_to_boot=(\d+) exits=(\d+) "
    r"boot_dispatches=(\d+) idle_dispatches=(\d+) idle_entries=(\d+) "
    r"first_runs=(\d+) work_total=(\d+) preempt_min=(\d+) "
    r"preempt_max=(\d+) preempt1=(\d+) preempt2=(\d+) preempt3=(\d+) "
    r"preempt4=(\d+) runs1=(\d+) runs2=(\d+) runs3=(\d+) runs4=(\d+) "
    r"run_sum=(\d+) yield_sum=(\d+) sleep_sum=(\d+) wake_sum=(\d+) "
    r"wake_sequence=(\d+) sleep_min_slack=(\d+) sleep_max_slack=(\d+) "
    r"queue_max_len=(\d+) queue_final_len=(\d+) "
    r"lock_acquisitions=(\d+) lock_releases=(\d+) lock_max_depth=(\d+) "
    r"lock_final_depth=(\d+) worker_heap_allocs=(\d+) "
    r"worker_heap_frees=(\d+) results_sum=(\d+) "
    r"capacity_rejected=1 misuse_rejected=1 heap_allocs=(\d+) "
    r"heap_frees=(\d+) heap_live=0 buddy_free_after=(\d+) "
    r"max_watermark=(\d+) min_headroom=(\d+) closure_latched=([01]) "
    r"irr_pending=([01]) isr_active=0 if=0 gates_restored=1 "
    r"initial=([0-9]{1,10}) elapsed_min_pm=([0-9]{1,10}) "
    r"elapsed_max_pm=([0-9]{1,10}) pred_min_pm=([0-9]{1,10}) "
    r"pred_max_pm=([0-9]{1,10}) masked_lvt=([0-9]) svr_writes=([0-9]) "
    r"kills=(\d+) victim_preemptions=(\d+) victim_runs=(\d+) "
    r"victim_watermark=(\d+) victim_headroom=(\d+) blocker_mask=(\d+) "
    r"candidate_capacity=(\d+) mappings_before=(\d+) "
    r"mappings_after=(\d+) mappings_final=(\d+) guards_before=(\d+) "
    r"guards_after=(\d+) guards_final=(\d+) used_before=(\d+) "
    r"used_after=(\d+) used_final=(\d+) apic_aliases=(\d+) "
    r"kill_tick=(\d+) smep_advertised=([01]) smap_advertised=([01]) "
    r"smep_enabled=([01]) smap_enabled=([01]) additions_removed=1 "
    r"switch_back_verified=1 kill_cr2=(0x[0-9a-f]{16}) "
    r"candidate_cr3=(0x[0-9a-f]{16}) old_cr3=(0x[0-9a-f]{16}) "
    r"apic_phys=(0x[0-9a-f]{16}) production_no_go=1 "
    r"count_writes=4 lvtt_writes=3 stopped=1 restored=1"
)
RETAINED = re.compile(
    r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=(\d+) used=(\d+) "
    r"retained=(\d+) returned=(\d+) root_active_production=1 root_was_active_sched=1 "
    r"returned_after_switch_back=1 additions_removed=1"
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
            "cr3-scheduler calibration requires a validated FADT")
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
    return low, high


def check_scheduler(serial):
    require("[CR3G-FAIL]" not in serial, "cr3-scheduler failure record present")
    require("[SCHEDPOL-" not in serial,
            "KS-01b records inside the cr3-scheduler profile")
    require("[CR3S-" not in serial,
            "CR3-01 records inside the cr3-scheduler profile")
    require("[UMODE-" not in serial,
            "UM-01 records inside the cr3-scheduler profile")
    require("[UPROC-" not in serial,
            "UM-02a records inside the cr3-scheduler profile")
    require("[UPRE-" not in serial,
            "UM-02b records inside the cr3-scheduler profile")
    require("[USCHED-" not in serial,
            "NV-01a records inside the cr3-scheduler profile")
    for prefix in ("[CR3G-BASE]", "[CR3G-LOAD]", "[CR3G-KILL]",
                   "[CR3G-RESULT]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    base = BASE.search(serial)
    load = LOAD.search(serial)
    kill = KILL.search(serial)
    result = RESULT.search(serial)
    retained_rec = RETAINED.search(serial)
    for name, match in (("BASE", base), ("LOAD", load), ("KILL", kill),
                        ("RESULT", result), ("RETAINED", retained_rec)):
        require(match is not None, f"malformed or missing {name} record")
    order = [m.start() for m in (base, load, kill, result, retained_rec)]
    require(order == sorted(order), "records out of order")

    low, high = check_calibration(serial)
    initial = low * 3580 // REFERENCE_HZ
    require(100000 <= initial <= 10000000, "load outside bounded range")
    pred_min = -(-(REFERENCE_HZ * initial) // high) - 1
    pred_max = REFERENCE_HZ * initial // low + 1
    require(0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15,
            "prediction interval too wide")

    (mask, capacity, mappings_before, mappings_after, guards_before,
     guards_after, used_before, used_after, apic_aliases, smep_adv,
     smap_adv) = (int(v) for v in base.groups()[:11])
    require(mask == EXPECTED_BLOCKER_MASK,
            "blocker mask is not exactly the production NO-GO bit")
    require(capacity > 0 and 0 < used_before <= used_after <= capacity,
            "candidate geometry invalid")
    require(mappings_after == mappings_before + MAPPING_ADDITIONS,
            "mapping additions do not recompute")
    require(guards_after == guards_before + GUARD_PAGES,
            "guard additions do not recompute")
    require(apic_aliases >= 2, "APIC alias count below active+candidate")
    require(base.group(12) == STACK_WINDOW, "stack window mismatch")

    smep_enabled, smap_enabled = (int(v) for v in load.groups())
    require(smep_enabled == smep_adv, "SMEP enable does not match advertisement")
    require(smap_enabled == smap_adv, "SMAP enable does not match advertisement")

    kill_cr2, _kill_rip, kill_tick, kill_queue = kill.groups()
    require(kill_cr2 == VICTIM_GUARD, "kill CR2 is not the victim guard page")
    kill_tick = int(kill_tick)
    require(int(kill_queue) <= WORKERS, "kill queue length out of bounds")

    groups = result.groups()
    values = [int(v) for v in groups[:81]]
    (ticks, eois, evidence, switches, preemptions, deferred,
     quantum_ticks, solo_ticks, idle_ticks, yields, yield_to_boot,
     sleep_switches, sleep_to_boot, exits, boot_dispatches,
     idle_dispatches, idle_entries, first_runs, work_total,
     preempt_min, preempt_max, preempt1, preempt2, preempt3, preempt4,
     runs1, runs2, runs3, runs4, run_sum, yield_sum, sleep_sum,
     wake_sum, wake_sequence, sleep_min_slack, sleep_max_slack,
     queue_max_len, queue_final_len, lock_acquisitions, lock_releases,
     lock_max_depth, lock_final_depth, worker_heap_allocs,
     worker_heap_frees, results_sum, heap_allocs, heap_frees,
     free_after, max_watermark, min_headroom, closure_latched,
     irr_pending, r_initial, elapsed_min, elapsed_max, r_min, r_max,
     masked_lvt, svr_writes, kills, victim_preemptions, victim_runs,
     victim_watermark, victim_headroom, r_mask, r_capacity,
     r_mappings_before, r_mappings_after, mappings_final,
     r_guards_before, r_guards_after, guards_final, r_used_before,
     r_used_after, used_final, r_apic_aliases, r_kill_tick,
     r_smep_adv, r_smap_adv, r_smep_enabled, r_smap_enabled) = values
    r_kill_cr2, candidate_cr3, old_cr3, apic_phys = groups[81:85]
    per_worker = [preempt1, preempt2, preempt3, preempt4]
    per_worker_runs = [runs1, runs2, runs3, runs4]

    require(ticks == eois == evidence, "ticks, EOIs and ISR evidence differ")
    require(0 < ticks < TICK_CAP, "tick count outside the cap")
    require(deferred <= preemptions,
            "deferred preemptions exceed preemptions")
    require(ticks == (preemptions - deferred) + quantum_ticks
            + solo_ticks + idle_ticks,
            "ticks do not decompose into preempt, quantum, solo, idle")
    require(quantum_ticks > 0,
            "no quantum ticks: quantum-one regression cannot pass")
    require(kills == 1 and exits == WORKERS
            and first_runs == WORKERS + 1 and boot_dispatches >= 1,
            "exit/kill/dispatch/first-run accounting mismatch")
    require(idle_entries >= 1 and idle_ticks >= 1
            and idle_dispatches >= 1,
            "idle window not proven")
    require(switches == preemptions + yields + sleep_switches + exits
            + kills + boot_dispatches + idle_dispatches,
            "switches do not decompose by cause")
    require(yields == yield_sum == WORKERS * YIELDS_PER_WORKER
            and yield_to_boot <= yields,
            "yield accounting mismatch")
    require(sleep_switches == sleep_sum == wake_sum
            == WORKERS * SLEEPS_PER_WORKER
            and sleep_to_boot <= sleep_switches,
            "sleep/wake accounting mismatch")
    wake_ids = [int(digit) for digit in str(wake_sequence)]
    require(len(wake_ids) == sleep_switches
            and all(1 <= worker_id <= WORKERS for worker_id in wake_ids)
            and all(wake_ids.count(worker_id) == SLEEPS_PER_WORKER
                    for worker_id in range(1, WORKERS + 1)),
            "wake sequence does not hold each worker exactly twice")
    require(sleep_max_slack >= sleep_min_slack,
            "sleep slack interval inverted")
    require(queue_final_len == 0 and queue_max_len == WORKERS,
            "queue length accounting mismatch")
    require(lock_acquisitions == lock_releases
            == 2 * CAPACITY + 2 * WORKERS * HEAP_BLOCKS_PER_WORKER
            and lock_max_depth >= 1 and lock_final_depth == 0,
            "lock accounting mismatch")
    require(worker_heap_allocs == worker_heap_frees
            == WORKERS * HEAP_BLOCKS_PER_WORKER,
            "worker heap accounting mismatch")
    require(all(count >= MIN_PREEMPTIONS for count in per_worker),
            "a worker exited below the preemption minimum")
    require(sum(per_worker) + victim_preemptions == preemptions
            and min(per_worker) == preempt_min
            and max(per_worker) == preempt_max,
            "per-worker preemptions do not recompute")
    require(victim_runs == victim_preemptions + 1,
            "victim runs do not recompute")
    require(all(runs == preempts + YIELDS_PER_WORKER
                + SLEEPS_PER_WORKER + 1
                for runs, preempts in zip(per_worker_runs, per_worker))
            and sum(per_worker_runs) == run_sum,
            "per-worker runs do not recompute")
    require(work_total == WORKERS * WORK_UNITS, "work total mismatch")
    require(results_sum == sum((worker_id << 32) | WORK_UNITS
                                for worker_id in range(1, WORKERS + 1)),
            "results sum mismatch")
    require(heap_allocs == CAPACITY + WORKERS * HEAP_BLOCKS_PER_WORKER
            and heap_frees == heap_allocs,
            "heap accounting not exact")
    require(free_after == ZONE_FRAMES, "buddy free frames not restored")
    require(0 < max_watermark < STACK_BYTES - STACK_CANARY_BYTES,
            "stack watermark out of bounds")
    require(min_headroom >= STACK_CANARY_BYTES + MIN_HEADROOM_BYTES,
            "stack headroom below canary plus minimum")
    require(0 < victim_watermark < STACK_BYTES - STACK_CANARY_BYTES,
            "victim watermark out of bounds")
    require(victim_headroom >= STACK_CANARY_BYTES + MIN_HEADROOM_BYTES,
            "victim headroom below canary plus minimum")
    require(closure_latched == irr_pending,
            "closure latch and pending IRR evidence differ")
    require(r_initial == initial and (r_min, r_max) == (pred_min, pred_max),
            "result load or prediction mismatch")
    require(elapsed_min <= elapsed_max, "elapsed interval inverted")
    require(elapsed_max >= ticks * pred_min,
            "elapsed time below the tick prediction (early)")
    require(elapsed_min <= ticks * pred_max
            + (STALL_SLACK_PERIODS + 1) * pred_max,
            "elapsed time above the tick prediction (late)")
    require(masked_lvt <= 5 and svr_writes <= 2,
            "masked LVT / SVR write counts out of bounds")

    require(r_mask == mask and r_capacity == capacity,
            "result mask/capacity mismatch")
    require((r_mappings_before, r_mappings_after)
            == (mappings_before, mappings_after)
            and mappings_final == mappings_before,
            "mapping addition/removal does not close")
    require((r_guards_before, r_guards_after)
            == (guards_before, guards_after)
            and guards_final == guards_before,
            "guard addition/removal does not close")
    require((r_used_before, r_used_after) == (used_before, used_after)
            and used_final == used_before,
            "used table frames not restored")
    require(r_apic_aliases == apic_aliases, "APIC alias count mismatch")
    require(r_kill_tick == kill_tick and kill_tick <= ticks,
            "kill tick mismatch")
    require(r_kill_cr2 == VICTIM_GUARD, "result kill CR2 mismatch")
    require((r_smep_adv, r_smap_adv) == (smep_adv, smap_adv)
            and (r_smep_enabled, r_smap_enabled)
            == (smep_enabled, smap_enabled),
            "SMEP/SMAP evidence mismatch")
    require(candidate_cr3 != old_cr3
            and int(candidate_cr3, 16) % 4096 == 0
            and int(old_cr3, 16) % 4096 == 0,
            "CR3 values invalid")
    require(int(apic_phys, 16) % 4096 == 0 and int(apic_phys, 16) != 0,
            "APIC physical page invalid")

    rcap, rused, retained, returned = (int(v) for v in retained_rec.groups())
    require(rcap == capacity and rused == used_final,
            "retained geometry mismatch")
    require(retained == rused and retained + returned == capacity,
            "live candidate frames not exactly retained")
    return {
        "ticks": ticks,
        "switches": switches,
        "preemptions": preemptions,
        "per_worker": per_worker,
        "victim_preemptions": victim_preemptions,
        "kill_tick": kill_tick,
        "capacity": capacity,
        "used_final": used_final,
        "closure_latched": closure_latched,
        "max_watermark": max_watermark,
        "min_headroom": min_headroom,
        "victim_watermark": victim_watermark,
    }


def replay(directory, require_scheduler):
    directory = Path(directory)
    profile_log = directory / f"{PROFILE}-serial.log"
    for path in sorted(directory.glob("qemu-*-serial.log")):
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != profile_log.name:
            require("[CR3G-" not in data,
                    f"cr3-scheduler records outside probe in {path.name}")
            require("[UMODE-" not in data or path.name == "qemu-user-mode-serial.log",
                    f"user-mode records outside probe in {path.name}")
            require("[UPROC-" not in data or path.name == "qemu-user-process-serial.log",
                    f"user-process records outside probe in {path.name}")
            require("[UPRE-" not in data or path.name == "qemu-user-preempt-serial.log",
                    f"user-preempt records outside probe in {path.name}")
            require("[USCHED-" not in data or path.name == "qemu-unified-sched-serial.log",
                    f"unified-sched records outside probe in {path.name}")
    if require_scheduler or profile_log.exists():
        require(profile_log.exists(), "cr3-scheduler serial log missing")
        evidence = check_scheduler(
            profile_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "cr3-scheduler replay OK: ticks={ticks} switches={switches} "
            "preemptions={preemptions} per_worker={per_worker} "
            "victim_preemptions={victim_preemptions} "
            "kill_tick={kill_tick} capacity={capacity} "
            "used_final={used_final} "
            "closure_latched={closure_latched} "
            "max_watermark={max_watermark} "
            "min_headroom={min_headroom} "
            "victim_watermark={victim_watermark}".format(**evidence)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-cr3-scheduler", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_cr3_scheduler)
    except CheckError as error:
        print(f"cr3-scheduler check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
