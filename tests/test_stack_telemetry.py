#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Tests for phase-specific bootstrap stack telemetry validation."""

from __future__ import annotations

import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PARSER = ROOT / "scripts" / "check-stack-telemetry.py"


class StackTelemetryTests(unittest.TestCase):
    def run_parser(self, text: str) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory() as directory:
            serial_log = Path(directory) / "serial.log"
            serial_log.write_text(text, encoding="utf-8")
            return subprocess.run(
                ["python3", str(PARSER), "--serial-log", str(serial_log)],
                cwd=ROOT,
                text=True,
                capture_output=True,
                check=False,
            )

    def test_accepts_monotonic_phase_records(self) -> None:
        result = self.run_parser(
            "[STACK] phase=pre_reclaim stack_bytes=65536 "
            "high_water_bytes=59256 headroom_bytes=6024 canary_bytes=256\n"
            "[STACK] phase=pre_cr3_transition start=0x1 end=0x2 stack_bytes=65536 "
            "current_rsp=0x3 high_water_bytes=60000 headroom_bytes=5280 "
            "canary_bytes=256\n"
            "[STACK] phase=final_runtime_ready stack_bytes=65536 "
            "high_water_bytes=61000 headroom_bytes=4280 canary_bytes=256\n"
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("pre_reclaim\t65536\t59256\t6024\t256", result.stdout)
        self.assertIn("pre_cr3_transition\t65536\t60000\t5280\t256", result.stdout)
        self.assertIn("final_runtime_ready\t65536\t61000\t4280\t256", result.stdout)

    def test_rejects_stack_marker_embedded_in_another_diagnostic_line(self) -> None:
        result = self.run_parser(
            "previous diagnostic text [STACK] phase=pre_reclaim stack_bytes=65536 "
            "high_water_bytes=59256 headroom_bytes=6024 canary_bytes=256\\n"
            "[STACK] phase=pre_cr3_transition stack_bytes=65536 "
            "high_water_bytes=60000 headroom_bytes=5280 canary_bytes=256\\n"
            "[STACK] phase=final_runtime_ready stack_bytes=65536 "
            "high_water_bytes=61000 headroom_bytes=4280 canary_bytes=256\\n"
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase", result.stderr)

    def test_rejects_missing_phase(self) -> None:
        result = self.run_parser(
            "[STACK] phase=final_runtime_ready stack_bytes=65536 "
            "high_water_bytes=60000 headroom_bytes=5280 canary_bytes=256\n"
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase", result.stderr)

    def test_rejects_insufficient_headroom(self) -> None:
        result = self.run_parser(
            "[STACK] phase=pre_reclaim stack_bytes=65536 "
            "high_water_bytes=64000 headroom_bytes=1280 canary_bytes=256\n"
            "[STACK] phase=pre_cr3_transition stack_bytes=65536 "
            "high_water_bytes=64000 headroom_bytes=1280 canary_bytes=256\n"
            "[STACK] phase=final_runtime_ready stack_bytes=65536 "
            "high_water_bytes=64000 headroom_bytes=1280 canary_bytes=256\n"
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("below minimum", result.stderr)

    def test_rejects_non_monotonic_high_water(self) -> None:
        result = self.run_parser(
            "[STACK] phase=pre_reclaim stack_bytes=65536 "
            "high_water_bytes=60000 headroom_bytes=5280 canary_bytes=256\n"
            "[STACK] phase=pre_cr3_transition stack_bytes=65536 "
            "high_water_bytes=60000 headroom_bytes=5280 canary_bytes=256\n"
            "[STACK] phase=final_runtime_ready stack_bytes=65536 "
            "high_water_bytes=59000 headroom_bytes=6280 canary_bytes=256\n"
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("high-water regressed", result.stderr)

    def test_rejects_inconsistent_stack_accounting(self) -> None:
        result = self.run_parser(
            "[STACK] phase=pre_reclaim stack_bytes=65536 "
            "high_water_bytes=59000 headroom_bytes=6024 canary_bytes=256\n"
            "[STACK] phase=pre_cr3_transition stack_bytes=65536 "
            "high_water_bytes=60000 headroom_bytes=5280 canary_bytes=256\n"
            "[STACK] phase=final_runtime_ready stack_bytes=65536 "
            "high_water_bytes=61000 headroom_bytes=4280 canary_bytes=256\n"
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("expected 65536", result.stderr)


if __name__ == "__main__":
    unittest.main()
