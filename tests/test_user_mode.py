#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the UM-01 user-mode replay checker."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_user_mode import CheckError, check_user_mode

GOOD = """\
[UMODE-BASE] blocker_mask=524288 blockers=21 candidate_capacity=512 candidate_used=10 mappings=1521 guards=0 user_leaves=0 pmm_allocated=512 smep_advertised=0 smap_advertised=0 production_no_go=1
[UMODE-LOAD] candidate_active=1 if=0 user_cs=0x000000000000005b user_ss=0x0000000000000063 mappings=1527 guards=1 user_leaves=6 smep_enabled=0 smap_enabled=0
[UMODE-EXIT] code=0 sum=500500 cs=0x000000000000005b ss=0x0000000000000063 user_rsp=0x0000000000407000 entries=1 exits=1
[UMODE-KILL] vector=14 error=5 cr2=0xffffffff80000000 rip=0x0000000000400067 cs=0x000000000000005b entries=2 kills=1 resumed=0
[UMODE-RESULT] entries=2 exits=1 kills=1 faults=1 sum=500500 mappings=1521 guards=0 user_leaves=0 frames_claimed=6 frames_returned=6 pmm_allocated=512 candidate_capacity=512 entry_watermark=272 old_root_restored=1 descriptors_removed=1 rsp0_restored=1 gate_removed=1 reclaim_pending=1 production_no_go=1 retained=0
[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=10 retained=10 returned=502 root_active_production=1 root_was_active_user=1 returned_after_switch_back=1 additions_removed=1
"""


class UserModeCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_user_mode(GOOD)
        self.assertEqual(evidence["capacity"], 512)
        self.assertEqual(evidence["sum"], 500500)
        self.assertEqual(evidence["user_cs"], 0x5B)

    def test_blocker_mask_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("blocker_mask=524288", "blocker_mask=0"))

    def test_user_leaf_delta_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("mappings=1527", "mappings=1526"))

    def test_selector_rpl_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("user_cs=0x000000000000005b",
                                         "user_cs=0x0000000000000058"))

    def test_sum_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("sum=500500", "sum=500501", 1))

    def test_kill_error_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("error=5", "error=4"))

    def test_kill_cr2_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("cr2=0xffffffff80000000",
                                         "cr2=0x0000000000401000"))

    def test_leftover_mapping_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("sum=500500 mappings=1521",
                                         "sum=500500 mappings=1522"))

    def test_frame_accounting_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("frames_returned=6",
                                         "frames_returned=5"))

    def test_fail_record_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD + "[UMODE-FAIL] class=auth detail=0 retained=1\n")

    def test_duplicate_record_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD + GOOD.splitlines()[2] + "\n")

    def test_contamination_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD + "[CR3G-RESULT] ticks=1\n")
        with self.assertRaises(CheckError):
            check_user_mode(GOOD + "[SCHEDPOL-RESULT] ticks=1\n")

    def test_retained_join_mutation_rejected(self):
        with self.assertRaises(CheckError):
            check_user_mode(GOOD.replace("root_was_active_user=1",
                                         "root_never_active=1"))


if __name__ == "__main__":
    unittest.main()
