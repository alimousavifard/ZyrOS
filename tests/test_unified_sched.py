#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the NV-01a unified-sched replay checker."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_unified_sched import CheckError, check_unified_sched, replay

GOOD = """\
[ACPI-FADT] available=1 physical=0x000000000ffe2106 revision=3 length=244 pm_timer_width=24 pm_timer_available=1 hw_reduced=0 checksum=valid
[APIC-LIVE-PUBLISHED] parent_level=4 parent_index=508 entry=0x0000000000100003 publications=1 retries=0 pre_invlpg=4
[USCHED-BASE] blocker_mask=524288 blockers=21 levels=4 workers=2 users=2 quantum=4 tick_cap=1024 candidate_capacity=512 candidate_used=10 mappings=1500 guards=0 user_leaves=0 pmm_allocated=530 smep_advertised=0 smap_advertised=0 production_no_go=1
[USCHED-LOAD] id=1 kind=kernel_worker stack=0xfffffe0200001000 guard=1 frames=4 heap_blocks=8
[USCHED-LOAD] id=2 kind=kernel_worker stack=0xfffffe0200006000 guard=1 frames=4 heap_blocks=8
[USCHED-LOAD] id=3 kind=user_process pid=1 root=0x0000000000200000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1
[USCHED-LOAD] id=4 kind=user_process pid=2 root=0x0000000000300000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1
[APIC-LIVE-CAL-SAMPLE] index=0 before=7379104 count=2147381154 after=7379249 polls=0
[APIC-LIVE-CAL-SAMPLE] index=1 before=7393569 count=2143351887 after=7393645 polls=11105
[APIC-LIVE-CAL-SAMPLE] index=2 before=7407965 count=2139349380 after=7407972 polls=11439
[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 reference_hz=3579545 min_hz=994664700 max_hz=1000569698 writes=2 stopped=1 restored=1 hardware_eoi=0
[USCHED-RESULT] masked=0 periodic=1 vector=64 ticks=120 hardware_eoi=120 spurious=0 isr_evidence=120 need_resched=0 workers=2 users=2 quantum=4 dispatches=44 switches=88 preemptions=20 deferred_preemptions=0 preempt1=5 preempt2=5 preempt3=5 preempt4=5 preempt_min=5 yields=12 sleeps=6 wakes=6 sleep_requested=376 sleep_observed=400 sleep_slack_max=8 exits=4 exit_code1=42 exit_code2=7 syscalls=10 resumes=2 getpid=2 kernel_worker_ticks=50 user_quantum_ticks=35 user_preempt_ticks=10 idle_ticks=25 dispatcher_ticks=0 irq_ticks=0 idle_entries=2 idle_dispatches=2 first_runs=4 queue_max_len=4 queue_final_len=0 t00=10 t01=8 t02=6 t10=7 t11=5 t12=4 t20=2 t21=1 t22=1 cr3_loads=28 idle_cr3_loads=2 cr3_setup_loads=2 cr3_total_loads=32 worker_heap_allocs=16 worker_heap_frees=16 heap_allocs=16 heap_frees=16 heap_live_blocks=0 heap_live_bytes=0 lock_acquisitions=32 lock_releases=32 lock_max_depth=1 lock_final_depth=0 buddy_free_before=32 buddy_free_after=32 buddy_alloc_after=0 frames_claimed=20 frames_returned=20 blocker_mask=524288 candidate_capacity=512 mappings_before=1500 mappings_after=1509 mappings_final=1500 guards_before=0 guards_after=3 guards_final=0 used_before=10 used_after=12 used_final=10 apic_aliases=2 smep_advertised=0 smap_advertised=0 smep_enabled=0 smap_enabled=0 additions_removed=1 switch_back_verified=1 entry_watermark=640 worker_watermark_max=1040 worker_headroom_min=15344 work_total=12000000 results_sum=12896901888 closure_latched=0 irr_pending=0 initial=994791 load_before=100000 load_after=100002 elapsed_min_pm=430000 elapsed_max_pm=430200 pred_min_pm=3558 pred_max_pm=3580 masked_lvt=0 svr_writes=0 kernel_cr3=0x0000000000100000 user_root1=0x0000000000200000 user_root2=0x0000000000300000 old_cr3=0x000000000ff7d000 apic_phys=0x00000000fee00000 isr_active=0 if=0 gates_restored=1 production_no_go=1 count_writes=4 lvtt_writes=3 stopped=1 restored=1 retained=0
[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=10 retained=10 returned=502 root_active_production=1 root_was_active_unified=1 returned_after_switch_back=1 additions_removed=1
"""


class UnifiedSchedCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_unified_sched(GOOD)
        self.assertEqual(evidence["ticks"], 120)
        self.assertEqual(evidence["dispatches"], 44)
        self.assertEqual(evidence["switches"], 88)
        self.assertEqual(evidence["preempt_min"], 5)
        self.assertEqual(GOOD.count("[USCHED-"), 6)

    def test_tick_classification_exactly_once(self):
        for old, new in (("kernel_worker_ticks=50", "kernel_worker_ticks=49"),
                         ("user_quantum_ticks=35", "user_quantum_ticks=36"),
                         ("user_preempt_ticks=10", "user_preempt_ticks=9"),
                         ("idle_ticks=25", "idle_ticks=24"),
                         ("dispatcher_ticks=0", "dispatcher_ticks=1"),
                         ("irq_ticks=0", "irq_ticks=1"),
                         ("hardware_eoi=120", "hardware_eoi=119"),
                         ("spurious=0", "spurious=1")):
            with self.assertRaises(CheckError, msg=old):
                check_unified_sched(GOOD.replace(old, new))

    def test_preemption_floor_and_identity(self):
        mutated = (GOOD.replace("preempt1=5", "preempt1=3")
                   .replace("preempt2=5", "preempt2=7")
                   .replace("preempt_min=5", "preempt_min=3"))
        with self.assertRaises(CheckError):
            check_unified_sched(mutated)
        with self.assertRaises(CheckError):
            check_unified_sched(GOOD.replace("preempt_min=5",
                                             "preempt_min=4"))

    def test_dispatch_switch_and_cr3_identities(self):
        for old, new in (("dispatches=44", "dispatches=43"),
                         ("switches=88", "switches=87"),
                         ("t00=10", "t00=11"),
                         ("t11=5", "t11=4"),
                         ("cr3_loads=28", "cr3_loads=27"),
                         ("idle_cr3_loads=2", "idle_cr3_loads=3"),
                         ("cr3_setup_loads=2", "cr3_setup_loads=1"),
                         ("cr3_total_loads=32", "cr3_total_loads=31"),
                         ("yields=12", "yields=11"),
                         ("resumes=2", "resumes=1"),
                         ("syscalls=10", "syscalls=9")):
            with self.assertRaises(CheckError, msg=old):
                check_unified_sched(GOOD.replace(old, new))

    def test_sleep_idle_exit_accounting(self):
        for old, new in (("sleeps=6", "sleeps=5"),
                         ("wakes=6", "wakes=5"),
                         ("sleep_requested=376", "sleep_requested=375"),
                         ("sleep_observed=400", "sleep_observed=375"),
                         ("idle_entries=2", "idle_entries=0"),
                         ("idle_dispatches=2", "idle_dispatches=3"),
                         ("exits=4", "exits=3"),
                         ("exit_code1=42", "exit_code1=41"),
                         ("exit_code2=7", "exit_code2=8"),
                         ("getpid=2", "getpid=1")):
            with self.assertRaises(CheckError, msg=old):
                check_unified_sched(GOOD.replace(old, new))

    def test_heap_lock_buddy_frames_restored(self):
        for old, new in (("heap_allocs=16", "heap_allocs=15"),
                         ("heap_live_blocks=0", "heap_live_blocks=1"),
                         ("lock_acquisitions=32", "lock_acquisitions=31"),
                         ("lock_max_depth=1", "lock_max_depth=2"),
                         ("buddy_free_after=32", "buddy_free_after=31"),
                         ("buddy_alloc_after=0", "buddy_alloc_after=1"),
                         ("frames_claimed=20", "frames_claimed=19"),
                         ("frames_returned=20", "frames_returned=19"),
                         ("mappings_after=1509", "mappings_after=1508"),
                         ("mappings_final=1500", "mappings_final=1501"),
                         ("guards_after=3", "guards_after=2"),
                         ("guards_final=0", "guards_final=1"),
                         ("used_final=10", "used_final=11"),
                         ("work_total=12000000", "work_total=11999999")):
            with self.assertRaises(CheckError, msg=old):
                check_unified_sched(GOOD.replace(old, new))

    def test_load_and_retained_join(self):
        with self.assertRaises(CheckError):
            check_unified_sched(GOOD.replace(
                "stack=0xfffffe0200001000", "stack=0xfffffe0200002000"))
        with self.assertRaises(CheckError):
            check_unified_sched(GOOD.replace(
                "user_root1=0x0000000000200000",
                "user_root1=0x0000000000400000"))
        with self.assertRaises(CheckError):
            check_unified_sched(GOOD.replace("returned=502",
                                             "returned=501"))
        with self.assertRaises(CheckError):
            check_unified_sched(GOOD.replace("root_was_active_unified=1",
                                             "root_was_active_preempt=1"))

    def test_contamination_and_failure_rejected(self):
        for foreign in ("[RT-RESULT]", "[SCHEDPOL-RESULT]",
                        "[UPRE-RESULT]"):
            with self.assertRaises(CheckError, msg=foreign):
                check_unified_sched(GOOD + foreign + "\n")
        with self.assertRaises(CheckError):
            check_unified_sched(
                GOOD + "[USCHED-FAIL] class=accounting detail=1 retained=1\n")

    def test_replay_capacity_skip_isolation(self):
        # CI full log set: capacity-fallback profiles carry
        # exactly one [RT-SKIP] (ADR-084); replay must accept
        # that and still reject other runtime contamination.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "qemu-unified-sched-serial.log").write_text(GOOD)
            (root / "qemu-normal-serial.log").write_text(
                "[RT-RESULT] terminal=clean\n")
            capacity = root / "qemu-buddy-capacity-bitmap-serial.log"
            capacity.write_text(
                "[RT-SKIP] class=buddy-capacity retained=1\n")
            replay(root, True)
            capacity.write_text("[RT-RESULT] terminal=clean\n")
            with self.assertRaises(CheckError):
                replay(root, True)
            capacity.write_text(
                "[RT-SKIP] class=buddy-capacity retained=1\n"
                "[RT-SKIP] class=buddy-capacity retained=1\n")
            with self.assertRaises(CheckError):
                replay(root, True)

    def test_timing_early_bound_only(self):
        with self.assertRaises(CheckError):
            check_unified_sched(GOOD.replace("elapsed_max_pm=430200",
                                             "elapsed_max_pm=400000"))
        # Late elapsed is accepted: host stalls coalesce periods.
        check_unified_sched(GOOD.replace("elapsed_min_pm=430000",
                                         "elapsed_min_pm=600000")
                            .replace("elapsed_max_pm=430200",
                                     "elapsed_max_pm=600200"))


if __name__ == "__main__":
    unittest.main()
