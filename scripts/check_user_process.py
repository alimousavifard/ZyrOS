#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay UM-02a process/syscall-ABI evidence; enforce isolation.

Records must appear in the user-process profile log and nowhere else:
BASE/WRITE/EXIT/RESULT exactly once, LOAD exactly three times (pid
order 1, 2, 3), KILL exactly twice, and one DISPATCH record per
dispatch reported in RESULT (9 + dispatches [UPROC- records total).
Accounting is recomputed from the RESULT fields (ADR-081): three
processes in distinct roots sharing the kernel half, cyclic
cooperative dispatch with a CR3 switch per dispatch plus the final
switch back, one clean exit (code 42), two fault kills (the A-only
VA, present-but-supervisor in the B/C roots, and a W^X code-page
write), one valid write whose FNV-1a64 checksum is recomputed from
the known blob string, three -EFAULT write rejections, one -ENOSYS,
27 frames claimed and returned, and candidate-frame reclamation
joined with the normal retained record that follows the switch back and
the GATE-01 production activation.
The deterministic script counters are exact; the baseline mapping
count is joined between BASE and RESULT, not hardcoded.
"""

import argparse
from pathlib import Path
import re
import sys

PROFILE = "qemu-user-process"
EXPECTED_BLOCKER_MASK = 1 << 19
PROCESSES = 3
# Per-pid LOAD evidence: user leaves, claimed frames, and whether the
# A-only VA is a present-but-supervisor probe leaf in that root
# (ADR-081 as-built deviation: B/C probe_supervisor=1, still 6 user
# leaves and no extra frame; A has the user leaf, 7 user leaves).
LOAD_EXPECTED = {
    1: {"user_leaves": 7, "frames": 7, "probe_supervisor": 0},
    2: {"user_leaves": 6, "frames": 10, "probe_supervisor": 1},
    3: {"user_leaves": 6, "frames": 10, "probe_supervisor": 1},
}
FRAMES = 27
EXIT_CODE = 42
CODE_VA = 0x400000
A_ONLY_VA = 0x408000
WRITE_TEXT = b"ZYROS-UPROC-A\n"
# Deterministic script counters per pid (dispatches/yields/syscalls).
PROCESS_COUNTERS = {
    1: {"dispatches": 11, "yields": 4, "syscalls": 11},
    2: {"dispatches": 12, "yields": 10, "syscalls": 11},
    3: {"dispatches": 14, "yields": 12, "syscalls": 13},
}
ENTRY_WATERMARK_LIMIT = 16384


def fnv1a64(data):
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x100000001B3) & ((1 << 64) - 1)
    return value


WRITE_CHECKSUM = fnv1a64(WRITE_TEXT)

BASE = re.compile(
    r"\[UPROC-BASE\] blocker_mask=(\d+) blockers=(\d+) levels=(\d+) "
    r"candidate_capacity=(\d+) candidate_used=(\d+) mappings=(\d+) "
    r"guards=(\d+) user_leaves=0 pmm_allocated=(\d+) "
    r"smep_advertised=([01]) smap_advertised=([01]) production_no_go=1"
)
LOAD = re.compile(
    r"\[UPROC-LOAD\] pid=([123]) root=(0x[0-9a-f]{16}) "
    r"user_leaves=(\d+) guard=1 frames=(\d+) kernel_half_equal=1 "
    r"probe_supervisor=([01])"
)
DISPATCH = re.compile(
    r"\[UPROC-DISPATCH\] pid=([123]) root=(0x[0-9a-f]{16}) "
    r"dispatches=(\d+) total_dispatches=(\d+)"
)
WRITE = re.compile(
    r"\[UPROC-WRITE\] pid=1 len=(\d+) checksum=(0x[0-9a-f]{16})"
)
EXIT = re.compile(
    r"\[UPROC-EXIT\] pid=1 code=(\d+) dispatches=(\d+) syscalls=(\d+) "
    r"yields=(\d+)"
)
KILL = re.compile(
    r"\[UPROC-KILL\] pid=([23]) vector=14 error=(\d+) "
    r"cr2=(0x[0-9a-f]{16}) rip=(0x[0-9a-f]{16}) dispatches=(\d+) "
    r"syscalls=(\d+) yields=(\d+) resumed=0"
)
RESULT = re.compile(
    r"\[UPROC-RESULT\] processes=(\d+) entries=(\d+) dispatches=(\d+) "
    r"syscalls=(\d+) yields=(\d+) exits=(\d+) kills=(\d+) faults=(\d+) "
    r"resumes=(\d+) getpid=(\d+) write_ok=(\d+) write_efault=(\d+) "
    r"write_einval=(\d+) enosys=(\d+) cr3_switches=(\d+) "
    r"frames_claimed=(\d+) frames_returned=(\d+) kernel_half_equal=1 "
    r"mappings=(\d+) guards=(\d+) user_leaves=0 pmm_allocated=(\d+) "
    r"candidate_capacity=(\d+) entry_watermark=(\d+) smep_enabled=([01]) "
    r"smap_enabled=([01]) p1_state=exited p1_exit_code=(\d+) "
    r"p1_dispatches=(\d+) p1_yields=(\d+) p1_syscalls=(\d+) "
    r"p1_counter=(\d+) p1_error_mask=(\d+) p2_state=killed "
    r"p2_dispatches=(\d+) p2_yields=(\d+) p2_syscalls=(\d+) "
    r"p2_counter=(\d+) p2_faults=(\d+) p3_state=killed "
    r"p3_dispatches=(\d+) p3_yields=(\d+) p3_syscalls=(\d+) "
    r"p3_counter=(\d+) p3_faults=(\d+) old_root_restored=1 "
    r"descriptors_removed=1 rsp0_restored=1 gate_removed=1 "
    r"reclaim_pending=1 production_no_go=1 retained=0"
)
RETAINED = re.compile(
    r"\[PMM-CRITICAL-TABLES-RETAINED\] capacity=(\d+) used=(\d+) "
    r"retained=(\d+) returned=(\d+) root_active_production=1 root_was_active_process=1 "
    r"returned_after_switch_back=1 additions_removed=1"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def expected_dispatch_pids():
    """Cyclic pid rotation, dropping each process at its scripted
    terminal dispatch count (A exits, then B is killed, then C)."""
    remaining = {pid: c["dispatches"] for pid, c in PROCESS_COUNTERS.items()}
    sequence = []
    while any(remaining.values()):
        for pid in (1, 2, 3):
            if remaining[pid]:
                sequence.append(pid)
                remaining[pid] -= 1
    return sequence


def check_user_process(serial):
    require("[UPROC-FAIL]" not in serial, "user-process failure record present")
    # APIC-LIVE publication records come from the buddy page-table
    # experiment every buddy profile runs; timer/scheduler/UM-01
    # records would mean the profile was not isolated.
    for foreign in ("[UMODE-", "[UPRE-", "[USCHED-", "[CR3S-", "[CR3G-",
                    "[SCHEDPOL-", "[SCHED-", "[APIC-PERIODIC-"):
        require(foreign not in serial,
                f"foreign records {foreign} inside the user-process profile")
    for prefix in ("[UPROC-BASE]", "[UPROC-WRITE]", "[UPROC-EXIT]",
                   "[UPROC-RESULT]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    require(serial.count("[UPROC-LOAD]") == 3, "wrong [UPROC-LOAD] count")
    require(serial.count("[UPROC-KILL]") == 2, "wrong [UPROC-KILL] count")
    base = BASE.search(serial)
    loads = list(LOAD.finditer(serial))
    write = WRITE.search(serial)
    exit_ = EXIT.search(serial)
    kills = list(KILL.finditer(serial))
    result = RESULT.search(serial)
    retained_rec = RETAINED.search(serial)
    dispatches = list(DISPATCH.finditer(serial))
    for name, match in (("BASE", base), ("WRITE", write), ("EXIT", exit_),
                        ("RESULT", result), ("RETAINED", retained_rec)):
        require(match is not None, f"malformed or missing {name} record")
    require(len(loads) == 3, "malformed or missing LOAD record")
    require(len(kills) == 2, "malformed or missing KILL record")
    require(dispatches, "missing DISPATCH records")
    require(len(dispatches) == serial.count("[UPROC-DISPATCH]"),
            "malformed DISPATCH record")

    (mask, blockers, levels, capacity, used, mappings, guards,
     pmm_allocated, smep_adv, smap_adv) = (int(v) for v in base.groups())
    require(mask == EXPECTED_BLOCKER_MASK,
            "blocker mask is not exactly the production NO-GO bit")
    require(blockers == 21, "blocker count mismatch")
    require(levels == 4, "paging level count mismatch")
    require(capacity > 0 and 0 < used <= capacity, "candidate geometry invalid")
    require(mappings > 0, "candidate has no mappings")
    require(guards == 0, "baseline guard count mismatch")
    require(pmm_allocated == capacity,
            "PMM baseline is not exactly the candidate frames")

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

    values = [int(v) for v in result.groups()]
    (processes, entries, r_dispatches, syscalls, yields, exits, r_kills,
     faults, resumes, getpid, write_ok, write_efault, write_einval,
     enosys, cr3_switches, claimed, returned, r_mappings, r_guards,
     r_pmm, r_capacity, entry_watermark, smep_enabled, smap_enabled,
     p1_exit_code, p1_dispatches, p1_yields, p1_syscalls, p1_counter,
     p1_error_mask, p2_dispatches, p2_yields, p2_syscalls, p2_counter,
     p2_faults, p3_dispatches, p3_yields, p3_syscalls, p3_counter,
     p3_faults) = values
    require(processes == PROCESSES, "process count mismatch")
    require(exits == 1, "exit count mismatch")
    require(r_kills == 2, "kill count mismatch")
    require(faults == 2, "fault count mismatch")
    require(getpid == 3, "getpid count mismatch")
    require(write_ok == 1, "valid write count mismatch")
    require(write_efault == 3, "write -EFAULT count mismatch")
    require(write_einval == 0, "write -EINVAL count mismatch")
    require(enosys == 1, "-ENOSYS count mismatch")
    # Every dispatch ends in exactly one of yield, exit, kill or a
    # resume-after-syscall (getpid / successful or rejected write /
    # -ENOSYS); faults are the only dispatches without a syscall.
    require(r_dispatches == yields + exits + r_kills + resumes,
            "dispatch accounting identity mismatch")
    require(resumes == getpid + write_ok + write_efault + enosys,
            "resume accounting identity mismatch")
    require(syscalls == r_dispatches - faults,
            "syscall accounting identity mismatch")
    require(entries == r_dispatches, "entry count does not match dispatches")
    require(cr3_switches == r_dispatches + 1,
            "CR3 switch accounting identity mismatch")
    require(len(dispatches) == r_dispatches,
            "DISPATCH record count does not match RESULT dispatches")
    require(serial.count("[UPROC-") == 9 + r_dispatches,
            "wrong total [UPROC- record count")
    require(r_mappings == mappings,
            "RESULT mappings do not join the BASE baseline")
    require(r_guards == 0, "guard additions not removed to baseline")
    require(claimed == FRAMES and returned == FRAMES,
            "process frame accounting mismatch")
    require(r_pmm == pmm_allocated, "PMM baseline not restored")
    require(r_capacity == capacity, "result capacity mismatch")
    require(0 < entry_watermark < ENTRY_WATERMARK_LIMIT,
            "entry watermark out of range")
    require(smep_enabled == 0 and smap_enabled == 0,
            "SMEP/SMAP unexpectedly enabled")
    require(smep_enabled == smep_adv, "SMEP enable does not match advertisement")
    require(smap_enabled == smap_adv, "SMAP enable does not match advertisement")

    result_counters = {
        1: (p1_dispatches, p1_yields, p1_syscalls),
        2: (p2_dispatches, p2_yields, p2_syscalls),
        3: (p3_dispatches, p3_yields, p3_syscalls),
    }
    for pid, (d, y, s) in result_counters.items():
        expected = PROCESS_COUNTERS[pid]
        require((d, y, s) == (expected["dispatches"], expected["yields"],
                              expected["syscalls"]),
                f"pid {pid} RESULT counters mismatch")
    require(p1_exit_code == EXIT_CODE, "result exit code mismatch")
    require(p1_counter == 4, "p1 counter mismatch")
    require(p1_error_mask == 63, "p1 error mask mismatch")
    require(p2_counter == 10 and p2_faults == 1, "p2 counter/fault mismatch")
    require(p3_counter == 12 and p3_faults == 1, "p3 counter/fault mismatch")
    require(yields == p1_yields + p2_yields + p3_yields,
            "yield total does not join per-process yields")
    require(syscalls == p1_syscalls + p2_syscalls + p3_syscalls,
            "syscall total does not join per-process syscalls")
    require(r_dispatches == p1_dispatches + p2_dispatches + p3_dispatches,
            "dispatch total does not join per-process dispatches")

    expected_pids = expected_dispatch_pids()
    require(r_dispatches == len(expected_pids), "dispatch total mismatch")
    per_pid = {1: 0, 2: 0, 3: 0}
    last_dispatch = {}
    for total, (dispatch, expected_pid) in enumerate(
            zip(dispatches, expected_pids), start=1):
        pid = int(dispatch.group(1))
        require(pid == expected_pid, "dispatch pid rotation mismatch")
        require(int(dispatch.group(2), 16) == roots[pid],
                "dispatch root does not match the LOAD root")
        per_pid[pid] += 1
        require(int(dispatch.group(3)) == per_pid[pid],
                "per-process dispatch count mismatch")
        require(int(dispatch.group(4)) == total,
                "total_dispatches sequence mismatch")
        last_dispatch[pid] = dispatch
    require(per_pid == {pid: c["dispatches"]
                       for pid, c in PROCESS_COUNTERS.items()},
            "per-process dispatch totals mismatch")

    require(int(write.group(1)) == len(WRITE_TEXT), "write length mismatch")
    require(int(write.group(2), 16) == WRITE_CHECKSUM,
            "write checksum does not recompute")

    exit_code, e_dispatches, e_syscalls, e_yields = (
        int(v) for v in exit_.groups())
    require(exit_code == EXIT_CODE, "exit code mismatch")
    require((e_dispatches, e_syscalls, e_yields)
            == (p1_dispatches, p1_syscalls, p1_yields),
            "EXIT counters do not join RESULT p1 counters")

    # Script order: B reads the A-only VA (present-but-supervisor in
    # B's root, error 5), then C writes its code page (W^X, error 7).
    expected_kills = ((2, 5, A_ONLY_VA), (3, 7, CODE_VA))
    for kill, (pid, error, cr2) in zip(kills, expected_kills):
        require(int(kill.group(1)) == pid, "kill pid out of script order")
        require(int(kill.group(2)) == error, "kill error mismatch")
        require(int(kill.group(3), 16) == cr2, "kill CR2 mismatch")
        rip = int(kill.group(4), 16)
        require(CODE_VA <= rip < CODE_VA + 0x1000,
                "kill RIP outside the blob code page")
        expected = PROCESS_COUNTERS[pid]
        require((int(kill.group(5)), int(kill.group(6)), int(kill.group(7)))
                == (expected["dispatches"], expected["syscalls"],
                    expected["yields"]),
                f"pid {pid} KILL counters mismatch")

    require(base.start() < loads[0].start() < loads[1].start()
            < loads[2].start() < dispatches[0].start(),
            "BASE/LOAD/DISPATCH records out of order")
    require(dispatches[0].start() < write.start() < exit_.start()
            < kills[0].start() < kills[1].start() < result.start()
            < retained_rec.start(),
            "WRITE/EXIT/KILL/RESULT/retained records out of order")
    require(dispatches[-1].start() < result.start(),
            "dispatch after RESULT")
    require(last_dispatch[1].start() < exit_.start(),
            "EXIT before pid 1's final dispatch")
    require(last_dispatch[2].start() < kills[0].start(),
            "pid 2 KILL before its final dispatch")
    require(last_dispatch[3].start() < kills[1].start(),
            "pid 3 KILL before its final dispatch")

    rcap, rused, retained, rreturned = (int(v) for v in retained_rec.groups())
    require(rcap == capacity and rused == used, "retained geometry mismatch")
    require(retained == used and retained + rreturned == capacity,
            "live candidate frames not exactly retained")
    return {
        "capacity": capacity,
        "used": used,
        "mappings": mappings,
        "roots": roots,
        "dispatches": r_dispatches,
        "yields": yields,
        "syscalls": syscalls,
        "resumes": resumes,
        "exit_code": exit_code,
        "checksum": WRITE_CHECKSUM,
    }


def replay(directory, require_user_process):
    directory = Path(directory)
    profile_log = directory / f"{PROFILE}-serial.log"
    for path in sorted(directory.glob("qemu-*-serial.log")):
        data = path.read_text(encoding="utf-8", errors="replace")
        if path.name != profile_log.name:
            require("[UPROC-" not in data,
                    f"user-process records outside probe in {path.name}")
            require("[UMODE-" not in data
                    or path.name == "qemu-user-mode-serial.log",
                    f"user-mode records outside probe in {path.name}")
            require("[UPRE-" not in data
                    or path.name == "qemu-user-preempt-serial.log",
                    f"user-preempt records outside probe in {path.name}")
            require("[USCHED-" not in data
                    or path.name == "qemu-unified-sched-serial.log",
                    f"unified-sched records outside probe in {path.name}")
    if require_user_process or profile_log.exists():
        require(profile_log.exists(), "user-process serial log missing")
        evidence = check_user_process(
            profile_log.read_text(encoding="utf-8", errors="replace"))
        print(
            "user-process replay OK: capacity={capacity} used={used} "
            "mappings={mappings} dispatches={dispatches} yields={yields} "
            "syscalls={syscalls} resumes={resumes} "
            "exit_code={exit_code} checksum=0x{checksum:016x}".format(**evidence)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-user-process", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_user_process)
    except CheckError as error:
        print(f"user-process check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
