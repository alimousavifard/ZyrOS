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
        end = source.index(
            "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\nstruct ActiveTableNxTransitionSummary",
            start,
        )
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


    def test_active_table_nx_transaction_requires_exact_unique_4k_hhdm_leaves(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        start = source.index("fn collect_active_table_nx_snapshots(")
        end = source.index("fn audit_active_table_nx_aliases(", start)
        collector = source[start:end]
        for expected in (
            "MAX_ACTIVE_TABLE_NX_FRAMES",
            "alias_count != 1",
            "alias.page_size_bytes() != PAGE_BYTES",
            "!permissions.is_writable()",
            "permissions.is_user_accessible()",
            "!permissions.is_executable()",
            "candidate.level() == 1",
            "entry_translation.physical_address().value() != entry_physical_address",
            "previous.entry_physical_address == entry_physical_address",
        ):
            self.assertIn(expected, collector)

    def test_active_table_nx_plans_before_writes_and_rolls_back_preserving_ad_bits(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        start = source.index("fn commit_active_table_hhdm_nx_transition(")
        end = source.index("fn align_up(", start)
        transaction = source[start:end]
        self.assertLess(
            transaction.index("hhdm_nx_invalidation_plan("),
            transaction.index("update_active_table_pte_atomic_at("),
        )
        self.assertIn("rollback_active_table_nx_transaction(", transaction)
        self.assertIn("pte_cas_retries", transaction)
        self.assertNotIn("write_volatile", transaction)
        rollback_start = source.index("fn rollback_active_table_nx_transaction(")
        rollback_end = source.index("fn commit_active_table_hhdm_nx_transition(", rollback_start)
        rollback = source[rollback_start:rollback_end]
        self.assertIn("snapshot.original_entry & !HARDWARE_UPDATED_PTE_BITS", rollback)
        self.assertIn("update_active_table_pte_atomic_at(", rollback)
        self.assertNotIn("write_volatile", rollback)
        self.assertIn("tlb::execute_local(plan)", rollback)
        self.assertIn("audit_active_table_nx_aliases(", rollback)

    def test_active_table_nx_uses_global_safe_local_invlpg_and_bounded_stack_storage(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        self.assertIn("const MAX_ACTIVE_TABLE_NX_FRAMES: usize = 16;", source)
        start = source.index("fn hhdm_nx_invalidation_plan(")
        end = source.index("fn rollback_hhdm_nx_transaction(", start)
        planner = source[start:end]
        self.assertIn("include_global: true", planner)
        self.assertIn("TlbInvalidationStrategy::InvlpgCurrentPage", planner)
        start = source.index("fn commit_active_table_hhdm_nx_transition(")
        end = source.index("fn align_up(", start)
        transaction = source[start:end]
        self.assertIn("[NxPteSnapshot::EMPTY; MAX_ACTIVE_TABLE_NX_FRAMES]", transaction)
        self.assertIn("[Option<TlbInvalidationPlan>; MAX_ACTIVE_TABLE_NX_FRAMES]", transaction)
        self.assertNotIn("static mut", transaction)
        qemu_script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn("-smp 1", qemu_script)

    def test_active_table_nx_commits_before_apic_planner_and_rollback_is_qemu_only(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        run_start = source.index("pub fn run(")
        diagnostic = source.index("report_active_table_alias_topology(\n", run_start)
        nx_commit = source.index("let active_table_nx_transition = commit_active_table_hhdm_nx_transition(", diagnostic)
        planner = source.index("let active_transaction_plan = match active_apic_transaction::prepare_active_transaction_plan(", nx_commit)
        self.assertLess(diagnostic, nx_commit)
        self.assertLess(nx_commit, planner)
        self.assertIn('#[cfg(feature = "qemu-hhdm-nx-rollback-test")]', source[diagnostic:nx_commit])
        module = (ROOT / "src/arch/x86_64/mod.rs").read_text()
        self.assertIn('#[cfg(feature = "qemu-buddy-page-table-test")]\npub mod buddy_page_table;', module)

    def test_diagnostic_is_read_only_and_fails_closed_on_incomplete_inventory(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        start = source.index("fn report_active_table_alias_topology(")
        end = source.index(
            "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\nstruct ActiveTableNxTransitionSummary",
            start,
        )
        diagnostic = source[start:end]
        self.assertIn("complete active page-table physical-alias inventory failed", diagnostic)
        self.assertIn("frame_hhdm_aliases != 1", diagnostic)
        self.assertIn("mutation=0 tlb_invalidations=0 status=complete", diagnostic)
        self.assertNotIn("write_volatile", diagnostic)
        self.assertNotIn("execute_local", diagnostic)
        self.assertNotIn("plan_invalidation", diagnostic)


if __name__ == "__main__":
    unittest.main()
