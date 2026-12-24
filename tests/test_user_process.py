#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the UM-02a user-process replay checker."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_user_process import CheckError, check_user_process, fnv1a64

ROOTS = {1: 0x100000, 2: 0x200000, 3: 0x300000}
# Cyclic rotation; A exits on its 11th dispatch (total 31), B is
# killed on its 12th (total 34), C on its 14th (total 37).
DISPATCH_TARGETS = {1: 11, 2: 12, 3: 14}


def good_lines():
    lines = [
        "[UPROC-BASE] blocker_mask=524288 blockers=21 levels=4 "
        "candidate_capacity=512 candidate_used=10 mappings=1520 guards=0 "
        "user_leaves=0 pmm_allocated=512 smep_advertised=0 "
        "smap_advertised=0 production_no_go=1",
        f"[UPROC-LOAD] pid=1 root=0x{ROOTS[1]:016x} user_leaves=7 guard=1 "
        "frames=7 kernel_half_equal=1 probe_supervisor=0",
        f"[UPROC-LOAD] pid=2 root=0x{ROOTS[2]:016x} user_leaves=6 guard=1 "
        "frames=10 kernel_half_equal=1 probe_supervisor=1",
        f"[UPROC-LOAD] pid=3 root=0x{ROOTS[3]:016x} user_leaves=6 guard=1 "
        "frames=10 kernel_half_equal=1 probe_supervisor=1",
    ]
    remaining = dict(DISPATCH_TARGETS)
    per_pid = {1: 0, 2: 0, 3: 0}
    total = 0
    while any(remaining.values()):
        for pid in (1, 2, 3):
            if not remaining[pid]:
                continue
            remaining[pid] -= 1
            per_pid[pid] += 1
            total += 1
            lines.append(
                f"[UPROC-DISPATCH] pid={pid} root=0x{ROOTS[pid]:016x} "
                f"dispatches={per_pid[pid]} total_dispatches={total}")
            if total == 28:  # A's valid write, resumed before its exit
                lines.append(
                    "[UPROC-WRITE] pid=1 len=14 "
                    "checksum=0x9517114783a2833e")
            if total == 31:
                lines.append(
                    "[UPROC-EXIT] pid=1 code=42 dispatches=11 syscalls=11 "
                    "yields=4")
            if total == 34:
                lines.append(
                    "[UPROC-KILL] pid=2 vector=14 error=5 "
                    "cr2=0x0000000000408000 rip=0x0000000000400067 "
                    "dispatches=12 syscalls=11 yields=10 resumed=0")
            if total == 37:
                lines.append(
                    "[UPROC-KILL] pid=3 vector=14 error=7 "
                    "cr2=0x0000000000400000 rip=0x0000000000400080 "
                    "dispatches=14 syscalls=13 yields=12 resumed=0")
    lines.append(
        "[UPROC-RESULT] processes=3 entries=37 dispatches=37 syscalls=35 "
        "yields=26 exits=1 kills=2 faults=2 resumes=8 getpid=3 write_ok=1 "
        "write_efault=3 write_einval=0 enosys=1 cr3_switches=38 "
        "frames_claimed=27 frames_returned=27 kernel_half_equal=1 "
        "mappings=1520 guards=0 user_leaves=0 pmm_allocated=512 "
        "candidate_capacity=512 entry_watermark=1040 smep_enabled=0 "
        "smap_enabled=0 p1_state=exited p1_exit_code=42 p1_dispatches=11 "
        "p1_yields=4 p1_syscalls=11 p1_counter=4 p1_error_mask=63 "
        "p2_state=killed p2_dispatches=12 p2_yields=10 p2_syscalls=11 "
        "p2_counter=10 p2_faults=1 p3_state=killed p3_dispatches=14 "
        "p3_yields=12 p3_syscalls=13 p3_counter=12 p3_faults=1 "
        "old_root_restored=1 descriptors_removed=1 rsp0_restored=1 "
        "gate_removed=1 reclaim_pending=1 production_no_go=1 retained=0")
    lines.append(
        "[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=10 retained=10 "
        "returned=502 root_active_production=1 root_was_active_process=1 "
        "returned_after_switch_back=1 additions_removed=1")
    return lines


GOOD = "\n".join(good_lines()) + "\n"


def without(prefix, occurrence=1):
    lines = good_lines()
    seen = 0
    for index, line in enumerate(lines):
        if line.startswith(prefix):
            seen += 1
            if seen == occurrence:
                del lines[index]
                break
    return "\n".join(lines) + "\n"


class UserProcessCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_user_process(GOOD)
        self.assertEqual(evidence["capacity"], 512)
        self.assertEqual(evidence["mappings"], 1520)
        self.assertEqual(evidence["dispatches"], 37)
        self.assertEqual(evidence["yields"], 26)
        self.assertEqual(evidence["syscalls"], 35)
        self.assertEqual(evidence["resumes"], 8)
        self.assertEqual(evidence["exit_code"], 42)
        self.assertEqual(GOOD.count("[UPROC-"), 9 + 37)

    def test_write_checksum_recomputes(self):
        self.assertEqual(fnv1a64(b"ZYROS-UPROC-A\n"), 0x9517114783A2833E)
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace("checksum=0x9517114783a2833e",
                                            "checksum=0x9517114783a2833f"))

    def test_blocker_mask_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace("blocker_mask=524288",
                                            "blocker_mask=0"))

    def test_mappings_joined_not_hardcoded(self):
        # A different baseline passes when BASE and RESULT agree...
        evidence = check_user_process(GOOD.replace("mappings=1520",
                                                   "mappings=1600"))
        self.assertEqual(evidence["mappings"], 1600)
        # ...but a leftover mapping in RESULT alone is rejected.
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace(
                "kernel_half_equal=1 mappings=1520",
                "kernel_half_equal=1 mappings=1521"))

    def test_load_mutations_rejected(self):
        for old, new in (
                ("pid=1 root=0x0000000000100000 user_leaves=7",
                 "pid=1 root=0x0000000000100000 user_leaves=6"),
                ("pid=2 root=0x0000000000200000 user_leaves=6 guard=1 frames=10",
                 "pid=2 root=0x0000000000200000 user_leaves=6 guard=1 frames=9"),
                # B/C probe leaf is present-but-supervisor; A has none.
                ("frames=10 kernel_half_equal=1 probe_supervisor=1",
                 "frames=10 kernel_half_equal=1 probe_supervisor=0"),
                ("frames=7 kernel_half_equal=1 probe_supervisor=0",
                 "frames=7 kernel_half_equal=1 probe_supervisor=1"),
                # Shared root across processes.
                ("pid=2 root=0x0000000000200000",
                 "pid=2 root=0x0000000000100000")):
            with self.assertRaises(CheckError):
                check_user_process(GOOD.replace(old, new, 1))
        # LOAD pid order 1, 2, 3.
        lines = good_lines()
        lines[2], lines[3] = lines[3], lines[2]
        with self.assertRaises(CheckError):
            check_user_process("\n".join(lines) + "\n")
        with self.assertRaises(CheckError):
            check_user_process(without("[UPROC-LOAD]", occurrence=3))

    def test_dispatch_mutations_rejected(self):
        for old, new in (
                ("entries=37 dispatches=37", "entries=37 dispatches=36"),
                ("total_dispatches=37", "total_dispatches=38"),
                ("pid=3 root=0x0000000000300000 dispatches=14",
                 "pid=3 root=0x0000000000300000 dispatches=13"),
                # Dispatch under a root other than the LOAD root.
                ("[UPROC-DISPATCH] pid=2 root=0x0000000000200000 dispatches=1",
                 "[UPROC-DISPATCH] pid=2 root=0x0000000000300000 dispatches=1"),
                # Rotation break: second dispatch must be pid 2.
                ("[UPROC-DISPATCH] pid=2 root=0x0000000000200000 dispatches=1",
                 "[UPROC-DISPATCH] pid=3 root=0x0000000000300000 dispatches=1")):
            with self.assertRaises(CheckError):
                check_user_process(GOOD.replace(old, new, 1))
        with self.assertRaises(CheckError):
            check_user_process(without("[UPROC-DISPATCH]", occurrence=5))

    def test_accounting_identity_mutations_rejected(self):
        for old, new in (
                ("yields=26", "yields=25"),
                ("resumes=8", "resumes=7"),
                ("syscalls=35", "syscalls=36"),
                ("entries=37", "entries=36"),
                ("cr3_switches=38", "cr3_switches=37")):
            with self.assertRaises(CheckError):
                check_user_process(GOOD.replace(old, new, 1))

    def test_process_counter_mutations_rejected(self):
        for old, new in (
                ("p1_dispatches=11", "p1_dispatches=10"),
                ("p1_yields=4", "p1_yields=5"),
                ("p1_counter=4", "p1_counter=3"),
                ("p1_error_mask=63", "p1_error_mask=62"),
                ("p2_yields=10", "p2_yields=11"),
                ("p2_counter=10", "p2_counter=9"),
                ("p3_dispatches=14", "p3_dispatches=13"),
                ("p3_yields=12", "p3_yields=11"),
                ("p3_syscalls=13", "p3_syscalls=12")):
            with self.assertRaises(CheckError):
                check_user_process(GOOD.replace(old, new, 1))

    def test_exit_mutations_rejected(self):
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace("code=42", "code=41"))
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace("p1_exit_code=42",
                                            "p1_exit_code=41"))
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace(
                "[UPROC-EXIT] pid=1 code=42 dispatches=11 syscalls=11 yields=4",
                "[UPROC-EXIT] pid=1 code=42 dispatches=11 syscalls=11 yields=5"))

    def test_error_return_count_mutations_rejected(self):
        for old, new in (("write_efault=3", "write_efault=2"),
                         ("write_einval=0", "write_einval=1"),
                         ("enosys=1", "enosys=0"),
                         ("getpid=3", "getpid=2"),
                         ("faults=2", "faults=1")):
            with self.assertRaises(CheckError):
                check_user_process(GOOD.replace(old, new, 1))

    def test_kill_mutations_rejected(self):
        for old, new in (
                ("error=5", "error=4"),
                ("cr2=0x0000000000408000", "cr2=0x0000000000409000"),
                ("error=7", "error=5"),
                ("dispatches=12 syscalls=11 yields=10",
                 "dispatches=12 syscalls=11 yields=9"),
                ("dispatches=14 syscalls=13 yields=12",
                 "dispatches=14 syscalls=13 yields=11")):
            with self.assertRaises(CheckError):
                check_user_process(GOOD.replace(old, new, 1))
        with self.assertRaises(CheckError):
            check_user_process(without("[UPROC-KILL]", occurrence=1))
        # Kill order: pid 2 before pid 3.
        lines = good_lines()
        kills = [i for i, line in enumerate(lines)
                 if line.startswith("[UPROC-KILL]")]
        lines[kills[0]], lines[kills[1]] = lines[kills[1]], lines[kills[0]]
        with self.assertRaises(CheckError):
            check_user_process("\n".join(lines) + "\n")

    def test_frame_accounting_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace("frames_returned=27",
                                            "frames_returned=26"))
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace("frames_claimed=27",
                                            "frames_claimed=26"))

    def test_entry_watermark_range(self):
        for bad in ("entry_watermark=0", "entry_watermark=16384"):
            with self.assertRaises(CheckError):
                check_user_process(GOOD.replace("entry_watermark=1040", bad))
        check_user_process(GOOD.replace("entry_watermark=1040",
                                        "entry_watermark=16383"))

    def test_fail_record_rejected(self):
        with self.assertRaises(CheckError):
            check_user_process(GOOD + "[UPROC-FAIL] class=auth detail=0 retained=1\n")

    def test_duplicate_record_rejected(self):
        write = next(line for line in good_lines()
                     if line.startswith("[UPROC-WRITE]"))
        with self.assertRaises(CheckError):
            check_user_process(GOOD + write + "\n")

    def test_contamination_rejected(self):
        with self.assertRaises(CheckError):
            check_user_process(GOOD + "[UMODE-RESULT] entries=2\n")
        with self.assertRaises(CheckError):
            check_user_process(GOOD + "[CR3G-RESULT] ticks=1\n")
        with self.assertRaises(CheckError):
            check_user_process(GOOD + "[SCHEDPOL-RESULT] ticks=1\n")

    def test_retained_join_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_process(GOOD.replace("root_was_active_process=1",
                                            "root_was_active_user=1"))


if __name__ == "__main__":
    unittest.main()
