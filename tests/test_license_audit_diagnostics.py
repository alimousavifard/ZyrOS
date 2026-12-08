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


    def test_exact_legacy_overrides_are_reported_as_verified_and_allowed(self) -> None:
        manifest = Path("/repo/platform/Cargo.toml")
        packages = [
            {
                "name": "curve25519-dalek-derive",
                "version": "0.1.1",
                "source": "registry+https://github.com/rust-lang/crates.io-index",
                "license": "MIT/Apache-2.0",
            },
            {
                "name": "version_check",
                "version": "0.9.5",
                "source": "registry+https://github.com/rust-lang/crates.io-index",
                "license": "MIT/Apache-2.0",
            },
        ]
        checksums = {
            ("curve25519-dalek-derive", "0.1.1", "registry+https://github.com/rust-lang/crates.io-index"):
                "f46882e17999c6cc590af592290432be3bce0428cb0d5f8b6715e4dc7b383eb3",
            ("version_check", "0.9.5", "registry+https://github.com/rust-lang/crates.io-index"):
                "0b928f33d975fc6ad9f86c8f283853ad26bdd5b10b7f1542aa2fa15e2289105a",
        }
        with patch.object(check_cargo_licenses, "ROOT", Path("/repo")), patch.object(
            check_cargo_licenses, "WORKSPACES", (manifest,)
        ), patch.object(
            check_cargo_licenses, "metadata_for", return_value={"packages": packages}
        ), patch.object(
            check_cargo_licenses, "lock_checksums_for", return_value=checksums
        ):
            lines, failures = check_cargo_licenses.audit()

        report = "\n".join(lines)
        self.assertEqual(failures, [])
        self.assertIn("Policy failures: 0", report)
        self.assertIn("verified legacy declaration 'MIT/Apache-2.0'", report)
        self.assertIn("Cargo.lock checksum matched", report)
        self.assertIn("source_evidence=", report)
        self.assertIn("lock_checksum=", report)
        self.assertIn("LICENSE-MIT,LICENSE-APACHE", report)
        self.assertEqual(report.count("ALLOW"), 2)


if __name__ == "__main__":
    unittest.main()
