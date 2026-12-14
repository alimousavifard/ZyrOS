import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ActiveTableAliasTopologyDiagnosticTests(unittest.TestCase):
    def test_complete_alias_inventory_runs_before_active_transaction_planner(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        diagnostic = source.index(
            "    report_active_table_alias_topology(\n",
            source.index("pub fn run("),
        )
        planner = source.index(
            "    let active_transaction_plan = match active_apic_transaction::prepare_active_transaction_plan(",
            diagnostic,
        )
        self.assertLess(diagnostic, planner)
        self.assertIn("refreshed_active_page_table_frames", source[diagnostic:planner])
        self.assertIn("physical_alias_records", source[diagnostic:planner])

    def test_diagnostic_reports_leaf_pte_slot_and_effective_alias_permissions(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        start = source.index("fn report_active_table_alias_topology(")
        end = source.index("fn align_up(", start)
        diagnostic = source[start:end]
        for expected in (
            "collect_physical_aliases",
            "alias.page_size_bytes()",
            "alias.table_physical_address()",
            "alias.entry_index()",
            "alias.raw_entry()",
            "alias.permissions()",
            "alias_virtual_for_frame",
            "duplicate_pte_slot",
            "[APIC-TABLE-ALIAS-SUMMARY]",
            "large_executable",
            "non_hhdm_executable",
        ):
            self.assertIn(expected, diagnostic)

    def test_diagnostic_is_read_only_and_fails_closed_on_incomplete_inventory(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        start = source.index("fn report_active_table_alias_topology(")
        end = source.index("fn align_up(", start)
        diagnostic = source[start:end]
        self.assertIn("complete active page-table physical-alias inventory failed", diagnostic)
        self.assertIn("frame_hhdm_aliases != 1", diagnostic)
        self.assertIn("mutation=0 tlb_invalidations=0 status=complete", diagnostic)
        self.assertNotIn("write_volatile", diagnostic)
        self.assertNotIn("execute_local", diagnostic)
        self.assertNotIn("plan_invalidation", diagnostic)


if __name__ == "__main__":
    unittest.main()
