#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for CR3 rollback serial diagnostics."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"


class BootDiagnosticTests(unittest.TestCase):
    def test_cr3_resume_diagnostics_use_real_line_terminators(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        start = source.index("root_verified=1 kernel_translation_verified=1")
        end = source.index("ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED", start)
        diagnostic_block = source[start:end]
        self.assertEqual(diagnostic_block.count(r"status=verified\r\n"), 2)
        self.assertNotIn(r"status=verified\\r\\n", diagnostic_block)

    def test_cr3_retention_failure_marker_is_emitted_once(self) -> None:
        source = ORCHESTRATOR.read_text(encoding="utf-8")
        marker = "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED"
        self.assertEqual(source.count(marker), 1)


if __name__ == "__main__":
    unittest.main()
