#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay UM-02b timer-preemption/sleep evidence; enforce isolation.

Records must appear in the user-preempt profile log and nowhere
else: BASE/WRITE/EXIT/RESULT exactly once, the per-process LOAD
exactly three times (pid order 1, 2, 3), the timer LOAD exactly
once, KILL exactly twice (10 [UPRE- records total). Accounting is
recomputed from the RESULT fields (ADR-082): every tick is
classified exactly once (user quantum, user preempt, user solo or
idle; kernel ticks must be zero), processes 1 and 2 are each
preempted at least PREEMPT_MIN times, three sleeps request
32+64+96 ticks and observe at least that, an idle window is
proven, dispatches decompose by cause, CR3 switches are
dispatches + 1, 27 frames are claimed and returned, candidate
mappings grow by exactly 8 (seven user leaves plus the APIC
alias) and guards by exactly 1 and both restore to baseline, the
blocker mask is exactly the production NO-GO bit, the write
checksum is recomputed from the known blob string, and
candidate-frame retention is joined with the normal retained
record that follows the switch back
(root_was_active_preempt=1). The LAPIC calibration interval, the
one-millisecond load and the PM elapsed-time window are
recomputed as in the CR3-02 checker.
"""

import argparse
from pathlib import Path
import re
import sys

PROFILE = "qemu-user-preempt"
EXPECTED_BLOCKER_MASK = 1 << 19
PROCESSES = 3
# Per-pid LOAD evidence, as UM-02a: user leaves, claimed frames,
# and whether the A-only VA is a present-but-supervisor probe leaf
# in that root.
LOAD_EXPECTED = {
    1: {"user_leaves": 7, "frames": 7, "probe_supervisor": 0},
    2: {"user_leaves": 6, "frames": 10, "probe_supervisor": 1},
    3: {"user_leaves": 6, "frames": 10, "probe_supervisor": 1},
}
FRAMES = 27
EXIT_CODE = 42
CODE_VA = 0x400000
A_ONLY_VA = 0x408000
# The blob writes 14 bytes from the data page: the 13-byte string
# plus the zero byte after it in the zeroed frame.
WRITE_TEXT = b"ZYROS-UPRE-A\n\x00"
PREEMPT_MIN = 4
TICK_CAP = 1024
SLEEP_REQUESTED = 32 + 64 + 96
MAPPING_ADDITIONS = 8
GUARD_ADDITIONS = 1
ENTRY_WATERMARK_LIMIT = 16384
REFERENCE_HZ = 3579545
# Scripted syscall/yield totals per pid: A getpid, yield, sleep,
# write, write -EFAULT, -ENOSYS, sleep -EINVAL, exit; B and C
# getpid, yield, sleep, then their fault kills.
EXIT_SYSCALLS = 8
KILL_SYSCALLS = 3
YIELDS_PER_PROCESS = 1


def fnv1a64(data):
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x100000001B3) & ((1 << 64) - 1)
    return value


WRITE_CHECKSUM = fnv1a64(WRITE_TEXT)

BASE = re.compile(
    r"\[UPRE-BASE\] blocker_mask=(\d+) blockers=(\d+) levels=(\d+) "
    r"candidate_capacity=(\d+) candidate_used=(\d+) mappings=(\d+) "
    r"guards=(\d+) user_leaves=0 pmm_allocated=(\d+) "
    r"smep_advertised=([01]) smap_advertised=([01]) production_no_go=1"
)
LOAD = re.compile(
    r"\[UPRE-LOAD\] pid=([123]) root=(0x[0-9a-f]{16}) "
    r"user_leaves=(\d+) guard=1 frames=(\d+) kernel_half_equal=1 "
    r"probe_supervisor=([01])"
)
TIMER_LOAD = re.compile(
    r"\[UPRE-LOAD\] lvtt=131136 staged_lvtt=196672 "
    r"initial=([0-9]{1,10}) before=([0-9]{1,10}) after=([0-9]{1,10}) "
    r"pred_min_pm=([0-9]{1,10}) pred_max_pm=([0-9]{1,10})"
)
WRITE = re.compile(
    r"\[UPRE-WRITE\] pid=1 len=(\d+) checksum=(0x[0-9a-f]{16})"
)
EXIT = re.compile(
    r"\[UPRE-EXIT\] pid=1 code=(\d+) dispatches=(\d+) syscalls=(\d+) "
    r"yields=(\d+)"
)
KILL = re.compile(
    r"\[UPRE-KILL\] pid=([23]) vector=14 error=(\d+) "
    r"cr2=(0x[0-9a-f]{16}) rip=(0x[0-9a-f]{16}) dispatches=(\d+) "
    r"syscalls=(\d+) yields=(\d+) resumed=0"
)
RESULT = re.compile(
    r"\[UPRE-RESULT\] masked=0 periodic=1 vector=64 ticks=(\d+) "
    r"hardware_eoi=(\d+) spurious=(\d+) isr_evidence=(\d+) "
    r"need_resched=(\d+) dispatches=(\d+) preemptions=(\d+) "
    r"preempt1=(\d+) preempt2=(\d+) preempt3=(\d+) preempt_min=(\d+) "
    r"yields=(\d+) sleeps=(\d+) wakes=(\d+) sleep_requested=(\d+) "
    r"sleep_observed=(\d+) sleep_slack_max=(\d+) exits=(\d+) "
    r"kills=(\d+) exit_code=(\d+) syscalls=(\d+) resumes=(\d+) "
    r"getpid=(\d+) write_ok=(\d+) write_efault=(\d+) "
    r"write_einval=(\d+) enosys=(\d+) user_quantum_ticks=(\d+) "
    r"user_preempt_ticks=(\d+) user_solo_ticks=(\d+) idle_ticks=(\d+) "
    r"kernel_ticks=(\d+) idle_entries=(\d+) idle_dispatches=(\d+) "
    r"first_runs=(\d+) cr3_switches=(\d+) frames_claimed=(\d+) "
    r"frames_returned=(\d+) blocker_mask=(\d+) "
    r"candidate_capacity=(\d+) mappings_before=(\d+) "
    r"mappings_after=(\d+) mappings_final=(\d+) guards_before=(\d+) "
    r"guards_after=(\d+) guards_final=(\d+) used_before=(\d+) "
    r"used_after=(\d+) used_final=(\d+) apic_aliases=(\d+) "
    r"smep_advertised=([01]) smap_advertised=([01]) "
    r"smep_enabled=([01]) smap_enabled=([01]) additions_removed=(\d+) "
    r"switch_back_verified=(\d+) entry_watermark=(\d+) "
    r"closure_latched=([01]) irr_pending=([01]) "
    r"initial=([0-9]{1,10}) elapsed_min_pm=([0-9]{1,10}) "
    r"elapsed_max_pm=([0-9]{1,10}) pred_min_pm=([0-9]{1,10}) "
    r"pred_max_pm=([0-9]{1,10}) masked_lvt=([0-9]) svr_writes=([0-9]) "
    r"candidate_cr3=(0x[0-9a-f]{16}) old_cr3=(0x[0-9a-f]{16}) "
    r"apic_phys=(0x[0-9a-f]{16}) isr_active=0 if=0 gates_restored=1 "
    r"production_no_go=1 count_writes=4 lvtt_writes=3 stopped=1 "
    r"restored=1 retained=0"
)
RETAINED = re.compile(
    r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=(\d+) used=(\d+) "
    r"retained=(\d+) returned=(\d+) root_active_production=1 root_was_active_preempt=1 "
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
            "user-preempt calibration requires a validated FADT")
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


def check_user_preempt(serial):
    require("[UPRE-FAIL]" not in serial, "user-preempt failure record present")
    # APIC-LIVE publication/calibration records come from the buddy
    # page-table experiment and this probe's own calibration;
    # timer/scheduler/UM-01/UM-02a records would mean the profile
    # was not isolated.
    for foreign in ("[UMODE-", "[UPROC-", "[USCHED-", "[CR3S-", "[CR3G-",
                    "[SCHEDPOL-", "[SCHED-", "[APIC-PERIODIC-"):
        require(foreign not in serial,
                f"foreign records {foreign} inside the user-preempt profile")
    for prefix in ("[UPRE-BASE]", "[UPRE-WRITE]", "[UPRE-EXIT]",
                   "[UPRE-RESULT]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    require(serial.count("[UPRE-LOAD]") == 4, "wrong [UPRE-LOAD] count")
    require(serial.count("[UPRE-KILL]") == 2, "wrong [UPRE-KILL] count")
    require(serial.count("[UPRE-") == 10, "wrong total [UPRE- record count")
    base = BASE.search(serial)
    loads = list(LOAD.finditer(serial))
    timer_load = TIMER_LOAD.search(serial)
    write = WRITE.search(serial)
    exit_ = EXIT.search(serial)
    kills = list(KILL.finditer(serial))
    result = RESULT.search(serial)
    retained_rec = RETAINED.search(serial)
    for name, match in (("BASE", base), ("timer LOAD", timer_load),
                        ("WRITE", write), ("EXIT", exit_),
                        ("RESULT", result), ("RETAINED", retained_rec)):
        require(match is not None, f"malformed or missing {name} record")
    require(len(loads) == 3, "malformed or missing LOAD record")
    require(len(kills) == 2, "malformed or missing KILL record")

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

    roots = {}
    load_frames = 0
    for load, expected_pid in zip(loads, (1, 2, 3)):
        pid = int(load.group(1))
        require(pid == expected_pid, "LOAD pid order is not 1, 2, 3")
        root = int(load.group(2), 16)
        require(root != 0 and root & 0xFFF == 0, "LOAD root not a root frame")
        roots[pid] = root
        expected = LOAD_EXPECTED[pid]
        require(int(load.group(3)) == expected["user_leaves"],
                f"pid {pid} user leaf count mismatch")
        require(int(load.group(4)) == expected["frames"],
                f"pid {pid} frame count mismatch")
        require(int(load.group(5)) == expected["probe_supervisor"],
                f"pid {pid} probe_supervisor mismatch")
        load_frames += int(load.group(4))
    require(len(set(roots.values())) == PROCESSES,
            "processes do not have distinct roots")
    require(load_frames == FRAMES, "LOAD frames do not total 27")

    low, high = check_calibration(serial)
    initial = low * 3580 // REFERENCE_HZ
    require(100000 <= initial <= 10000000, "load outside bounded range")
    pred_min = -(-(REFERENCE_HZ * initial) // high) - 1
    pred_max = REFERENCE_HZ * initial // low + 1
    require(0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15,
            "prediction interval too wide")
    (load_initial, _load_before, _load_after, load_pred_min,
     load_pred_max) = (int(v) for v in timer_load.groups())
    require(load_initial == initial
            and (load_pred_min, load_pred_max) == (pred_min, pred_max),
            "timer LOAD load or prediction mismatch")

    groups = result.groups()
    values = [int(v) for v in groups[:66]]
    (ticks, eois, spurious, isr_evidence, need_resched, dispatches,
     preemptions, preempt1, preempt2, preempt3, preempt_min, yields,
     sleeps, wakes, sleep_requested, sleep_observed, sleep_slack_max,
     exits, r_kills, exit_code, syscalls, resumes, getpid, write_ok,
     write_efault, write_einval, enosys, quantum_ticks, preempt_ticks,
     solo_ticks, idle_ticks, kernel_ticks, idle_entries,
     idle_dispatches, first_runs, cr3_switches, claimed, returned,
     r_mask, r_capacity, mappings_before, mappings_after,
     mappings_final, guards_before, guards_after, guards_final,
     used_before, used_after, used_final, apic_aliases, r_smep_adv,
     r_smap_adv, smep_enabled, smap_enabled, additions_removed,
     switch_back_verified, entry_watermark, closure_latched,
     irr_pending, r_initial, elapsed_min, elapsed_max, r_pred_min,
     r_pred_max, masked_lvt, svr_writes) = values
    candidate_cr3, old_cr3, apic_phys = (int(v, 16) for v in groups[66:69])

    require(ticks == eois == isr_evidence,
            "ticks, EOIs and ISR evidence differ")
    require(0 < ticks < TICK_CAP, "tick count outside the cap")
    require(spurious == 0 and need_resched == 0,
            "spurious or pending reschedule evidence present")
    require(kernel_ticks == 0, "a tick interrupted kernel code")
    require(ticks == quantum_ticks + preempt_ticks + solo_ticks + idle_ticks,
            "ticks do not decompose into quantum, preempt, solo, idle")
    require(quantum_ticks > 0,
            "no quantum ticks: quantum-one regression cannot pass")
    require(preempt_ticks == preemptions,
            "preempt ticks do not equal preemptions")
    require(preempt1 + preempt2 + preempt3 == preemptions,
            "per-process preemptions do not recompute")
    require(preempt1 >= PREEMPT_MIN and preempt2 >= PREEMPT_MIN,
            "a compute process exited below the preemption minimum")
    require(preempt_min == min(preempt1, preempt2),
            "preempt_min does not recompute")
    require(sleeps == 3 and wakes == 3, "sleep/wake count mismatch")
    require(sleep_requested == SLEEP_REQUESTED,
            "sleep requested total mismatch")
    require(sleep_observed >= sleep_requested,
            "a sleeper woke before its requested duration")
    require(sleep_slack_max <= sleep_observed - sleep_requested,
            "sleep slack exceeds the observed slack total")
    require(idle_ticks >= 1 and idle_entries >= 1
            and idle_dispatches >= 1,
            "idle window not proven")
    require(idle_dispatches <= idle_entries,
            "idle dispatches exceed idle entries")
    require(exits == 1 and r_kills == 2 and exit_code == EXIT_CODE,
            "exit/kill accounting mismatch")
    require(first_runs == PROCESSES, "first-run count mismatch")
    require(yields == PROCESSES * YIELDS_PER_PROCESS, "yield count mismatch")
    require(getpid == 3 and write_ok == 1 and write_efault == 1
            and write_einval == 1 and enosys == 1,
            "syscall outcome accounting mismatch")
    # Every dispatch ends in exactly one of preemption, yield,
    # sleep, exit, kill or a resume-after-syscall (getpid /
    # successful or rejected write / rejected sleep / -ENOSYS).
    require(dispatches == preemptions + yields + sleeps + exits
            + r_kills + resumes,
            "dispatch accounting identity mismatch")
    require(resumes == getpid + write_ok + write_efault + write_einval
            + enosys,
            "resume accounting identity mismatch")
    require(syscalls == yields + sleeps + exits + resumes,
            "syscall accounting identity mismatch")
    require(cr3_switches == dispatches + 1,
            "CR3 switch accounting identity mismatch")
    require(claimed == FRAMES and returned == FRAMES,
            "process frame accounting mismatch")
    require(r_mask == EXPECTED_BLOCKER_MASK,
            "result blocker mask is not exactly the production NO-GO bit")
    require(r_capacity == capacity, "result capacity mismatch")
    require(mappings_before == mappings
            and mappings_after == mappings_before + MAPPING_ADDITIONS
            and mappings_final == mappings_before,
            "mapping addition/removal does not close")
    require(guards_before == guards
            and guards_after == guards_before + GUARD_ADDITIONS
            and guards_final == guards_before,
            "guard addition/removal does not close")
    require(used_before == used and used_before <= used_after <= capacity
            and used_final == used_before,
            "used table frames not restored")
    require(apic_aliases >= 2, "APIC alias count below active+candidate")
    require((r_smep_adv, r_smap_adv) == (smep_adv, smap_adv),
            "SMEP/SMAP advertisement mismatch")
    require(smep_enabled == smep_adv, "SMEP enable does not match advertisement")
    require(smap_enabled == smap_adv, "SMAP enable does not match advertisement")
    require(additions_removed == 1 and switch_back_verified == 1,
            "teardown evidence missing")
    require(0 < entry_watermark < ENTRY_WATERMARK_LIMIT,
            "entry watermark out of range")
    require(closure_latched == irr_pending,
            "closure latch and pending IRR evidence differ")
    require(r_initial == initial
            and (r_pred_min, r_pred_max) == (pred_min, pred_max),
            "result load or prediction mismatch")
    require(elapsed_min <= elapsed_max, "elapsed interval inverted")
    require(elapsed_max >= ticks * pred_min,
            "elapsed time below the tick prediction (early)")
    # No late bound: fixed-iteration user compute plus host
    # stalls coalesce timer periods, stretching elapsed time
    # without adding ticks (UM02B-DESIGN stall-flake rule).
    # Count identities are the stall-immune evidence.
    require(masked_lvt <= 5 and svr_writes <= 2,
            "masked LVT / SVR write counts out of bounds")
    require(candidate_cr3 == roots[1],
            "candidate CR3 does not join the pid 1 LOAD root")
    require(old_cr3 != candidate_cr3 and old_cr3 % 4096 == 0,
            "old CR3 invalid")
    require(apic_phys != 0 and apic_phys % 4096 == 0,
            "APIC physical page invalid")

    require(int(write.group(1)) == len(WRITE_TEXT), "write length mismatch")
    require(int(write.group(2), 16) == WRITE_CHECKSUM,
            "write checksum does not recompute")

    e_code, e_dispatches, e_syscalls, e_yields = (
        int(v) for v in exit_.groups())
    require(e_code == EXIT_CODE, "exit code mismatch")
    require(e_syscalls == EXIT_SYSCALLS and e_yields == YIELDS_PER_PROCESS,
            "EXIT counters mismatch")

    # Kill order is timing-dependent (C's shorter compute can
    # reach its W^X write before B wakes to probe); validate
    # each kill against its own pid's expected fault instead of
    # a fixed sequence. B reads the A-only VA (error 5), C
    # writes its code page (W^X, error 7).
    expected_kills = {2: (5, A_ONLY_VA), 3: (7, CODE_VA)}
    require({int(k.group(1)) for k in kills} == {2, 3},
            "kill pids are not exactly {2, 3}")
    kill_dispatches = 0
    for kill in kills:
        pid = int(kill.group(1))
        error, cr2 = expected_kills[pid]
        require(int(kill.group(2)) == error, "kill error mismatch")
        require(int(kill.group(3), 16) == cr2, "kill CR2 mismatch")
        rip = int(kill.group(4), 16)
        require(CODE_VA <= rip < CODE_VA + 0x1000,
                "kill RIP outside the blob code page")
        require(int(kill.group(6)) == KILL_SYSCALLS
                and int(kill.group(7)) == YIELDS_PER_PROCESS,
                f"pid {pid} KILL counters mismatch")
        kill_dispatches += int(kill.group(5))
    require(e_dispatches + kill_dispatches == dispatches,
            "terminal dispatch counts do not join RESULT dispatches")

    require(base.start() < loads[0].start() < loads[1].start()
            < loads[2].start() < write.start() < exit_.start(),
            "BASE/LOAD/WRITE/EXIT records out of order")
    require(loads[2].start() < kills[0].start() < kills[1].start()
            and kills[1].start() < serial.index("[APIC-LIVE-CAL-SAMPLE]")
            < timer_load.start() < result.start() < retained_rec.start(),
            "calibration/timer LOAD/RESULT/retained records out of order")

    rcap, rused, retained, rreturned = (int(v) for v in retained_rec.groups())
    require(rcap == capacity and rused == used_final,
            "retained geometry mismatch")
    require(retained == used and retained + rreturned == capacity,
            "live candidate frames not exactly retained")
    return {
        "ticks": ticks,
        "dispatches": dispatches,
        "preemptions": preemptions,
        "preempt_min": preempt_min,
        "sleeps": sleeps,
        "sleep_observed": sleep_observed,
        "idle_ticks": idle_ticks,
        "capacity": capacity,
        "used_final": used_final,
        "closure_latched": closure_latched,
        "checksum": WRITE_CHECKSUM,
    }


def replay(directory, require_user_preempt):
    directory = Path(directory)
    profile_log = directory / f"{PROFILE}-serial.log"
    for path in sorted(directory.glob("qemu-*-serial.log")):
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != profile_log.name:
            require("[UPRE-" not in data,
                    f"user-preempt records outside probe in {path.name}")
            require("[UPROC-" not in data
                    or path.name == "qemu-user-process-serial.log",
                    f"user-process records outside probe in {path.name}")
            require("[UMODE-" not in data
                    or path.name == "qemu-user-mode-serial.log",
                    f"user-mode records outside probe in {path.name}")
            require("[USCHED-" not in data
                    or path.name == "qemu-unified-sched-serial.log",
                    f"unified-sched records outside probe in {path.name}")
    if require_user_preempt or profile_log.exists():
        require(profile_log.exists(), "user-preempt serial log missing")
        evidence = check_user_preempt(
            profile_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "user-preempt replay OK: ticks={ticks} "
            "dispatches={dispatches} preemptions={preemptions} "
            "preempt_min={preempt_min} sleeps={sleeps} "
            "sleep_observed={sleep_observed} idle_ticks={idle_ticks} "
            "capacity={capacity} used_final={used_final} "
            "closure_latched={closure_latched} "
            "checksum=0x{checksum:016x}".format(**evidence)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-user-preempt", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_user_preempt)
    except CheckError as error:
        print(f"user-preempt check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
