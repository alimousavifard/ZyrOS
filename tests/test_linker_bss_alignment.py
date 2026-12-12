# SPDX-License-Identifier: MIT OR Apache-2.0
from pathlib import Path
import os
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class LinkerBssAlignmentTests(unittest.TestCase):
    def test_bss_output_section_satisfies_64k_input_alignment(self) -> None:
        linker = (ROOT / "linker.ld").read_text(encoding="utf-8")
        self.assertIn(".bss ALIGN(64K) (NOLOAD)", linker)
        self.assertIn('ASSERT((ADDR(.bss) & 0xffff) == 0,', linker)
        self.assertIn("__zyros_bss_start = .;", linker)
        self.assertIn("__zyros_bss_end = .;", linker)

    def test_aligned_buddy_pool_is_explicitly_declared(self) -> None:
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text(
            encoding="utf-8"
        )
        self.assertIn("#[repr(C, align(65536))]", source)
        self.assertIn("static mut BUDDY_PAGE_TABLE_TEST_MEMORY:", source)
        self.assertIn('link_section = ".bss.zyros_buddy_page_table_test"', source)

    def test_elf_audit_checks_the_linked_buddy_pool_symbol(self) -> None:
        audit = (ROOT / "scripts/check-elf-segments.sh").read_text(encoding="utf-8")
        self.assertIn('nm_bin="${NM:-nm}"', audit)
        self.assertIn('expect_buddy_validation="${ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST:-0}"', audit)
        self.assertIn('index($0, "BUDDY_PAGE_TABLE_TEST_MEMORY")', audit)
        self.assertNotIn("$NF ==", audit)
        self.assertIn('"${buddy_pool_address: -4}"', audit)
        self.assertIn("Production ELF excludes the QEMU-only Buddy page-table test pool", audit)
        self.assertIn("Buddy page-table validation pool is 64 KiB aligned", audit)

    def test_production_elf_audit_accepts_absent_validation_pool(self) -> None:
        audit = ROOT / "scripts/check-elf-segments.sh"
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            elf = temp / "kernel.elf"
            elf.write_bytes(b"synthetic ELF placeholder")

            nm = temp / "nm"
            nm.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            nm.chmod(0o755)

            readelf = temp / "readelf"
            readelf.write_text(
                "#!/bin/sh\n"
                "cat <<'EOF'\n"
                "  LOAD 0x000000 0xffffffff80000000 0xffffffff80000000\n"
                "       0x1000 0x1000 R E 0x1000\n"
                "EOF\n",
                encoding="utf-8",
            )
            readelf.chmod(0o755)

            env = os.environ.copy()
            env["NM"] = str(nm)
            env["READELF"] = str(readelf)
            env.pop("ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST", None)
            result = subprocess.run(
                ["bash", str(audit), str(elf)],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                env=env,
                check=False,
            )
            self.assertEqual(result.returncode, 0, result.stdout)
            self.assertIn("Production ELF excludes the QEMU-only Buddy page-table test pool", result.stdout)

    def test_production_elf_audit_rejects_validation_pool_symbol(self) -> None:
        audit = ROOT / "scripts/check-elf-segments.sh"
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            elf = temp / "kernel.elf"
            elf.write_bytes(b"synthetic ELF placeholder")

            nm = temp / "nm"
            nm.write_text(
                "#!/bin/sh\n"
                "printf '%s\n' 'ffffffff80010000 B zyros_kernel::buddy_page_table::BUDDY_PAGE_TABLE_TEST_MEMORY'\n",
                encoding="utf-8",
            )
            nm.chmod(0o755)

            readelf = temp / "readelf"
            readelf.write_text(
                "#!/bin/sh\n"
                "cat <<'EOF'\n"
                "  LOAD 0x000000 0xffffffff80000000 0xffffffff80000000\n"
                "       0x1000 0x1000 R E 0x1000\n"
                "EOF\n",
                encoding="utf-8",
            )
            readelf.chmod(0o755)

            env = os.environ.copy()
            env["NM"] = str(nm)
            env["READELF"] = str(readelf)
            env.pop("ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST", None)
            result = subprocess.run(
                ["bash", str(audit), str(elf)],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                env=env,
                check=False,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("Production ELF unexpectedly contains", result.stdout)

    def test_elf_audit_rejects_misaligned_buddy_pool_symbol(self) -> None:
        audit = ROOT / "scripts/check-elf-segments.sh"
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            elf = temp / "kernel.elf"
            elf.write_bytes(b"synthetic ELF placeholder")

            nm = temp / "nm"
            nm.write_text(
                "#!/bin/sh\n"
                "printf '%s\n' "
                "'ffffffff80061000 b zyros_kernel::arch::x86_64::buddy_page_table::BUDDY_PAGE_TABLE_TEST_MEMORY'\n",
                encoding="utf-8",
            )
            nm.chmod(0o755)

            readelf = temp / "readelf"
            readelf.write_text("#!/bin/sh\nexit 99\n", encoding="utf-8")
            readelf.chmod(0o755)

            env = os.environ.copy()
            env["NM"] = str(nm)
            env["READELF"] = str(readelf)
            env["ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST"] = "1"
            result = subprocess.run(
                ["bash", str(audit), str(elf)],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                env=env,
                check=False,
            )

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("not 64 KiB aligned", result.stdout)

    def test_elf_audit_accepts_fully_qualified_demangled_rust_symbol(self) -> None:
        audit = ROOT / "scripts/check-elf-segments.sh"
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            elf = temp / "kernel.elf"
            elf.write_bytes(b"synthetic ELF placeholder")

            nm = temp / "nm"
            nm.write_text(
                "#!/bin/sh\n"
                "printf '%s\n' "
                "'ffffffff80060000 b zyros_kernel::arch::x86_64::buddy_page_table::BUDDY_PAGE_TABLE_TEST_MEMORY'\n",
                encoding="utf-8",
            )
            nm.chmod(0o755)

            readelf = temp / "readelf"
            readelf.write_text(
                "#!/bin/sh\n"
                "cat <<'EOF'\n"
                "  LOAD 0x000000 0xffffffff80000000 0xffffffff80000000\n"
                "       0x1000 0x1000 R E 0x1000\n"
                "  LOAD 0x001000 0xffffffff80060000 0xffffffff80060000\n"
                "       0x1000 0x2000 RW 0x10000\n"
                "EOF\n",
                encoding="utf-8",
            )
            readelf.chmod(0o755)

            env = os.environ.copy()
            env["NM"] = str(nm)
            env["READELF"] = str(readelf)
            env["ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST"] = "1"
            result = subprocess.run(
                ["bash", str(audit), str(elf)],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                env=env,
                check=False,
            )

            self.assertEqual(result.returncode, 0, result.stdout)
            self.assertIn("Buddy page-table validation pool is 64 KiB aligned", result.stdout)
            self.assertIn("No writable+executable PT_LOAD", result.stdout)


if __name__ == "__main__":
    unittest.main()
