# SPDX-License-Identifier: MIT OR Apache-2.0
"""QUAL-01 (ADR-133): kernel Clippy ratchet gate logic.

The gate itself runs Clippy (CI step, manual workflow
package); these tests pin the counting/comparison logic
on synthetic cargo JSON so a ratchet regression fails in
the Python suite without a toolchain run.
"""
import importlib.util
import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "check_kernel_clippy", ROOT / "scripts" / "check_kernel_clippy.py"
)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


def diagnostic(level, code):
    return json.dumps(
        {
            "reason": "compiler-message",
            "message": {
                "level": level,
                "code": {"code": code} if code else None,
                "message": "synthetic",
            },
        }
    )


class KernelClippyGateTests(unittest.TestCase):
    def test_counts_warnings_by_code_and_errors_separately(self):
        lines = [
            diagnostic("warning", "dead_code"),
            diagnostic("warning", "dead_code"),
            diagnostic("warning", "clippy::too_many_arguments"),
            diagnostic("error", "clippy::reversed_empty_ranges"),
            json.dumps({"reason": "build-finished", "success": False}),
            "not json",
        ]
        counts, errors = gate.count_diagnostics(lines)
        self.assertEqual(counts["dead_code"], 2)
        self.assertEqual(counts["clippy::too_many_arguments"], 1)
        self.assertEqual(errors, 1)

    def test_at_or_below_baseline_passes(self):
        baseline = {"total": 3, "by_code": {"dead_code": 2, "clippy::x": 1}}
        counts, errors = gate.count_diagnostics(
            [diagnostic("warning", "dead_code")]
        )
        self.assertEqual(gate.compare(counts, errors, baseline), [])

    def test_increased_count_fails(self):
        baseline = {"total": 1, "by_code": {"dead_code": 1}}
        counts, errors = gate.count_diagnostics(
            [diagnostic("warning", "dead_code")] * 2
        )
        problems = gate.compare(counts, errors, baseline)
        self.assertTrue(any("dead_code" in p for p in problems))

    def test_new_lint_code_fails(self):
        baseline = {"total": 1, "by_code": {"dead_code": 1}}
        counts, errors = gate.count_diagnostics(
            [diagnostic("warning", "clippy::brand_new")]
        )
        problems = gate.compare(counts, errors, baseline)
        self.assertTrue(any("brand_new" in p for p in problems))

    def test_any_error_fails(self):
        baseline = {"total": 0, "by_code": {}}
        problems = gate.compare(gate.collections.Counter(), 1, baseline)
        self.assertTrue(any("error" in p for p in problems))

    def test_baseline_file_is_consistent(self):
        baseline = json.loads(
            (ROOT / "docs" / "kernel-clippy-baseline.json").read_text()
        )
        self.assertEqual(baseline["package"], "zyros-kernel")
        self.assertEqual(
            baseline["total"], sum(baseline["by_code"].values())
        )
        # QUAL-01: no baselined correctness-class errors.
        # STO-20 regenerated the baseline at 295: the
        # STO-11..19 AHCI/NVMe/session surface added
        # dead_code after the 286 baseline was set, and the
        # ratchet was never CI-wired to catch the drift.
        # From here the total only ratchets down.
        self.assertLessEqual(baseline["total"], 295)


if __name__ == "__main__":
    unittest.main()
