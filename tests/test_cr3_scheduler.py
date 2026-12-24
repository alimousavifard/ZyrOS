#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Tests for the CR3-02 scheduler-under-candidate replay checker."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_cr3_scheduler import CheckError, check_scheduler

GOOD = """\
[ACPI-FADT] available=1 physical=0x000000000ffe2106 revision=3 length=244 pm_timer_width=24 pm_timer_available=1 hw_reduced=0 checksum=valid
[CR3G-BASE] blocker_mask=524288 blockers=21 workers=4 victim=5 capacity=8 quantum=4 candidate_capacity=512 mappings_before=1513 mappings_after=1534 guards_before=0 guards_after=6 used_before=10 used_after=15 apic_aliases=2 smep_advertised=0 smap_advertised=0 stack_window=0xfffffe0200000000 guard_pages=6 stack_pages=20 apic_pages=1 production_no_go=1
[CR3G-LOAD] candidate_active=1 if=0 lvtt=131136 armed_under_candidate=1 smep_enabled=0 smap_enabled=0 serial_under_candidate=1
[CR3G-KILL] victim=5 vector=14 error=0 cr2=0xfffffe0200014000 rip=0xffffffff800001d0 candidate_active=1 lock_depth=0 tick=16 kills=1 queue_len=4 resumed=0
[APIC-LIVE-CAL-SAMPLE] index=0 before=7379104 count=2147381154 after=7379249 polls=0
[APIC-LIVE-CAL-SAMPLE] index=1 before=7393569 count=2143351887 after=7393645 polls=11105
[APIC-LIVE-CAL-SAMPLE] index=2 before=7407965 count=2139349380 after=7407972 polls=11439
[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 reference_hz=3579545 min_hz=994664700 max_hz=1000569698 writes=2 stopped=1 restored=1 hardware_eoi=0
[CR3G-RESULT] masked=0 periodic=1 vector=64 ticks=240 hardware_eoi=240 spurious=0 isr_evidence=240 need_resched=0 switches=105 preemptions=50 deferred_preemptions=0 quantum_ticks=158 solo_ticks=0 idle_ticks=32 stop_ticks=0 yields=32 yield_to_boot=0 sleep_switches=8 sleep_to_boot=5 exits=4 boot_dispatches=2 idle_dispatches=8 idle_entries=32 first_runs=5 work_total=24000000 preempt_min=12 preempt_max=13 preempt1=13 preempt2=12 preempt3=13 preempt4=12 runs1=24 runs2=23 runs3=24 runs4=23 run_sum=94 yield_sum=32 sleep_sum=8 wake_sum=8 wake_sequence=12132434 sleep_min_slack=0 sleep_max_slack=0 queue_max_len=4 queue_final_len=0 lock_acquisitions=144 lock_releases=144 lock_max_depth=1 lock_final_depth=0 worker_heap_allocs=64 worker_heap_frees=64 results_sum=42973672960 capacity_rejected=1 misuse_rejected=1 heap_allocs=72 heap_frees=72 heap_live=0 buddy_free_after=32 max_watermark=856 min_headroom=15528 closure_latched=0 irr_pending=0 isr_active=0 if=0 gates_restored=1 initial=994791 elapsed_min_pm=880232 elapsed_max_pm=880448 pred_min_pm=3558 pred_max_pm=3580 masked_lvt=0 svr_writes=0 kills=1 victim_preemptions=0 victim_runs=1 victim_watermark=344 victim_headroom=16040 blocker_mask=524288 candidate_capacity=512 mappings_before=1513 mappings_after=1534 mappings_final=1513 guards_before=0 guards_after=6 guards_final=0 used_before=10 used_after=15 used_final=10 apic_aliases=2 kill_tick=16 smep_advertised=0 smap_advertised=0 smep_enabled=0 smap_enabled=0 additions_removed=1 switch_back_verified=1 kill_cr2=0xfffffe0200014000 candidate_cr3=0x0000000000012000 old_cr3=0x000000000ff7d000 apic_phys=0x00000000fee00000 production_no_go=1 count_writes=4 lvtt_writes=3 stopped=1 restored=1
[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=10 retained=10 returned=502 root_active_production=1 root_was_active_sched=1 returned_after_switch_back=1 additions_removed=1
"""


class Cr3SchedulerCheckTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_scheduler(GOOD)
        self.assertEqual(evidence["capacity"], 512)
        self.assertEqual(evidence["used_final"], 10)
        self.assertEqual(evidence["kill_tick"], 16)

    def test_blocker_mask_must_be_exact(self):
        for mask in ("0", "524289", "262144"):
            with self.assertRaises(CheckError):
                check_scheduler(GOOD.replace("blocker_mask=524288",
                                             f"blocker_mask={mask}", 1))

    def test_kill_cr2_exact(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD.replace("cr2=0xfffffe0200014000",
                                         "cr2=0xfffffe0200015000"))

    def test_mapping_additions_exact(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD.replace("mappings_after=1534",
                                         "mappings_after=1533", 1))

    def test_used_frames_restored(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD.replace("used_final=10", "used_final=11"))

    def test_switch_identity_includes_kill(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD.replace("switches=105", "switches=104"))

    def test_victim_runs_recompute(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD.replace("victim_runs=1", "victim_runs=2"))

    def test_retained_must_equal_used(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD.replace("returned=502", "returned=501"))

    def test_failure_record_rejected(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD + "[CR3G-FAIL] class=state detail=1 retained=1\n")

    def test_contamination_rejected(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD + "[SCHEDPOL-RESULT] ticks=1\n")
        with self.assertRaises(CheckError):
            check_scheduler(GOOD + "[CR3S-RESULT] switches_to_candidate=1\n")

    def test_duplicate_record_rejected(self):
        with self.assertRaises(CheckError):
            check_scheduler(GOOD + GOOD.splitlines()[1] + "\n")

    def test_record_order_enforced(self):
        lines = GOOD.splitlines()
        lines[1], lines[2] = lines[2], lines[1]
        with self.assertRaises(CheckError):
            check_scheduler("\n".join(lines) + "\n")


if __name__ == "__main__":
    unittest.main()
