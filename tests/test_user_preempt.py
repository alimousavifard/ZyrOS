#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the UM-02b user-preempt replay checker."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_user_preempt import CheckError, check_user_preempt, fnv1a64

GOOD = """\
[ACPI-FADT] available=1 physical=0x000000000ffe2106 revision=3 length=244 pm_timer_width=24 pm_timer_available=1 hw_reduced=0 checksum=valid
[APIC-LIVE-PUBLISHED] parent_level=4 parent_index=508 entry=0x0000000000100003 publications=1 retries=0 pre_invlpg=4
[UPRE-BASE] blocker_mask=524288 blockers=21 levels=4 candidate_capacity=512 candidate_used=10 mappings=1520 guards=0 user_leaves=0 pmm_allocated=530 smep_advertised=0 smap_advertised=0 production_no_go=1
[UPRE-LOAD] pid=1 root=0x0000000000100000 user_leaves=7 guard=1 frames=7 kernel_half_equal=1 probe_supervisor=0
[UPRE-LOAD] pid=2 root=0x0000000000200000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1 probe_supervisor=1
[UPRE-LOAD] pid=3 root=0x0000000000300000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1 probe_supervisor=1
[UPRE-KILL] pid=3 vector=14 error=7 cr2=0x0000000000400000 rip=0x0000000000400080 dispatches=7 syscalls=3 yields=1 resumed=0
[UPRE-WRITE] pid=1 len=14 checksum=0xf3cf34e54ab193a3
[UPRE-EXIT] pid=1 code=42 dispatches=10 syscalls=8 yields=1
[UPRE-KILL] pid=2 vector=14 error=5 cr2=0x0000000000408000 rip=0x0000000000400067 dispatches=9 syscalls=3 yields=1 resumed=0
[APIC-LIVE-CAL-SAMPLE] index=0 before=7379104 count=2147381154 after=7379249 polls=0
[APIC-LIVE-CAL-SAMPLE] index=1 before=7393569 count=2143351887 after=7393645 polls=11105
[APIC-LIVE-CAL-SAMPLE] index=2 before=7407965 count=2139349380 after=7407972 polls=11439
[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 reference_hz=3579545 min_hz=994664700 max_hz=1000569698 writes=2 stopped=1 restored=1 hardware_eoi=0
[UPRE-LOAD] lvtt=131136 staged_lvtt=196672 initial=994791 before=100000 after=100002 pred_min_pm=3558 pred_max_pm=3580
[UPRE-RESULT] masked=0 periodic=1 vector=64 ticks=120 hardware_eoi=120 spurious=0 isr_evidence=120 need_resched=0 dispatches=26 preemptions=10 preempt1=5 preempt2=5 preempt3=0 preempt_min=5 yields=3 sleeps=3 wakes=3 sleep_requested=192 sleep_observed=200 sleep_slack_max=4 exits=1 kills=2 exit_code=42 syscalls=14 resumes=7 getpid=3 write_ok=1 write_efault=1 write_einval=1 enosys=1 user_quantum_ticks=90 user_preempt_ticks=10 user_solo_ticks=5 idle_ticks=15 kernel_ticks=0 idle_entries=2 idle_dispatches=2 first_runs=3 cr3_switches=27 frames_claimed=27 frames_returned=27 blocker_mask=524288 candidate_capacity=512 mappings_before=1520 mappings_after=1528 mappings_final=1520 guards_before=0 guards_after=1 guards_final=0 used_before=10 used_after=12 used_final=10 apic_aliases=2 smep_advertised=0 smap_advertised=0 smep_enabled=0 smap_enabled=0 additions_removed=1 switch_back_verified=1 entry_watermark=1040 closure_latched=0 irr_pending=0 initial=994791 elapsed_min_pm=430000 elapsed_max_pm=430200 pred_min_pm=3558 pred_max_pm=3580 masked_lvt=0 svr_writes=0 candidate_cr3=0x0000000000100000 old_cr3=0x000000000ff7d000 apic_phys=0x00000000fee00000 isr_active=0 if=0 gates_restored=1 production_no_go=1 count_writes=4 lvtt_writes=3 stopped=1 restored=1 retained=0
[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=10 retained=10 returned=502 root_active_production=1 root_was_active_preempt=1 returned_after_switch_back=1 additions_removed=1
"""


class UserPreemptCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_user_preempt(GOOD)
        self.assertEqual(evidence["ticks"], 120)
        self.assertEqual(evidence["dispatches"], 26)
        self.assertEqual(evidence["preemptions"], 10)
        self.assertEqual(evidence["preempt_min"], 5)
        self.assertEqual(evidence["capacity"], 512)
        self.assertEqual(GOOD.count("[UPRE-"), 10)

    def test_write_checksum_recomputes(self):
        # 14 bytes written: the 13-byte string plus its zero byte.
        self.assertEqual(fnv1a64(b"ZYROS-UPRE-A\n\x00"), 0xF3CF34E54AB193A3)
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("checksum=0xf3cf34e54ab193a3",
                                            "checksum=0xf3cf34e54ab193a4"))

    def test_blocker_mask_must_be_exact(self):
        for mask in ("0", "524289", "262144"):
            with self.assertRaises(CheckError):
                check_user_preempt(GOOD.replace("blocker_mask=524288",
                                                f"blocker_mask={mask}", 1))
            with self.assertRaises(CheckError):
                check_user_preempt(GOOD.replace(
                    "frames_returned=27 blocker_mask=524288",
                    f"frames_returned=27 blocker_mask={mask}"))

    def test_tick_decomposition(self):
        for old, new in (("user_quantum_ticks=90", "user_quantum_ticks=89"),
                         ("user_solo_ticks=5", "user_solo_ticks=6"),
                         ("idle_ticks=15", "idle_ticks=14"),
                         ("hardware_eoi=120", "hardware_eoi=119"),
                         ("spurious=0", "spurious=1")):
            with self.assertRaises(CheckError, msg=old):
                check_user_preempt(GOOD.replace(old, new))

    def test_kernel_tick_rejected(self):
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("kernel_ticks=0",
                                            "kernel_ticks=1"))

    def test_preemption_minimum_and_identity(self):
        # preempt1 below PREEMPT_MIN, kept consistent elsewhere.
        mutated = (GOOD.replace("preempt1=5", "preempt1=3")
                   .replace("preempt3=0", "preempt3=2")
                   .replace("preempt_min=5", "preempt_min=3"))
        with self.assertRaises(CheckError):
            check_user_preempt(mutated)
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("preempt_min=5",
                                            "preempt_min=4"))
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("user_preempt_ticks=10",
                                            "user_preempt_ticks=9"))

    def test_sleep_accounting(self):
        for old, new in (("sleeps=3", "sleeps=2"),
                         ("wakes=3", "wakes=2"),
                         ("sleep_requested=192", "sleep_requested=191"),
                         ("sleep_observed=200", "sleep_observed=191"),
                         ("sleep_slack_max=4", "sleep_slack_max=9")):
            with self.assertRaises(CheckError, msg=old):
                check_user_preempt(GOOD.replace(old, new))

    def test_idle_window_required(self):
        for old, new in (("idle_entries=2", "idle_entries=0"),
                         ("idle_dispatches=2", "idle_dispatches=0"),
                         ("idle_dispatches=2", "idle_dispatches=3")):
            with self.assertRaises(CheckError, msg=new):
                check_user_preempt(GOOD.replace(old, new))

    def test_dispatch_decomposition(self):
        for old, new in (("dispatches=26", "dispatches=25"),
                         ("resumes=7", "resumes=6"),
                         ("syscalls=14", "syscalls=13"),
                         ("cr3_switches=27", "cr3_switches=26"),
                         ("yields=3", "yields=2"),
                         ("getpid=3", "getpid=2")):
            with self.assertRaises(CheckError, msg=old):
                check_user_preempt(GOOD.replace(old, new))

    def test_frames_mappings_guards_restored(self):
        for old, new in (("frames_claimed=27", "frames_claimed=26"),
                         ("frames_returned=27", "frames_returned=26"),
                         ("mappings_after=1528", "mappings_after=1527"),
                         ("mappings_final=1520", "mappings_final=1521"),
                         ("guards_after=1", "guards_after=2"),
                         ("guards_final=0", "guards_final=1"),
                         ("used_final=10", "used_final=11")):
            with self.assertRaises(CheckError, msg=old):
                check_user_preempt(GOOD.replace(old, new))

    def test_exit_and_kill_records(self):
        for old, new in (("code=42", "code=41"),
                         ("exit_code=42", "exit_code=41"),
                         ("error=5", "error=7"),
                         ("cr2=0x0000000000408000", "cr2=0x0000000000409000"),
                         ("dispatches=10 syscalls=8", "dispatches=11 syscalls=8"),
                         ("exits=1", "exits=2"),
                         ("kills=2", "kills=1")):
            with self.assertRaises(CheckError, msg=old):
                check_user_preempt(GOOD.replace(old, new))

    def test_retained_join(self):
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("returned=502", "returned=501"))
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("root_was_active_preempt=1",
                                            "root_was_active_process=1"))

    def test_timing_window(self):
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("elapsed_max_pm=430200",
                                            "elapsed_max_pm=400000"))
        # Late elapsed is accepted: host stalls coalesce periods.
        check_user_preempt(GOOD.replace("elapsed_min_pm=430000",
                                        "elapsed_min_pm=600000")
                           .replace("elapsed_max_pm=430200",
                                    "elapsed_max_pm=600200"))
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD.replace("initial=994791",
                                            "initial=994792", 1))

    def test_failure_record_rejected(self):
        with self.assertRaises(CheckError):
            check_user_preempt(
                GOOD + "[UPRE-FAIL] class=accounting detail=1 retained=1\n")

    def test_contamination_rejected(self):
        for foreign in ("[UPROC-RESULT] dispatches=37\n",
                        "[UMODE-RESULT] entries=2\n",
                        "[CR3G-RESULT] ticks=1\n",
                        "[SCHEDPOL-RESULT] ticks=1\n"):
            with self.assertRaises(CheckError, msg=foreign):
                check_user_preempt(GOOD + foreign)

    def test_duplicate_record_rejected(self):
        with self.assertRaises(CheckError):
            check_user_preempt(GOOD + GOOD.splitlines()[2] + "\n")

    def test_record_order_enforced(self):
        lines = GOOD.splitlines()
        lines[2], lines[3] = lines[3], lines[2]
        with self.assertRaises(CheckError):
            check_user_preempt("\n".join(lines) + "\n")


if __name__ == "__main__":
    unittest.main()
