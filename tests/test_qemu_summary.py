#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for QEMU profile reporting in the GitHub job summary."""

from __future__ import annotations

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
QEMU_TEST_SCRIPT = ROOT / "scripts" / "test-qemu.sh"


class QemuSummaryTests(unittest.TestCase):
    def test_finalizer_renders_recorded_failed_and_unrun_profiles(self) -> None:
        with tempfile.TemporaryDirectory() as temporary_directory:
            temporary_root = Path(temporary_directory)
            profile_results = temporary_root / "profiles.tsv"
            summary = temporary_root / "summary.md"
            profile_results.write_text(
                "normal\t7\t1\t0\tPASS\t6024\t5280\t4280\t4400\t4200\t3600\t3350"
                "\t3900\t3800\t3700\t3600\t3500\t3400\t3300\t3200\t3100"
                "\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\n"
                "exception\t2\t0\t124\tFAIL (exit 1)"
                "\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—"
                "\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\n"
                "hhdm-nx-rollback\t3\t1\t0\tPASS\t6168\t6168\t3128\t6168\t5736\t3128\t3128"
                "\t3112\t3112\t3112\t3112\t3112\t3112\t3112\t3112\t3112"
                "\t6168\t6100\t6000\t5900\t5800\t5700\t5600\t5500\t5400\t5300\t5200\n"
                "unknown-profile\t1\t1\t0\tPASS\t6000\t5000\t4000\t4500\t4300\t3900\t3800"
                "\t3700\t3600\t3500\t3400\t3300\t3200\t3100\t3000\t2900"
                "\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\t—\n",
                encoding="utf-8",
            )
            environment = os.environ.copy()
            environment.update(
                {
                    "QEMU_PROFILE_SUMMARY_FILE": str(profile_results),
                    "GITHUB_STEP_SUMMARY": str(summary),
                }
            )

            result = subprocess.run(
                ["bash", str(ROOT / "scripts" / "render-qemu-summary.sh")],
                cwd=ROOT,
                env=environment,
                text=True,
                capture_output=True,
                check=False,
            )

            self.assertEqual(result.returncode, 0, result.stderr)
            rendered = summary.read_text(encoding="utf-8")
            self.assertIn(
                "| `normal` | 7 | 1 | 0 | 6024 | 5280 | 4400 | 4200 | 3600 | 3350 | 4280 | PASS |",
                rendered,
            )
            self.assertIn(
                "| `exception` | 2 | 0 | 124 | — | — | — | — | — | — | — | FAIL (exit 1) |",
                rendered,
            )
            self.assertIn(
                "| `normal` | 3900 | 3800 | 3700 | 3600 | 3500 | 3400 | 3300 | 3200 | 3100 |",
                rendered,
            )
            self.assertIn(
                "| `hhdm-nx-rollback` | 6168 | 6100 | 6000 | 5900 | 5800 | 5700 | 5600 | 5500 | 5400 | 5300 | 5200 |",
                rendered,
            )
            self.assertIn("| `ist` | — | — | — | — | — | — | — | — | — | — | NOT RUN |", rendered)
            self.assertIn("| `cr3-rollback` | — | — | — | — | — | — | — | — | — | — | NOT RUN |", rendered)
            self.assertIn(
                "| `hhdm-nx-rollback` | 3 | 1 | 0 | 6168 | 6168 | 6168 | 5736 | 3128 | 3128 | 3128 | PASS |",
                rendered,
            )
            self.assertIn("Ignoring unknown QEMU profile", result.stderr)

    def test_finalizer_requires_summary_destination(self) -> None:
        environment = os.environ.copy()
        environment.pop("GITHUB_STEP_SUMMARY", None)
        result = subprocess.run(
            ["bash", str(ROOT / "scripts" / "render-qemu-summary.sh")],
            cwd=ROOT,
            env=environment,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("GITHUB_STEP_SUMMARY must point", result.stderr)

    def test_early_failure_is_recorded_by_exit_trap(self) -> None:
        with tempfile.TemporaryDirectory() as temporary_directory:
            temporary_root = Path(temporary_directory)
            fake_bin = temporary_root / "bin"
            fake_bin.mkdir()

            # Keep the PATH deliberately minimal: the script can start Bash and
            # resolve its own directory, but QEMU is unavailable by design.
            for command in ("bash", "dirname"):
                resolved = shutil.which(command)
                self.assertIsNotNone(resolved, f"required host command missing: {command}")
                (fake_bin / command).symlink_to(resolved)

            summary = temporary_root / "step-summary.md"
            environment = os.environ.copy()
            environment.update(
                {
                    "PATH": str(fake_bin),
                    "QEMU_PROFILE_SUMMARY_FILE": str(summary),
                    "QEMU_TEST_LOG_PREFIX": "qemu-early-failure",
                }
            )

            result = subprocess.run(
                ["/usr/bin/env", "bash", str(QEMU_TEST_SCRIPT)],
                cwd=ROOT,
                env=environment,
                text=True,
                capture_output=True,
                check=False,
            )

            self.assertEqual(result.returncode, 1)
            self.assertIn("Missing required tool: qemu-system-x86_64", result.stderr)
            fields = summary.read_text(encoding="utf-8").splitlines()[0].split("\t")
            self.assertEqual(
                fields[:5],
                ["early-failure", "0", "0", "not-started", "FAIL (exit 1)"],
            )
            self.assertEqual(len(fields), 32)
            self.assertEqual(fields[5:], ["—"] * 27)


if __name__ == "__main__":
    unittest.main()
