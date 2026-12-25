#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay NV-01a unified-dispatcher evidence; enforce isolation.

Records must appear in the unified-sched profile log and nowhere
else: BASE and RESULT exactly once, LOAD exactly four times
(worker, worker, user pid 1, user pid 2), 6 [USCHED- records
total, no FAIL. Accounting is recomputed from the RESULT fields
(ADR-086): every tick is classified exactly once
(kernel_worker/user_quantum/user_preempt/idle; dispatcher and
IRQ ticks zero), each of the four entities is preempted at
least MIN_PREEMPTIONS times, six sleeps request 376 ticks and
observe at least that, an idle window is proven, dispatches
decompose by cause and switches are exactly twice dispatches,
the 3x3 root-transition matrix sums to dispatches and its
off-diagonal sum recomputes the dispatch CR3 loads (total loads
add idle-entry and the two setup/teardown loads), heap/lock/
Buddy/frame accounting closes exactly, candidate mappings grow
by exactly 9 (APIC alias plus eight guarded stack pages) and
guards by exactly 3 and both restore to baseline with zero
candidate user leaves, the blocker mask is exactly the
production NO-GO bit, and candidate-frame retention is joined
with the retained record that follows the switch back
(root_was_active_unified=1). The LAPIC calibration interval,
one-millisecond load and PM elapsed window are recomputed as
in the UM-02b checker, with an early bound only: no late bound,
so host stalls coalescing timer periods cannot flake it.
"""

import argparse
from pathlib import Path
import re
import sys

PROFILE = "qemu-unified-sched"
NORMAL_LOG = "qemu-normal-serial.log"
CAPACITY_LOGS = {
    "qemu-buddy-capacity-free-blocks-serial.log",
    "qemu-buddy-capacity-bitmap-serial.log",
    "qemu-buddy-capacity-prepared-descriptors-serial.log",
    "qemu-buddy-capacity-committed-descriptors-serial.log",
}
RT_SKIP = "[RT-SKIP] class=buddy-capacity retained=1"
EXPECTED_BLOCKER_MASK = 1 << 19
WORKERS = 2
USERS = 2
QUANTUM = 4
MIN_PREEMPTIONS = 4
TICK_CAP = 1024
YIELDS_TOTAL = 12
SLEEPS_TOTAL = 6
SLEEP_REQUESTED = 376
GETPID_TOTAL = 2
SYSCALLS_TOTAL = 10
EXIT_CODES = (42, 7)
FRAMES = 20
MAPPING_ADDITIONS = 9
GUARD_ADDITIONS = 3
ENTRY_WATERMARK_LIMIT = 16384
WORK_TOTAL = 12_000_000
RESULTS_SUM = ((1 << 32) | 6_000_000) + ((2 << 32) | 6_000_000)
STACK_WINDOW_BASE = 0xFFFF_FE02_0000_0000
SLOT_STRIDE = 20 * 1024
REFERENCE_HZ = 3579545

BASE = re.compile(
    r"\[USCHED-BASE\] blocker_mask=(\d+) blockers=(\d+) levels=(\d+) "
    r"workers=2 users=2 quantum=4 tick_cap=1024 "
    r"candidate_capacity=(\d+) candidate_used=(\d+) mappings=(\d+) "
    r"guards=(\d+) user_leaves=0 pmm_allocated=(\d+) "
    r"smep_advertised=([01]) smap_advertised=([01]) production_no_go=1"
)
LOAD_WORKER = re.compile(
    r"\[USCHED-LOAD\] id=([12]) kind=kernel_worker "
    r"stack=(0x[0-9a-f]{16}) guard=1 frames=4 heap_blocks=8"
)
LOAD_USER = re.compile(
    r"\[USCHED-LOAD\] id=([34]) kind=user_process pid=([12]) "
    r"root=(0x[0-9a-f]{16}) user_leaves=6 guard=1 frames=10 "
    r"kernel_half_equal=1"
)
RESULT_FIELDS = (
    "hardware_eoi spurious isr_evidence need_resched workers users "
    "quantum dispatches switches preemptions deferred_preemptions "
    "preempt1 preempt2 preempt3 preempt4 preempt_min yields sleeps "
    "wakes sleep_requested sleep_observed sleep_slack_max exits "
    "exit_code1 exit_code2 syscalls resumes getpid "
    "kernel_worker_ticks user_quantum_ticks user_preempt_ticks "
    "idle_ticks dispatcher_ticks irq_ticks idle_entries "
    "idle_dispatches first_runs queue_max_len queue_final_len "
    "t00 t01 t02 t10 t11 t12 t20 t21 t22 cr3_loads idle_cr3_loads "
    "cr3_setup_loads cr3_total_loads worker_heap_allocs "
    "worker_heap_frees heap_allocs heap_frees heap_live_blocks "
    "heap_live_bytes lock_acquisitions lock_releases lock_max_depth "
    "lock_final_depth buddy_free_before buddy_free_after "
    "buddy_alloc_after frames_claimed frames_returned blocker_mask "
    "candidate_capacity mappings_before mappings_after "
    "mappings_final guards_before guards_after guards_final "
    "used_before used_after used_final apic_aliases "
    "smep_advertised smap_advertised smep_enabled smap_enabled "
    "additions_removed switch_back_verified entry_watermark "
    "worker_watermark_max worker_headroom_min work_total "
    "results_sum closure_latched irr_pending initial load_before "
    "load_after elapsed_min_pm elapsed_max_pm pred_min_pm "
    "pred_max_pm masked_lvt svr_writes"
).split()
RESULT = re.compile(
    r"\[USCHED-RESULT\] masked=0 periodic=1 vector=64 ticks=(\d+) "
    + " ".join(rf"{name}=(\d+)" for name in RESULT_FIELDS)
    + r" kernel_cr3=(0x[0-9a-f]{16}) user_root1=(0x[0-9a-f]{16}) "
    r"user_root2=(0x[0-9a-f]{16}) old_cr3=(0x[0-9a-f]{16}) "
    r"apic_phys=(0x[0-9a-f]{16}) isr_active=0 if=0 gates_restored=1 "
    r"production_no_go=1 count_writes=4 lvtt_writes=3 stopped=1 "
    r"restored=1 retained=0"
)
RETAINED = re.compile(
    r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=(\d+) used=(\d+) "
    r"retained=(\d+) returned=(\d+) root_active_production=1 "
    r"root_was_active_unified=1 returned_after_switch_back=1 "
    r"additions_removed=1"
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
            "unified-sched calibration requires a validated FADT")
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


def check_unified_sched(serial):
    require("[USCHED-FAIL]" not in serial,
            "unified-sched failure record present")
    for foreign in ("[RT-", "[SCHEDPOL-", "[UPRE-", "[SCHED-",
                    "[CR3G-", "[CR3S-", "[UMODE-", "[UPROC-",
                    "[APIC-PERIODIC-"):
        require(foreign not in serial,
                f"foreign records {foreign} inside the unified-sched profile")
    require(serial.count("[USCHED-BASE]") == 1, "wrong [USCHED-BASE] count")
    require(serial.count("[USCHED-LOAD]") == 4, "wrong [USCHED-LOAD] count")
    require(serial.count("[USCHED-RESULT]") == 1,
            "wrong [USCHED-RESULT] count")
    require(serial.count("[USCHED-") == 6,
            "wrong total [USCHED- record count")
    base = BASE.search(serial)
    worker_loads = list(LOAD_WORKER.finditer(serial))
    user_loads = list(LOAD_USER.finditer(serial))
    result = RESULT.search(serial)
    retained_rec = RETAINED.search(serial)
    for name, match in (("BASE", base), ("RESULT", result),
                        ("RETAINED", retained_rec)):
        require(match is not None, f"malformed or missing {name} record")
    require(len(worker_loads) == 2, "malformed or missing worker LOAD")
    require(len(user_loads) == 2, "malformed or missing user LOAD")

    (mask, blockers, levels, capacity, used, mappings, guards,
     pmm_allocated, smep_adv, smap_adv) = (int(v) for v in base.groups())
    require(mask == EXPECTED_BLOCKER_MASK,
            "blocker mask is not exactly the production NO-GO bit")
    require(blockers == 21, "blocker count mismatch")
    require(levels == 4, "paging level count mismatch")
    require(capacity == 512, "candidate capacity mismatch")
    require(0 < used <= capacity, "candidate geometry invalid")
    require(mappings > 0, "candidate has no mappings")
    require(pmm_allocated >= capacity,
            "PMM baseline below the candidate frames")

    for load, expected_id in zip(worker_loads, (1, 2)):
        require(int(load.group(1)) == expected_id,
                "worker LOAD id order is not 1, 2")
        stack = int(load.group(2), 16)
        expected_stack = (STACK_WINDOW_BASE
                          + (expected_id - 1) * SLOT_STRIDE + 4096)
        require(stack == expected_stack,
                "worker stack is not the guarded window slot")
    roots = {}
    for load, expected_id, expected_pid in zip(user_loads, (3, 4), (1, 2)):
        require(int(load.group(1)) == expected_id
                and int(load.group(2)) == expected_pid,
                "user LOAD id/pid order mismatch")
        root = int(load.group(3), 16)
        require(root != 0 and root & 0xFFF == 0,
                "user LOAD root not a root frame")
        roots[expected_pid] = root
    require(len(set(roots.values())) == USERS,
            "user processes do not have distinct roots")

    low, high = check_calibration(serial)
    initial = low * 3580 // REFERENCE_HZ
    require(100000 <= initial <= 10000000, "load outside bounded range")
    pred_min = -(-(REFERENCE_HZ * initial) // high) - 1
    pred_max = REFERENCE_HZ * initial // low + 1
    require(0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15,
            "prediction interval too wide")

    groups = result.groups()
    ticks = int(groups[0])
    values = dict(zip(RESULT_FIELDS,
                      (int(v) for v in groups[1:1 + len(RESULT_FIELDS)])))
    kernel_cr3, user_root1, user_root2, old_cr3, apic_phys = (
        int(v, 16) for v in groups[1 + len(RESULT_FIELDS):])
    v = values
    preempts = [v["preempt1"], v["preempt2"], v["preempt3"], v["preempt4"]]
    transitions = [[v["t00"], v["t01"], v["t02"]],
                   [v["t10"], v["t11"], v["t12"]],
                   [v["t20"], v["t21"], v["t22"]]]

    require(ticks == v["hardware_eoi"] == v["isr_evidence"],
            "ticks, EOIs and ISR evidence differ")
    require(0 < ticks < TICK_CAP, "tick count outside the cap")
    require(v["spurious"] == 0 and v["need_resched"] == 0,
            "spurious or pending reschedule evidence present")
    require(v["workers"] == WORKERS and v["users"] == USERS
            and v["quantum"] == QUANTUM, "entity/quantum mismatch")
    require(v["dispatcher_ticks"] == 0 and v["irq_ticks"] == 0,
            "a tick interrupted the dispatcher or the handler")
    require(ticks == v["kernel_worker_ticks"] + v["user_quantum_ticks"]
            + v["user_preempt_ticks"] + v["idle_ticks"],
            "ticks do not decompose into the four classes")
    require(v["user_preempt_ticks"] == preempts[2] + preempts[3],
            "user preempt ticks do not equal user preemptions")
    require(v["kernel_worker_ticks"]
            >= QUANTUM * (preempts[0] + preempts[1]
                          - v["deferred_preemptions"]),
            "kernel worker ticks below the preempted quanta")
    require(v["user_quantum_ticks"] > 0 and v["kernel_worker_ticks"] > 0,
            "a tick class is empty: quantum regression cannot pass")
    require(sum(preempts) == v["preemptions"],
            "per-entity preemptions do not recompute")
    require(all(count >= MIN_PREEMPTIONS for count in preempts),
            "an entity exited below the preemption minimum")
    require(v["preempt_min"] == min(preempts),
            "preempt_min does not recompute")
    require(v["yields"] == YIELDS_TOTAL, "yield count mismatch")
    require(v["sleeps"] == SLEEPS_TOTAL and v["wakes"] == SLEEPS_TOTAL,
            "sleep/wake count mismatch")
    require(v["sleep_requested"] == SLEEP_REQUESTED,
            "sleep requested total mismatch")
    require(v["sleep_observed"] >= v["sleep_requested"],
            "a sleeper woke before its requested duration")
    require(v["sleep_slack_max"]
            <= v["sleep_observed"] - v["sleep_requested"],
            "sleep slack exceeds the observed slack total")
    require(v["idle_ticks"] >= 1 and v["idle_entries"] >= 1
            and v["idle_dispatches"] >= 1, "idle window not proven")
    require(v["idle_dispatches"] <= v["idle_entries"],
            "idle dispatches exceed idle entries")
    require(v["exits"] == 4
            and (v["exit_code1"], v["exit_code2"]) == EXIT_CODES,
            "exit accounting mismatch")
    require(v["first_runs"] == 4, "first-run count mismatch")
    require(v["queue_final_len"] == 0 and 1 <= v["queue_max_len"] <= 4,
            "queue length evidence invalid")
    require(v["getpid"] == GETPID_TOTAL and v["resumes"] == GETPID_TOTAL
            and v["syscalls"] == SYSCALLS_TOTAL,
            "syscall accounting mismatch")
    # Every dispatch ends in exactly one of preemption, yield,
    # sleep, syscall resume (getpid) or exit, back in boot.
    require(v["dispatches"] == v["preemptions"] + v["yields"]
            + v["sleeps"] + v["resumes"] + v["exits"],
            "dispatch accounting identity mismatch")
    require(v["switches"] == 2 * v["dispatches"],
            "switch accounting identity mismatch")
    transitions_sum = sum(sum(row) for row in transitions)
    diagonal = transitions[0][0] + transitions[1][1] + transitions[2][2]
    require(transitions_sum == v["dispatches"],
            "root transitions do not sum to dispatches")
    require(v["cr3_loads"] == transitions_sum - diagonal,
            "dispatch CR3 loads do not recompute from transitions")
    require(v["cr3_setup_loads"] == 2, "setup/teardown load count mismatch")
    require(v["cr3_total_loads"] == v["cr3_loads"] + v["idle_cr3_loads"]
            + v["cr3_setup_loads"],
            "total CR3 loads do not recompute")
    require(v["worker_heap_allocs"] == 16 and v["worker_heap_frees"] == 16
            and v["heap_allocs"] == 16 and v["heap_frees"] == 16
            and v["heap_live_blocks"] == 0 and v["heap_live_bytes"] == 0,
            "heap accounting does not close")
    require(v["lock_acquisitions"] == 32
            and v["lock_releases"] == v["lock_acquisitions"]
            and v["lock_max_depth"] == 1 and v["lock_final_depth"] == 0,
            "lock accounting does not close")
    require(v["buddy_free_before"] == 32 and v["buddy_free_after"] == 32
            and v["buddy_alloc_after"] == 0,
            "Buddy accounting does not close")
    require(v["frames_claimed"] == FRAMES and v["frames_returned"] == FRAMES,
            "user frame accounting mismatch")
    require(v["blocker_mask"] == EXPECTED_BLOCKER_MASK,
            "result blocker mask is not exactly the production NO-GO bit")
    require(v["candidate_capacity"] == capacity,
            "result capacity mismatch")
    require(v["mappings_before"] == mappings
            and v["mappings_after"] == mappings + MAPPING_ADDITIONS
            and v["mappings_final"] == mappings,
            "mapping addition/removal does not close")
    require(v["guards_before"] == guards
            and v["guards_after"] == guards + GUARD_ADDITIONS
            and v["guards_final"] == guards,
            "guard addition/removal does not close")
    require(v["used_before"] == used
            and used <= v["used_after"] <= capacity
            and v["used_final"] == used,
            "used table frames not restored")
    require(v["apic_aliases"] >= 2,
            "APIC alias count below active+candidate")
    require((v["smep_advertised"], v["smap_advertised"])
            == (smep_adv, smap_adv), "SMEP/SMAP advertisement mismatch")
    require(v["smep_enabled"] == smep_adv
            and v["smap_enabled"] == smap_adv,
            "SMEP/SMAP enable does not match advertisement")
    require(v["additions_removed"] == 1 and v["switch_back_verified"] == 1,
            "teardown evidence missing")
    require(0 < v["entry_watermark"] < ENTRY_WATERMARK_LIMIT,
            "entry watermark out of range")
    require(0 < v["worker_watermark_max"] < 16384 - 256
            and v["worker_headroom_min"] >= 256 + 2048,
            "worker stack watermark/headroom out of range")
    require(v["work_total"] == WORK_TOTAL
            and v["results_sum"] == RESULTS_SUM,
            "worker work/result evidence mismatch")
    require(v["closure_latched"] == v["irr_pending"],
            "closure latch and pending IRR evidence differ")
    require(v["initial"] == initial
            and (v["pred_min_pm"], v["pred_max_pm"]) == (pred_min, pred_max),
            "result load or prediction mismatch")
    require(v["elapsed_min_pm"] <= v["elapsed_max_pm"],
            "elapsed interval inverted")
    require(v["elapsed_max_pm"] >= ticks * pred_min,
            "elapsed time below the tick prediction (early)")
    # No late bound: fixed-iteration compute plus host stalls
    # coalesce timer periods, stretching elapsed time without
    # adding ticks. Count identities are the stall-immune evidence.
    require(v["masked_lvt"] <= 5 and v["svr_writes"] <= 2,
            "masked LVT / SVR write counts out of bounds")
    require(user_root1 == roots[1] and user_root2 == roots[2],
            "result user roots do not join the LOAD roots")
    require(kernel_cr3 != 0 and kernel_cr3 & 0xFFF == 0
            and kernel_cr3 not in (user_root1, user_root2, old_cr3),
            "kernel CR3 invalid or aliased")
    require(old_cr3 != kernel_cr3 and old_cr3 % 4096 == 0,
            "old CR3 invalid")
    require(apic_phys != 0 and apic_phys % 4096 == 0,
            "APIC physical page invalid")

    require(base.start() < worker_loads[0].start()
            < worker_loads[1].start() < user_loads[0].start()
            < user_loads[1].start()
            < serial.index("[APIC-LIVE-CAL-SAMPLE]")
            < result.start() < retained_rec.start(),
            "BASE/LOAD/calibration/RESULT/retained records out of order")

    rcap, rused, retained, rreturned = (int(x) for x in retained_rec.groups())
    require(rcap == capacity and rused == v["used_final"],
            "retained geometry mismatch")
    require(retained == used and retained + rreturned == capacity,
            "live candidate frames not exactly retained")
    return {
        "ticks": ticks,
        "dispatches": v["dispatches"],
        "switches": v["switches"],
        "preemptions": v["preemptions"],
        "preempt_min": v["preempt_min"],
        "idle_ticks": v["idle_ticks"],
        "cr3_total_loads": v["cr3_total_loads"],
        "capacity": capacity,
        "used_final": v["used_final"],
        "closure_latched": v["closure_latched"],
    }


def replay(directory, require_unified_sched):
    directory = Path(directory)
    profile_log = directory / f"{PROFILE}-serial.log"
    for path in sorted(directory.glob("qemu-*-serial.log")):
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != profile_log.name:
            require("[USCHED-" not in data,
                    f"unified-sched records outside probe in {path.name}")
            require("[UPRE-" not in data
                    or path.name == "qemu-user-preempt-serial.log",
                    f"user-preempt records outside probe in {path.name}")
            require("[SCHEDPOL-" not in data
                    or path.name == "qemu-kernel-sched-policy-serial.log",
                    f"schedpol records outside probe in {path.name}")
            # Runtime records belong to normal boot, except the
            # four Buddy capacity-fallback profiles, which carry
            # exactly one [RT-SKIP] and nothing else (ADR-084).
            if path.name in CAPACITY_LOGS:
                require(data.count("[RT-") == 1 and RT_SKIP in data,
                        f"capacity profile {path.name} must carry "
                        "exactly one [RT-SKIP] class=buddy-capacity")
            else:
                require("[RT-" not in data
                        or path.name == NORMAL_LOG,
                        f"runtime records outside normal boot in "
                        f"{path.name}")
    if require_unified_sched or profile_log.exists():
        require(profile_log.exists(), "unified-sched serial log missing")
        evidence = check_unified_sched(
            profile_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "unified-sched replay OK: ticks={ticks} "
            "dispatches={dispatches} switches={switches} "
            "preemptions={preemptions} preempt_min={preempt_min} "
            "idle_ticks={idle_ticks} cr3_total_loads={cr3_total_loads} "
            "capacity={capacity} used_final={used_final} "
            "closure_latched={closure_latched}".format(**evidence)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-unified-sched", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_unified_sched)
    except CheckError as error:
        print(f"unified-sched check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
