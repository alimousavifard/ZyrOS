#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Tests for the CR3-01 sustained candidate-root replay checker."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_cr3_sustained import CheckError, check_sustained

GOOD = """\
[CR3S-BASE] blocker_mask=524288 blockers=21 candidate_capacity=512 candidate_used=10 mappings=1509 pmm_allocated=512 zone_frames=32 guard_unmapped=1 smep_advertised=0 smap_advertised=0 production_no_go=1
[CR3S-LOAD] candidate_active=1 if=0 smep_enabled=0 smap_enabled=0 serial_under_candidate=1
[CR3S-UNDER] heap_allocations=64 heap_frees=64 heap_live=0 double_free_rejected=1 buddy_pairs=8 buddy_free=32 hhdm_readback=1
[CR3S-FAULT] vector=14 error=0 cr2=0x00007ffffffff000 candidate_active=1 authorized=1 status=resume
[CR3S-RESULT] switches_to_candidate=1 switches_back=1 heap_allocations=64 heap_frees=64 buddy_claims=8 buddy_returns=8 guard_faults=1 fault_error=0 old_root_restored=1 pmm_allocated=512 candidate_capacity=512 reclaim_pending=1 production_no_go=1 retained=0
[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=10 retained=10 returned=502 root_active_production=1 root_was_active_sustained=1 returned_after_switch_back=1
"""


class Cr3SustainedCheckTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_sustained(GOOD)
        self.assertEqual(evidence["capacity"], 512)
        self.assertEqual(evidence["heap_allocations"], 64)

    def test_blocker_mask_must_be_exact(self):
        for mask in ("0", "524289", "262144"):
            with self.assertRaises(CheckError):
                check_sustained(GOOD.replace("blocker_mask=524288",
                                             f"blocker_mask={mask}"))

    def test_smep_enable_must_match_advertisement(self):
        with self.assertRaises(CheckError):
            check_sustained(GOOD.replace("smep_enabled=0", "smep_enabled=1"))

    def test_heap_accounting_exact(self):
        with self.assertRaises(CheckError):
            check_sustained(GOOD.replace("heap_allocations=64 heap_frees=64 heap_live",
                                         "heap_allocations=63 heap_frees=64 heap_live"))

    def test_guard_cr2_exact(self):
        with self.assertRaises(CheckError):
            check_sustained(GOOD.replace("cr2=0x00007ffffffff000",
                                         "cr2=0x00007ffffffff001"))

    def test_retained_must_equal_used(self):
        with self.assertRaises(CheckError):
            check_sustained(GOOD.replace("returned=502", "returned=501"))

    def test_failure_record_rejected(self):
        with self.assertRaises(CheckError):
            check_sustained(GOOD + "[CR3S-FAIL] class=zone detail=1 retained=1\n")

    def test_duplicate_record_rejected(self):
        with self.assertRaises(CheckError):
            check_sustained(GOOD + GOOD.splitlines()[0] + "\n")

    def test_record_order_enforced(self):
        lines = GOOD.splitlines()
        lines[1], lines[2] = lines[2], lines[1]
        with self.assertRaises(CheckError):
            check_sustained("\n".join(lines) + "\n")

    def test_pmm_baseline_restored(self):
        with self.assertRaises(CheckError):
            check_sustained(GOOD.replace("old_root_restored=1 pmm_allocated=512",
                                         "old_root_restored=1 pmm_allocated=511"))


if __name__ == "__main__":
    unittest.main()
