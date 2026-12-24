#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the GATE-01 production CR3 gate replay checker."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_cr3_gate import CheckError, check_gate, replay

GOOD = """\
[ACTIVATION-READINESS] decision=NO-GO blockers=1 passed_checks=20 active_root=0x000000000ff7d000 candidate_root=0x0000000000012000 candidate_cr3_proposal=0x0000000000012000 paging_levels=4 pcid_enabled=0 pcid=0 invpcid_supported=0 pge=0 rollback_mechanism_verified=0
[GATE-PENDING] Pre-gate readiness is NO-GO with blocker 19 only; production rollback probe and activation run at the gate point.
[GATE-BASE] old_root=0x000000000ff7d000 candidate_root=0x0000000000012000 blocker_mask=524288 mappings=1530 capacity=512 used=9
[GATE-ROLLBACK] candidate_active=1 restored=1 old_cr3=0x000000000ff7d000 candidate_cr3=0x0000000000012000 rollback_verified=1
[GATE-GO] decision=GO blockers=0 passed_checks=21 blocker_mask=0
[GATE-ACTIVE] active_root=0x0000000000012000 active_cr3=0x0000000000012000 old_root_retained=1 interrupts_disabled=1
[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=9 retained=9 returned=503 root_active_production=1
[BUDDY-RETAINED-TABLES] retained=9 reserve_exact=1
"""

ROLLBACK = """\
[ACTIVATION-READINESS] decision=NO-GO blockers=1 passed_checks=20
[NO-GO] Normal boot keeps address-space activation disabled; the rollback probe is test-only and does not prove production switching safety.
[PMM-CR3-ROLLBACK-RETENTION] candidate_frames=512 retained=1 quiescence=deferred
"""

TERMINAL_APIC = """\
[GATE-PENDING] Pre-gate readiness is NO-GO with blocker 19 only; production rollback probe and activation run at the gate point.
[APIC-LIVE-VERIFIED] targets=2 guards=2 terminal=1
"""


class Cr3GateCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_gate(GOOD, require_buddy_retained=True)
        self.assertEqual(evidence["capacity"], 512)
        self.assertEqual(evidence["retained"], 9)
        self.assertEqual(evidence["returned"], 503)
        self.assertEqual(evidence["candidate_root"], "0x0000000000012000")

    def test_profile_suffix_accepted(self):
        suffixed = GOOD.replace(
            "root_active_production=1\n",
            "root_active_production=1 root_was_active_user=1 "
            "returned_after_switch_back=1 additions_removed=1\n")
        check_gate(suffixed)

    def test_pre_gate_mask_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_gate(GOOD.replace("blocker_mask=524288",
                                    "blocker_mask=524289"))
        with self.assertRaises(CheckError):
            check_gate(GOOD.replace("blocker_mask=524288", "blocker_mask=0"))

    def test_go_mutations_rejected(self):
        for old, new in (("passed_checks=21", "passed_checks=20"),
                         ("blockers=0", "blockers=1"),
                         ("decision=GO", "decision=NO-GO")):
            with self.subTest(old=old), self.assertRaises(CheckError):
                check_gate(GOOD.replace(old, new))

    def test_root_join_mutations_rejected(self):
        for old, new in (
                ("old_cr3=0x000000000ff7d000", "old_cr3=0x0000000000012000"),
                ("candidate_cr3=0x0000000000012000 rollback_verified=1",
                 "candidate_cr3=0x000000000ff7d000 rollback_verified=1"),
                ("active_root=0x0000000000012000",
                 "active_root=0x000000000ff7d000"),
                ("rollback_verified=1", "rollback_verified=0"),
                ("old_root_retained=1", "old_root_retained=0")):
            with self.subTest(old=old), self.assertRaises(CheckError):
                check_gate(GOOD.replace(old, new))

    def test_retained_accounting_mutations_rejected(self):
        for old, new in (("retained=9 returned=503", "retained=8 returned=504"),
                         ("retained=9 returned=503", "retained=9 returned=512"),
                         ("used=9 retained=9", "used=10 retained=9"),
                         ("root_active_production=1", "root_never_active=1"),
                         ("[BUDDY-RETAINED-TABLES] retained=9",
                          "[BUDDY-RETAINED-TABLES] retained=8")):
            with self.subTest(old=old), self.assertRaises(CheckError):
                check_gate(GOOD.replace(old, new),
                           require_buddy_retained=True)

    def test_missing_duplicate_and_forbidden_records_rejected(self):
        lines = GOOD.splitlines(keepends=True)
        for index in range(1, len(lines)):
            with self.subTest(missing=lines[index][:20]), \
                    self.assertRaises(CheckError):
                check_gate("".join(lines[:index] + lines[index + 1:]),
                           require_buddy_retained=True)
        with self.assertRaises(CheckError):
            check_gate(GOOD + lines[5])
        for forbidden in ("[GATE-FAIL] class=probe\n",
                          "[GATE-NO-GO] blockers=1\n",
                          "[NO-GO] activation disabled\n",
                          "[PMM-CRITICAL-TABLES-RECLAIMED] capacity=512 "
                          "used=9 zeroed=512 returned=512 root_never_active=1\n"):
            with self.subTest(forbidden=forbidden), \
                    self.assertRaises(CheckError):
                check_gate(GOOD + forbidden)

    def test_out_of_order_records_rejected(self):
        lines = GOOD.splitlines(keepends=True)
        lines[4], lines[5] = lines[5], lines[4]
        with self.assertRaises(CheckError):
            check_gate("".join(lines))


class Cr3GateReplayTests(unittest.TestCase):
    def write(self, directory, name, data):
        (Path(directory) / name).write_text(data, encoding="utf-8")

    def test_replay_directory_isolation(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.write(tmp, "qemu-normal-serial.log", GOOD)
            self.write(tmp, "qemu-cr3-rollback-serial.log", ROLLBACK)
            self.write(tmp, "qemu-apic-publication-serial.log",
                       TERMINAL_APIC)
            self.write(tmp, "qemu-user-mode-serial.log", GOOD.replace(
                "root_active_production=1\n",
                "root_active_production=1 root_was_active_user=1 "
                "returned_after_switch_back=1 additions_removed=1\n"))
            replay(tmp, require_gate=True)

    def test_replay_missing_logs_robust_unless_required(self):
        with tempfile.TemporaryDirectory() as tmp:
            replay(tmp, require_gate=False)
            with self.assertRaises(CheckError):
                replay(tmp, require_gate=True)
            self.write(tmp, "qemu-normal-serial.log", GOOD)
            replay(tmp, require_gate=False)
            with self.assertRaises(CheckError):
                replay(tmp, require_gate=True)

    def test_replay_rollback_contamination_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.write(tmp, "qemu-normal-serial.log", GOOD)
            self.write(tmp, "qemu-cr3-rollback-serial.log",
                       ROLLBACK + "[GATE-GO] decision=GO blockers=0 "
                                  "passed_checks=21 blocker_mask=0\n")
            with self.assertRaises(CheckError):
                replay(tmp, require_gate=True)

    def test_replay_absent_gate_outside_terminal_apic_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.write(tmp, "qemu-normal-serial.log", GOOD)
            self.write(tmp, "qemu-cr3-rollback-serial.log", ROLLBACK)
            self.write(tmp, "qemu-kernel-heap-serial.log", TERMINAL_APIC)
            with self.assertRaises(CheckError):
                replay(tmp, require_gate=True)

    def test_replay_partial_gate_in_terminal_apic_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.write(tmp, "qemu-normal-serial.log", GOOD)
            self.write(tmp, "qemu-cr3-rollback-serial.log", ROLLBACK)
            self.write(tmp, "qemu-apic-publication-serial.log",
                       TERMINAL_APIC + "[GATE-GO] decision=GO blockers=0 "
                                       "passed_checks=21 blocker_mask=0\n")
            with self.assertRaises(CheckError):
                replay(tmp, require_gate=True)


if __name__ == "__main__":
    unittest.main()
