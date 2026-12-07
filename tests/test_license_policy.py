#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Unit tests for the fail-closed SPDX dependency license policy."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

from license_policy import SPDXParseError, expression_is_allowed, parse_spdx  # noqa: E402


class LicensePolicyTests(unittest.TestCase):
    def test_project_dual_license_is_allowed(self) -> None:
        self.assertTrue(expression_is_allowed("MIT OR Apache-2.0"))

    def test_permissive_and_expression_requires_both_licenses(self) -> None:
        self.assertTrue(expression_is_allowed("BSD-3-Clause AND MIT"))
        self.assertFalse(expression_is_allowed("MIT AND GPL-3.0-only"))

    def test_or_expression_accepts_a_permissive_choice(self) -> None:
        self.assertTrue(expression_is_allowed("MIT OR GPL-3.0-only"))

    def test_parentheses_are_respected(self) -> None:
        self.assertTrue(expression_is_allowed("(MIT OR Apache-2.0) AND BSD-3-Clause"))
        self.assertFalse(expression_is_allowed("(MIT OR GPL-3.0-only) AND AGPL-3.0-only"))

    def test_allowed_license_exception(self) -> None:
        self.assertTrue(expression_is_allowed("MIT WITH Classpath-exception-2.0"))
        self.assertFalse(expression_is_allowed("MIT WITH Unknown-exception"))

    def test_copyleft_or_unknown_license_is_not_accepted_alone(self) -> None:
        self.assertFalse(expression_is_allowed("GPL-3.0-only"))
        self.assertFalse(expression_is_allowed("LicenseRef-Private"))

    def test_malformed_expression_fails_closed(self) -> None:
        self.assertFalse(expression_is_allowed("MIT OR"))
        with self.assertRaises(SPDXParseError):
            parse_spdx("MIT AND (Apache-2.0")


if __name__ == "__main__":
    unittest.main()
