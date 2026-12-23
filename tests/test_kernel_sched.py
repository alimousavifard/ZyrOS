# SPDX-License-Identifier: MIT OR Apache-2.0
"""Host-side regressions for the KS-01a kernel-sched replay checker."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_kernel_sched import CheckError, check_sched, replay  # noqa: E402

# Calibration samples and records from a passing QEMU boot; the
# checker recomputes the rate interval, load and prediction from
# them rather than trusting the SCHED records.
SERIAL = (
    "[ACPI-FADT] available=1 physical=0x000000000ffe2106 revision=3 "
    "length=244 pm_timer_width=24 pm_timer_available=1 hw_reduced=0 "
    "checksum=valid\n"
    "[APIC-LIVE-CAL-SAMPLE] index=0 before=4479483 count=2147391739 "
    "after=4479652 polls=0\n"
    "[APIC-LIVE-CAL-SAMPLE] index=1 before=4493972 count=2143364556 "
    "after=4494012 polls=10979\n"
    "[APIC-LIVE-CAL-SAMPLE] index=2 before=4508332 count=2139363010 "
    "after=4508336 polls=10998\n"
    "[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 "
    "reference_hz=3579545 min_hz=997125680 max_hz=1000329462 writes=2 "
    "stopped=1 restored=1 hardware_eoi=0\n"
    "[SCHED-BASE] svr=0x00000000000001ff tpr=0x0000000000000000 "
    "lvt_thermal=0x0000000000010000 lvt_perf=0x0000000000010000 "
    "lvt_lint0=0x0000000000018700 lvt_lint1=0x0000000000010400 "
    "lvt_error=0x0000000000010000 lvtt=65536 unmasked_lvt=0 "
    "irr_idle=1 isr_idle=1 workers=4 capacity=8 quantum=1 "
    "min_preemptions=4 work_units=6000000 tick_cap=512 stack_bytes=16384 "
    "buddy_free_before=32 buddy_alloc_before=0\n"
    "[SCHED-LOAD] lvtt=131136 staged_lvtt=196672 initial=997252 "
    "before=5406374 after=5406683 pred_min_pm=3568 pred_max_pm=3580\n"
    "[SCHED-RESULT] masked=0 periodic=1 vector=64 ticks=104 "
    "hardware_eoi=104 spurious=0 isr_evidence=104 need_resched=0 "
    "switches=112 preemptions=104 solo_ticks=0 stop_ticks=0 exits=4 "
    "boot_dispatches=4 first_runs=4 work_total=24000000 preempt_min=25 "
    "preempt_max=27 preempt1=26 preempt2=27 preempt3=26 preempt4=25 "
    "run_sum=108 results_sum=42973672960 capacity_rejected=1 "
    "misuse_rejected=1 heap_allocs=8 heap_frees=8 heap_live=0 "
    "buddy_free_after=32 max_watermark=504 min_headroom=15880 "
    "closure_latched=0 irr_pending=0 isr_active=0 if=0 gates_restored=1 "
    "initial=997252 elapsed_min_pm=372323 elapsed_max_pm=372613 "
    "pred_min_pm=3568 pred_max_pm=3580 masked_lvt=0 svr_writes=0 "
    "count_writes=4 lvtt_writes=3 stopped=1 restored=1\n"
)


class KernelSchedCheckerTests(unittest.TestCase):
    def test_valid_records_recompute(self):
        evidence = check_sched(SERIAL)
        self.assertEqual(evidence["ticks"], 104)
        self.assertEqual(evidence["switches"], 112)
        self.assertEqual(evidence["per_worker"], [26, 27, 26, 25])

    def test_closure_latched_bit_allowed(self):
        mutated = SERIAL.replace(
            "closure_latched=0 irr_pending=0",
            "closure_latched=1 irr_pending=1",
        )
        self.assertEqual(check_sched(mutated)["closure_latched"], 1)

    def test_closure_mismatch_rejected(self):
        mutated = SERIAL.replace(
            "closure_latched=0 irr_pending=0",
            "closure_latched=1 irr_pending=0",
        )
        with self.assertRaises(CheckError):
            check_sched(mutated)

    def test_failure_record_rejected(self):
        with self.assertRaises(CheckError):
            check_sched(SERIAL + "[SCHED-FAIL] class=accounting retained=1\n")

    def test_duplicate_result_rejected(self):
        result = SERIAL[SERIAL.index("[SCHED-RESULT]"):]
        with self.assertRaises(CheckError):
            check_sched(SERIAL + result)

    def test_tick_cap_rejected(self):
        mutated = SERIAL.replace(
            "ticks=104 hardware_eoi=104", "ticks=512 hardware_eoi=512"
        ).replace("isr_evidence=104", "isr_evidence=512")
        with self.assertRaises(CheckError):
            check_sched(mutated)

    def test_preemption_minimum_rejected(self):
        mutated = SERIAL.replace("preempt4=25", "preempt4=3")
        with self.assertRaises(CheckError):
            check_sched(mutated)

    def test_switch_identity_rejected(self):
        mutated = SERIAL.replace("switches=112", "switches=111")
        with self.assertRaises(CheckError):
            check_sched(mutated)

    def test_eoi_mismatch_rejected(self):
        mutated = SERIAL.replace("hardware_eoi=104", "hardware_eoi=103")
        with self.assertRaises(CheckError):
            check_sched(mutated)

    def test_early_elapsed_rejected(self):
        # One PM tick below ticks * pred_min.
        mutated = SERIAL.replace(
            "elapsed_min_pm=372323 elapsed_max_pm=372613",
            "elapsed_min_pm=371071 elapsed_max_pm=371071",
        )
        with self.assertRaises(CheckError):
            check_sched(mutated)

    def test_late_elapsed_boundary(self):
        # ticks * pred_max + 17 * pred_max is the last accepted value.
        at_bound = SERIAL.replace(
            "elapsed_min_pm=372323 elapsed_max_pm=372613",
            "elapsed_min_pm=433180 elapsed_max_pm=433180",
        )
        check_sched(at_bound)
        past_bound = at_bound.replace(
            "elapsed_min_pm=433180", "elapsed_min_pm=433181"
        )
        with self.assertRaises(CheckError):
            check_sched(past_bound)

    def test_heap_and_buddy_mutations_rejected(self):
        for old, new in (("heap_frees=8", "heap_frees=7"),
                         ("buddy_free_after=32", "buddy_free_after=31")):
            with self.assertRaises(CheckError):
                check_sched(SERIAL.replace(old, new))

    def test_contamination_in_other_profile_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "qemu-kernel-sched-serial.log").write_text(SERIAL)
            (root / "qemu-kernel-threads-serial.log").write_text(
                "[SCHED-RESULT] contamination\n"
            )
            with self.assertRaises(CheckError):
                replay(root, require_sched=True)

    def test_missing_sched_log_rejected_when_required(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(CheckError):
                replay(Path(directory), require_sched=True)


if __name__ == "__main__":
    unittest.main()
