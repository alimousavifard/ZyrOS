# SPDX-License-Identifier: MIT OR Apache-2.0
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]


class LinkerBssAlignmentTests(unittest.TestCase):
    def test_bss_output_section_satisfies_64k_input_alignment(self) -> None:
        linker = (ROOT / "linker.ld").read_text(encoding="utf-8")
        self.assertIn(".bss ALIGN(64K) (NOLOAD)", linker)
        self.assertIn(
            'ASSERT((ADDR(.bss) & 0xffff) == 0,',
            linker,
        )
        self.assertIn("__zyros_bss_start = .;", linker)
        self.assertIn("__zyros_bss_end = .;", linker)

    def test_aligned_buddy_pool_is_explicitly_declared(self) -> None:
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text(
            encoding="utf-8"
        )
        self.assertIn("#[repr(C, align(65536))]", source)
        self.assertIn('static mut BUDDY_PAGE_TABLE_TEST_MEMORY:', source)
        self.assertIn('link_section = ".bss.zyros_buddy_page_table_test"', source)

    def test_elf_audit_checks_the_linked_buddy_pool_symbol(self) -> None:
        audit = (ROOT / "scripts/check-elf-segments.sh").read_text(encoding="utf-8")
        self.assertIn('nm_bin="${NM:-nm}"', audit)
        self.assertIn('BUDDY_PAGE_TABLE_TEST_MEMORY', audit)
        self.assertIn('"${buddy_pool_address: -4}"', audit)
        self.assertIn("64 KiB aligned", audit)


if __name__ == "__main__":
    unittest.main()
