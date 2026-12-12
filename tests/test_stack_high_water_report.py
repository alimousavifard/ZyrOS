#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for cross-profile Bootstrap Stack high-water reporting."""

from __future__ import annotations

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from test_stack_telemetry import build_log

ROOT = Path(__file__).resolve().parents[1]
REPORT_SCRIPT = ROOT / "scripts" / "stack_high_water_report.py"
PROFILES = {
    "normal": "normal",
    "exception": "validation",
    "ist": "validation",
    "cr3-rollback": "cr3",
    "hhdm-nx-rollback": "hhdm",
    "buddy-capacity-free-blocks": "fallback",
    "buddy-capacity-bitmap": "fallback",
    "buddy-capacity-prepared-descriptors": "fallback",
    "buddy-capacity-committed-descriptors": "fallback",
}
FOOTPRINT = {
    "provenance": {
        "source_commit": "abc123",
        "ci_run_id": "42",
        "rust_toolchain": "rustc test",
        "target_triple": "x86_64-unknown-none",
        "build_profile": "release",
        "qemu_guest_ram_mib": 256,
    }
}


class StackHighWaterReportTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.footprint_path = self.root / "footprint.json"
        self.footprint_path.write_text(json.dumps(FOOTPRINT), encoding="utf-8")
        self.logs: dict[str, Path] = {}
        for name, fixture_profile in PROFILES.items():
            path = self.root / f"{name}.log"
            path.write_text(build_log(fixture_profile), encoding="utf-8")
            self.logs[name] = path
        self.output_dir = self.root / "report"

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def run_report(self, names: tuple[str, ...] | None = None) -> subprocess.CompletedProcess[str]:
        selected = tuple(PROFILES) if names is None else names
        command = [
            "python3",
            str(REPORT_SCRIPT),
            "--footprint-json",
            str(self.footprint_path),
            "--output-dir",
            str(self.output_dir),
        ]
        command.extend(
            f"--profile={name}={self.logs[name]}"
            for name in selected
        )
        return subprocess.run(
            command,
            cwd=ROOT,
            text=True,
            capture_output=True,
            check=False,
        )

    def test_all_nine_profiles_produce_a_provenanced_report(self) -> None:
        result = self.run_report()
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads((self.output_dir / "stack-high-water.json").read_text(encoding="utf-8"))
        self.assertEqual(report["provenance"]["source_commit"], "abc123")
        self.assertEqual(report["stack"]["profile_count"], 9)
        self.assertEqual(
            [profile["profile"] for profile in report["profiles"]],
            list(PROFILES),
        )
        self.assertEqual(report["stack"]["capacity_bytes"], 65536)
        self.assertEqual(report["stack"]["canary_bytes"], 256)
        self.assertEqual(len(report["profiles"]), 9)
        self.assertEqual(report["allocator_high_water"]["status"], "unavailable")
        normal_profile = report["profiles"][0]
        phase_deltas = [
            current["high_water_bytes"] - previous["high_water_bytes"]
            for previous, current in zip(
                normal_profile["phases"], normal_profile["phases"][1:]
            )
        ]
        self.assertEqual(
            normal_profile["largest_high_water_increment_bytes"],
            max(phase_deltas),
        )
        self.assertNotEqual(
            normal_profile["largest_high_water_increment_phase"],
            normal_profile["phases"][0]["phase"],
        )
        self.assertIsNone(report["allocator_high_water"]["peak_concurrent_pmm_frames"])
        self.assertFalse(report["allocator_high_water"]["issued_frames_are_peak"])
        self.assertTrue((self.output_dir / "stack-high-water.md").is_file())
        markdown = (self.output_dir / "stack-high-water.md").read_text(encoding="utf-8")
        self.assertIn("Cross-profile summary", markdown)
        self.assertIn("Allocator high-water status", markdown)
        self.assertIn("not peak measurements", markdown)

    def test_missing_qemu_profile_is_rejected(self) -> None:
        result = self.run_report(tuple(name for name in PROFILES if name != "ist"))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing QEMU profile(s): ist", result.stderr)

    def test_duplicate_qemu_profile_is_rejected(self) -> None:
        selected = tuple(PROFILES) + ("normal",)
        result = self.run_report(selected)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("duplicate QEMU profile(s): normal", result.stderr)

    def test_unknown_qemu_profile_is_rejected(self) -> None:
        unknown_log = self.root / "unknown.log"
        unknown_log.write_text(build_log("normal"), encoding="utf-8")
        command = [
            "python3",
            str(REPORT_SCRIPT),
            "--footprint-json",
            str(self.footprint_path),
            "--output-dir",
            str(self.output_dir),
            "--profile",
            f"unknown={unknown_log}",
        ]
        result = subprocess.run(command, cwd=ROOT, text=True, capture_output=True, check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unknown QEMU profile(s): unknown", result.stderr)

    def test_invalid_profile_telemetry_is_rejected_with_profile_context(self) -> None:
        self.logs["normal"].write_text(
            build_log("normal").replace("phase=post_boot_info_capture", "phase=unknown_phase"),
            encoding="utf-8",
        )
        result = self.run_report()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("QEMU profile 'normal' failed Stack telemetry validation", result.stderr)

    def test_missing_footprint_provenance_is_rejected(self) -> None:
        self.footprint_path.write_text("{}", encoding="utf-8")
        result = self.run_report()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no provenance block", result.stderr)

    def test_non_object_footprint_root_is_rejected(self) -> None:
        self.footprint_path.write_text("[]", encoding="utf-8")
        result = self.run_report()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("root must be a JSON object", result.stderr)


if __name__ == "__main__":
    unittest.main()
