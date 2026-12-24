# SPDX-License-Identifier: MIT OR Apache-2.0
"""Host-side regressions for the KH-01 kernel-heap replay checker."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_kernel_heap import (  # noqa: E402
    PHASE_A_ALLOCS,
    PHASE_A_BLOCKS,
    PHASE_A_PEAK_BYTES,
    CheckError,
    check_heap,
    replay,
)

EXHAUSTION_PAGES = 25
ALLOCS = PHASE_A_ALLOCS + EXHAUSTION_PAGES + 1
SERIAL = (
    "[HEAP-BASE] arena_frames=64 arena_bytes=262144 classes=9 "
    "buddy_free_before=60000 buddy_alloc_before=9\n"
    "[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=9 retained=9 returned=503 root_active_production=1\n"
    f"[HEAP-RESULT] ops={2 * ALLOCS} allocs={ALLOCS} frees={ALLOCS} "
    f"phase_a_blocks={PHASE_A_BLOCKS} peak_blocks={PHASE_A_BLOCKS} "
    f"peak_bytes={EXHAUSTION_PAGES * 4096} "
    f"exhaustion_pages={EXHAUSTION_PAGES} exhaustion_rejected=1 "
    "double_free_rejected=1 foreign_rejected=1 invalid_rejected=1 "
    "accounting_equal=1 arena_returned=1 buddy_free_after=60000\n"
)


class KernelHeapCheckerTests(unittest.TestCase):
    def test_valid_records_recompute(self):
        evidence = check_heap(SERIAL)
        self.assertEqual(evidence["allocs"], ALLOCS)
        self.assertEqual(evidence["exhaustion_pages"], EXHAUSTION_PAGES)
        self.assertGreaterEqual(evidence["peak_bytes"], PHASE_A_PEAK_BYTES)

    def test_failure_record_rejected(self):
        with self.assertRaises(CheckError):
            check_heap(SERIAL + "[HEAP-FAIL] class=pattern detail=3 retained=1\n")

    def test_accounting_mutation_rejected(self):
        mutated = SERIAL.replace(f"frees={ALLOCS}", f"frees={ALLOCS - 1}")
        with self.assertRaises(CheckError):
            check_heap(mutated)

    def test_buddy_equality_mutation_rejected(self):
        mutated = SERIAL.replace("buddy_free_after=60000", "buddy_free_after=59999")
        with self.assertRaises(CheckError):
            check_heap(mutated)

    def test_contamination_in_other_profile_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "qemu-kernel-heap-serial.log").write_text(SERIAL)
            (root / "qemu-lapic-delivery-serial.log").write_text(
                "[HEAP-RESULT] contamination\n"
            )
            with self.assertRaises(CheckError):
                replay(root, require_heap=True)

    def test_missing_heap_log_rejected_when_required(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(CheckError):
                replay(directory, require_heap=True)


if __name__ == "__main__":
    unittest.main()
