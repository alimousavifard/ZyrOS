#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for stable project numbering and engineering policy."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
STANDARDS = ROOT / "docs" / "ENGINEERING_STANDARDS.md"
WBS = ROOT / "docs" / "WORK_BREAKDOWN_STRUCTURE.md"
DOC_INDEX = ROOT / "docs" / "README.md"
ADR = ROOT / "docs" / "decisions" / "ADR-042-modular-acpi-table-snapshots.md"


class EngineeringGovernanceTests(unittest.TestCase):
    def test_standards_define_wbs_semver_and_modularity(self) -> None:
        source = STANDARDS.read_text(encoding="utf-8")
        for expected in (
            "ISO 21511:2026",
            "ISO/IEC/IEEE 42010:2022",
            "ISO/IEC/IEEE 12207:2026",
            "ISO/IEC 25010:2023",
            "Semantic Versioning 2.0.0",
            "MAJOR.MINOR.PATCH",
            "100% rule",
            "Avoid both monoliths and over-fragmentation",
        ):
            self.assertIn(expected, source)

    def test_wbs_identifiers_are_unique_and_acpi_work_is_mapped(self) -> None:
        source = WBS.read_text(encoding="utf-8")
        active = source.split("## 9. Active work-package dictionary", 1)[1]
        row_identifiers = re.findall(
            r"^\|\s*`(ZYR(?:\.\d{2,3}){1,5}(?:-WP\d{2}|-T\d{3})?)`\s*\|",
            active,
            re.MULTILINE,
        )
        heading_identifiers = re.findall(
            r"^###\s+`(ZYR(?:\.\d{2,3}){1,5}(?:-WP\d{2}|-T\d{3})?)`",
            active,
            re.MULTILINE,
        )
        self.assertTrue(row_identifiers)
        self.assertEqual(len(row_identifiers), len(set(row_identifiers)))
        self.assertEqual(len(heading_identifiers), len(set(heading_identifiers)))
        # A package may appear once in its parent summary table and once as
        # the heading of its detailed decomposition; these are not duplicate
        # WBS declarations. Uniqueness is enforced within each declaration form.
        self.assertIn("ZYR.02.01.01.003", source)
        self.assertIn("B2.0B.2", source)
        self.assertIn("ZYR.02.01.01.003-T009", source)
        self.assertIn("ZYR.02.01.01.004", source)
        self.assertIn("ZYR.02.01.01.004-WP04", source)
        self.assertIn("ZYR.02.01.01.004-T014", source)

    def test_docs_index_and_adr_link_the_governance(self) -> None:
        index = DOC_INDEX.read_text(encoding="utf-8")
        adr = ADR.read_text(encoding="utf-8")
        self.assertIn("ENGINEERING_STANDARDS.md", index)
        self.assertIn("WORK_BREAKDOWN_STRUCTURE.md", index)
        self.assertIn("ZYR.02.01.01.003", adr)
        self.assertIn("Accepted — exact-commit GitHub Actions Run `49159012712`", adr)
        adr_index = (ROOT / "docs" / "decisions" / "README.md").read_text(encoding="utf-8")
        self.assertIn("ADR-043-pat-and-detached-mmio-mapping.md", adr_index)


if __name__ == "__main__":
    unittest.main()
