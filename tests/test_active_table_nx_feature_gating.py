import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
FEATURE = '#[cfg(feature = "qemu-hhdm-nx-rollback-test")]'


class ActiveTableNxFeatureGatingTests(unittest.TestCase):
    def test_rollback_fault_constant_and_use_are_feature_gated(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        lines = source.splitlines()

        constant_line = next(
            index for index, line in enumerate(lines)
            if "const ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS" in line
        )
        self.assertEqual(lines[constant_line - 1].strip(), FEATURE)

        rollback_match_line = next(
            index for index, line in enumerate(lines)
            if "let active_table_nx_rollback_test_verified = match commit_active_table_hhdm_nx_transition(" in line
        )
        self.assertEqual(lines[rollback_match_line - 1].strip(), FEATURE)

        report_line = next(
            index for index, line in enumerate(lines)
            if line.strip() == "if active_table_nx_rollback_test_verified {"
        )
        self.assertEqual(lines[report_line - 1].strip(), FEATURE)

    def test_non_rollback_profiles_do_not_reference_rollback_only_constant(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        lines = source.splitlines()
        references = [
            index for index, line in enumerate(lines)
            if "ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS" in line
        ]
        self.assertEqual(len(references), 3)
        self.assertEqual(lines[references[0] - 1].strip(), FEATURE)
        self.assertIn(FEATURE, [line.strip() for line in lines[references[1] - 10:references[1]]])
        report_line = next(
            index for index, line in enumerate(lines)
            if line.strip() == "if active_table_nx_rollback_test_verified {"
        )
        self.assertEqual(lines[report_line - 1].strip(), FEATURE)
        self.assertGreater(references[2], report_line)

        self.assertNotIn(
            '#[cfg(not(feature = "qemu-hhdm-nx-rollback-test"))]\n'
            '    let active_table_nx_rollback_test_verified = false;',
            source,
        )

    def test_exception_profile_does_not_implicitly_enable_rollback_profile(self):
        cargo = (ROOT / "Cargo.toml").read_text()
        self.assertIn('qemu-exception-test = ["qemu-buddy-page-table-test"]', cargo)
        self.assertIn('qemu-hhdm-nx-rollback-test = ["qemu-buddy-page-table-test"]', cargo)
        self.assertNotIn(
            'qemu-exception-test = ["qemu-buddy-page-table-test", "qemu-hhdm-nx-rollback-test"]',
            cargo,
        )


if __name__ == "__main__":
    unittest.main()
