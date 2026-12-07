#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for durable Cargo license-audit diagnostics."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

import check_cargo_licenses  # noqa: E402


class LicenseAuditDiagnosticsTests(unittest.TestCase):
    def test_metadata_failure_is_recorded_per_workspace(self) -> None:
        manifest = Path("/repo/platform/Cargo.toml")
        with patch.object(check_cargo_licenses, "ROOT", Path("/repo")), patch.object(
            check_cargo_licenses, "WORKSPACES", (manifest,)
        ), patch.object(
            check_cargo_licenses,
            "metadata_for",
            side_effect=RuntimeError("lockfile is stale"),
        ):
            lines, failures = check_cargo_licenses.audit()

        report = "\n".join(lines)
        self.assertTrue(failures)
        self.assertIn("Hosted Platform", report)
        self.assertIn("metadata resolution failed", report)
        self.assertIn("lockfile is stale", report)

    def test_main_writes_report_when_metadata_fails(self) -> None:
        manifest = Path("/repo/platform/Cargo.toml")
        with tempfile.TemporaryDirectory() as temporary:
            report_path = Path(temporary) / "dependency-license-report.txt"
            with patch.object(check_cargo_licenses, "ROOT", Path("/repo")), patch.object(
                check_cargo_licenses, "WORKSPACES", (manifest,)
            ), patch.object(
                check_cargo_licenses,
                "metadata_for",
                side_effect=RuntimeError("cargo metadata unavailable"),
            ), patch.object(
                sys, "argv", ["check_cargo_licenses.py", "--report", str(report_path)]
            ):
                result = check_cargo_licenses.main()

            self.assertEqual(result, 1)
            self.assertTrue(report_path.is_file())
            content = report_path.read_text(encoding="utf-8")
            self.assertIn("metadata resolution failed", content)
            self.assertIn("cargo metadata unavailable", content)


if __name__ == "__main__":
    unittest.main()
