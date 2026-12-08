#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Unit tests for the fail-closed SPDX dependency license policy."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

from license_policy import (  # noqa: E402
    SPDXParseError,
    expression_is_allowed,
    parse_spdx,
    resolve_package_license,
)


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


    def test_legacy_curve25519_declaration_requires_exact_lock_identity(self) -> None:
        package = {
            "name": "curve25519-dalek-derive",
            "version": "0.1.1",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "license": "MIT/Apache-2.0",
        }
        checksum = "f46882e17999c6cc590af592290432be3bce0428cb0d5f8b6715e4dc7b383eb3"
        normalized, override = resolve_package_license(package, checksum)
        self.assertEqual(normalized, "MIT OR Apache-2.0")
        self.assertIsNotNone(override)

        normalized, override = resolve_package_license(package, "0" * 64)
        self.assertEqual(normalized, "MIT/Apache-2.0")
        self.assertIsNone(override)

    def test_legacy_version_check_declaration_requires_exact_lock_identity(self) -> None:
        package = {
            "name": "version_check",
            "version": "0.9.5",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "license": "MIT/Apache-2.0",
        }
        checksum = "0b928f33d975fc6ad9f86c8f283853ad26bdd5b10b7f1542aa2fa15e2289105a"
        normalized, override = resolve_package_license(package, checksum)
        self.assertEqual(normalized, "MIT OR Apache-2.0")
        self.assertIsNotNone(override)

    def test_legacy_override_does_not_apply_to_other_versions_or_sources(self) -> None:
        package = {
            "name": "version_check",
            "version": "0.9.6",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "license": "MIT/Apache-2.0",
        }
        checksum = "0b928f33d975fc6ad9f86c8f283853ad26bdd5b10b7f1542aa2fa15e2289105a"
        normalized, override = resolve_package_license(package, checksum)
        self.assertEqual(normalized, "MIT/Apache-2.0")
        self.assertIsNone(override)

        package["version"] = "0.9.5"
        package["source"] = "git+https://example.invalid/version_check"
        normalized, override = resolve_package_license(package, checksum)
        self.assertEqual(normalized, "MIT/Apache-2.0")
        self.assertIsNone(override)

    def test_legacy_slash_not_accepted_as_global_spdx_alias(self) -> None:
        self.assertFalse(expression_is_allowed("MIT/Apache-2.0"))
        self.assertFalse(expression_is_allowed("GPL-3.0/MIT"))


    def test_legacy_override_requires_exact_original_declaration(self) -> None:
        package = {
            "name": "version_check",
            "version": "0.9.5",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "license": "MIT / Apache-2.0",
        }
        checksum = "0b928f33d975fc6ad9f86c8f283853ad26bdd5b10b7f1542aa2fa15e2289105a"
        normalized, override = resolve_package_license(package, checksum)
        self.assertEqual(normalized, "MIT / Apache-2.0")
        self.assertIsNone(override)


if __name__ == "__main__":
    unittest.main()
