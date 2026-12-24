# SPDX-License-Identifier: MIT OR Apache-2.0
"""Host-side regressions for the KT-01 kernel-threads replay checker."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_kernel_threads import (  # noqa: E402
    EXPECTED_RESULTS_SUM,
    EXPECTED_RUNS,
    EXPECTED_SWITCHES,
    EXPECTED_YIELDS,
    CheckError,
    check_threads,
    replay,
)

SERIAL = (
    "[THREAD-BASE] workers=4 capacity=8 stack_bytes=16384 "
    "arena_frames=64 buddy_free_before=60000 buddy_alloc_before=9\n"
    "[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=9 retained=9 returned=503 root_active_production=1\n"
    f"[THREAD-RESULT] switches={EXPECTED_SWITCHES} "
    f"yields={EXPECTED_YIELDS} runs={EXPECTED_RUNS} "
    f"results_sum={EXPECTED_RESULTS_SUM} capacity_rejected=1 "
    "misuse_rejected=1 heap_allocs=8 heap_frees=8 "
    "heap_accounting_equal=1 max_watermark=2048 min_headroom=14336 "
    "buddy_free_after=60000\n"
)


class KernelThreadsCheckerTests(unittest.TestCase):
    def test_valid_records_recompute(self):
        evidence = check_threads(SERIAL)
        self.assertEqual(evidence["switches"], 520)
        self.assertEqual(evidence["yields"], 256)
        self.assertEqual(evidence["max_watermark"], 2048)

    def test_failure_record_rejected(self):
        with self.assertRaises(CheckError):
            check_threads(
                SERIAL + "[THREAD-FAIL] class=state detail=1 retained=1\n"
            )

    def test_switch_mutation_rejected(self):
        mutated = SERIAL.replace("switches=520", "switches=519")
        with self.assertRaises(CheckError):
            check_threads(mutated)

    def test_result_mutation_rejected(self):
        mutated = SERIAL.replace(
            f"results_sum={EXPECTED_RESULTS_SUM}",
            f"results_sum={EXPECTED_RESULTS_SUM - 1}",
        )
        with self.assertRaises(CheckError):
            check_threads(mutated)

    def test_headroom_mutation_rejected(self):
        mutated = SERIAL.replace("min_headroom=14336", "min_headroom=1024")
        with self.assertRaises(CheckError):
            check_threads(mutated)

    def test_buddy_equality_mutation_rejected(self):
        mutated = SERIAL.replace(
            "buddy_free_after=60000", "buddy_free_after=59999"
        )
        with self.assertRaises(CheckError):
            check_threads(mutated)

    def test_contamination_in_other_profile_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "qemu-kernel-threads-serial.log").write_text(SERIAL)
            (root / "qemu-kernel-heap-serial.log").write_text(
                "[THREAD-RESULT] contamination\n"
            )
            with self.assertRaises(CheckError):
                replay(root, require_threads=True)

    def test_missing_threads_log_rejected_when_required(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(CheckError):
                replay(directory, require_threads=True)


if __name__ == "__main__":
    unittest.main()
