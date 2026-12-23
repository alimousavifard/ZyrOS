# SPDX-License-Identifier: MIT OR Apache-2.0
"""Host-side regressions for the KS-01b kernel-sched-policy checker."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_kernel_sched_policy import (  # noqa: E402
    CheckError,
    check_schedpol,
    replay,
)

# Calibration samples and records from a passing QEMU boot; the
# checker recomputes the rate interval, load, prediction and
# every policy identity from them rather than trusting the
# SCHEDPOL records.
SERIAL = (
    "[ACPI-FADT] available=1 physical=0x000000000ffe2106 revision=3 length=244 pm_timer_width=24 pm_timer_available=1 hw_reduced=0 checksum=valid\n"
    "[APIC-LIVE-CAL-SAMPLE] index=0 before=4256675 count=2147391859 after=4256805 polls=0\n"
    "[APIC-LIVE-CAL-SAMPLE] index=1 before=4271125 count=2143368594 after=4271184 polls=10412\n"
    "[APIC-LIVE-CAL-SAMPLE] index=2 before=4285504 count=2139366901 after=4285508 polls=10742\n"
    "[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 reference_hz=3579545 min_hz=995845146 max_hz=1000366210 writes=2 stopped=1 restored=1 hardware_eoi=0\n"
    "[SCHEDPOL-BASE] svr=0x00000000000001ff tpr=0x0000000000000000 lvt_thermal=0x0000000000010000 lvt_perf=0x0000000000010000 lvt_lint0=0x0000000000018700 lvt_lint1=0x0000000000010400 lvt_error=0x0000000000010000 lvtt=65536 unmasked_lvt=0 irr_idle=1 isr_idle=1 workers=4 capacity=8 quantum=4 min_preemptions=4 work_units=6000000 yields_per_worker=8 sleeps_per_worker=2 heap_blocks_per_worker=16 tick_cap=512 stack_bytes=16384 buddy_free_before=32 buddy_alloc_before=0\n"
    "[SCHEDPOL-LOAD] lvtt=131136 staged_lvtt=196672 initial=995971 before=4298883 after=4299060 pred_min_pm=3563 pred_max_pm=3580\n"
    "[SCHEDPOL-RESULT] masked=0 periodic=1 vector=64 ticks=153 hardware_eoi=153 spurious=0 isr_evidence=153 need_resched=0 switches=81 preemptions=28 deferred_preemptions=0 quantum_ticks=93 solo_ticks=0 idle_ticks=32 stop_ticks=0 yields=32 yield_to_boot=0 sleep_switches=8 sleep_to_boot=5 exits=4 boot_dispatches=3 idle_dispatches=6 idle_entries=32 first_runs=4 work_total=24000000 preempt_min=7 preempt_max=7 preempt1=7 preempt2=7 preempt3=7 preempt4=7 runs1=18 runs2=18 runs3=18 runs4=18 run_sum=72 yield_sum=32 sleep_sum=8 wake_sum=8 wake_sequence=11232434 sleep_min_slack=0 sleep_max_slack=0 queue_max_len=3 queue_final_len=0 lock_acquisitions=144 lock_releases=144 lock_max_depth=1 lock_final_depth=0 worker_heap_allocs=64 worker_heap_frees=64 results_sum=42973672960 capacity_rejected=1 misuse_rejected=1 heap_allocs=72 heap_frees=72 heap_live=0 buddy_free_after=32 max_watermark=776 min_headroom=15608 closure_latched=0 irr_pending=0 isr_active=0 if=0 gates_restored=1 initial=995971 elapsed_min_pm=546103 elapsed_max_pm=546282 pred_min_pm=3563 pred_max_pm=3580 masked_lvt=0 svr_writes=0 count_writes=4 lvtt_writes=3 stopped=1 restored=1\n"
)


class KernelSchedPolicyCheckerTests(unittest.TestCase):
    def test_valid_records_recompute(self):
        evidence = check_schedpol(SERIAL)
        self.assertEqual(evidence["ticks"], 153)
        self.assertEqual(evidence["switches"], 81)
        self.assertEqual(evidence["per_worker"], [7, 7, 7, 7])
        self.assertEqual(evidence["quantum_ticks"], 93)
        self.assertEqual(evidence["idle_ticks"], 32)
        self.assertEqual(evidence["lock_acquisitions"], 144)

    def test_closure_latched_bit_allowed(self):
        mutated = SERIAL.replace(
            "closure_latched=0 irr_pending=0",
            "closure_latched=1 irr_pending=1",
        )
        self.assertEqual(check_schedpol(mutated)["closure_latched"], 1)

    def test_closure_mismatch_rejected(self):
        mutated = SERIAL.replace(
            "closure_latched=0 irr_pending=0",
            "closure_latched=1 irr_pending=0",
        )
        with self.assertRaises(CheckError):
            check_schedpol(mutated)

    def test_failure_and_ks01a_records_rejected(self):
        with self.assertRaises(CheckError):
            check_schedpol(
                SERIAL + "[SCHEDPOL-FAIL] class=accounting retained=1\n")
        with self.assertRaises(CheckError):
            check_schedpol(SERIAL + "[SCHED-RESULT] contamination\n")

    def test_duplicate_result_rejected(self):
        result = SERIAL[SERIAL.index("[SCHEDPOL-RESULT]"):]
        with self.assertRaises(CheckError):
            check_schedpol(SERIAL + result)

    def test_tick_cap_boundary(self):
        # One past the cap rejects even with matching EOI/evidence.
        mutated = SERIAL.replace(
            "ticks=153 hardware_eoi=153", "ticks=512 hardware_eoi=512"
        ).replace("isr_evidence=153", "isr_evidence=512")
        with self.assertRaises(CheckError):
            check_schedpol(mutated)

    def test_tick_identity_mutations_rejected(self):
        for old, new in (("quantum_ticks=93", "quantum_ticks=92"),
                         ("idle_ticks=32", "idle_ticks=31"),
                         ("preemptions=28", "preemptions=27"),
                         ("deferred_preemptions=0",
                          "deferred_preemptions=29")):
            with self.assertRaises(CheckError):
                check_schedpol(SERIAL.replace(old, new))

    def test_switch_identity_mutations_rejected(self):
        for old, new in (("switches=81", "switches=80"),
                         ("yields=32", "yields=31"),
                         ("sleep_switches=8", "sleep_switches=7"),
                         ("idle_dispatches=6", "idle_dispatches=5"),
                         ("boot_dispatches=3", "boot_dispatches=2")):
            with self.assertRaises(CheckError):
                check_schedpol(SERIAL.replace(old, new))

    def test_wake_sequence_mutations_rejected(self):
        for old, new in (("wake_sequence=11232434",
                          "wake_sequence=11232433"),
                         ("wake_sequence=11232434",
                          "wake_sequence=1123243"),
                         ("sleep_min_slack=0 sleep_max_slack=0",
                          "sleep_min_slack=1 sleep_max_slack=0")):
            with self.assertRaises(CheckError):
                check_schedpol(SERIAL.replace(old, new))

    def test_queue_and_lock_mutations_rejected(self):
        for old, new in (("queue_max_len=3", "queue_max_len=4"),
                         ("queue_final_len=0", "queue_final_len=1"),
                         ("lock_acquisitions=144", "lock_acquisitions=143"),
                         ("lock_final_depth=0", "lock_final_depth=1"),
                         ("worker_heap_frees=64", "worker_heap_frees=63")):
            with self.assertRaises(CheckError):
                check_schedpol(SERIAL.replace(old, new))

    def test_preemption_minimum_rejected(self):
        mutated = SERIAL.replace("preempt4=7", "preempt4=3")
        with self.assertRaises(CheckError):
            check_schedpol(mutated)

    def test_eoi_mismatch_rejected(self):
        mutated = SERIAL.replace("hardware_eoi=153", "hardware_eoi=152")
        with self.assertRaises(CheckError):
            check_schedpol(mutated)

    def test_early_elapsed_rejected(self):
        # One PM tick below ticks * pred_min (153 * 3563).
        mutated = SERIAL.replace(
            "elapsed_min_pm=546103 elapsed_max_pm=546282",
            "elapsed_min_pm=545138 elapsed_max_pm=545138",
        )
        with self.assertRaises(CheckError):
            check_schedpol(mutated)

    def test_late_elapsed_boundary(self):
        # ticks * pred_max + 17 * pred_max is the last accepted value.
        at_bound = SERIAL.replace(
            "elapsed_min_pm=546103 elapsed_max_pm=546282",
            "elapsed_min_pm=608600 elapsed_max_pm=608600",
        )
        check_schedpol(at_bound)
        past_bound = at_bound.replace(
            "elapsed_min_pm=608600", "elapsed_min_pm=608601"
        )
        with self.assertRaises(CheckError):
            check_schedpol(past_bound)

    def test_heap_and_buddy_mutations_rejected(self):
        for old, new in (("heap_frees=72", "heap_frees=71"),
                         ("buddy_free_after=32", "buddy_free_after=31")):
            with self.assertRaises(CheckError):
                check_schedpol(SERIAL.replace(old, new))

    def test_contamination_in_other_profile_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "qemu-kernel-sched-policy-serial.log").write_text(SERIAL)
            (root / "qemu-kernel-sched-serial.log").write_text(
                "[SCHEDPOL-RESULT] contamination\n"
            )
            with self.assertRaises(CheckError):
                replay(root, require_schedpol=True)

    def test_missing_policy_log_rejected_when_required(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(CheckError):
                replay(Path(directory), require_schedpol=True)


if __name__ == "__main__":
    unittest.main()
