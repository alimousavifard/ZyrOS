import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicActiveTransactionPlanTests(unittest.TestCase):
    def test_planner_is_validation_feature_only(self):
        interrupts = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        self.assertRegex(
            interrupts,
            r'#\[cfg\(feature = "qemu-buddy-page-table-test"\)\]\s*pub mod active_apic_transaction;',
        )

    def test_planner_requires_fresh_inventory_pat_and_zero_aliases(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        apic = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        for expected in (
            "inventory_table_frames(active_table_storage)",
            "audit_active_table_hhdm(active, direct_map, active_tables)",
            "refresh_active_evidence(active, active_tables, &mut alias_storage)",
            "required_target_table_frames(active, direct_map, window, active_tables)",
            "TlbCpuState::capture()",
            "activation::interrupts_enabled()",
        ):
            self.assertIn(expected, source)
        self.assertIn("capture_pat_snapshot", apic)
        self.assertIn("if alias_count != 0", apic)
        self.assertIn("PreexistingActiveAlias", apic)

    def test_planner_builds_current_page_invlpg_plans_without_executing(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        self.assertIn("TlbInvalidationRequest::Page", source)
        self.assertIn("include_global: true", source)
        self.assertIn("TlbInvalidationStrategy::InvlpgCurrentPage", source)
        self.assertIn("let mut plans: [Option<TlbInvalidationPlan>; MAX_APIC_TLB_PLAN_COUNT]", source)
        for forbidden in (
            r"write_volatile", r"execute_local", r"map_mmio_4k", r"rdmsr", r"wrmsr", r"asm!\s*\(", r"alloc::", r"\bVec\b",
        ):
            self.assertIsNone(re.search(forbidden, source, re.IGNORECASE))

    def test_planner_includes_both_guard_pages_in_the_bounded_invlpg_plan(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        for expected in (
            "const APIC_GUARD_PAGE_COUNT: usize = 2",
            "const MAX_APIC_TLB_PLAN_COUNT: usize = MAX_APIC_MMIO_PAGES + APIC_GUARD_PAGE_COUNT",
            ".checked_add(APIC_GUARD_PAGE_COUNT)",
            "window.leading_guard()",
            "window.trailing_guard()",
            "guard_page_count: APIC_GUARD_PAGE_COUNT as u8",
            "tlb_plan_count: u8::try_from(plan_count)",
            "append_current_page_invlpg_plan",
        ):
            self.assertIn(expected, source)

        experiment = (ROOT / "src/boot/orchestrator/buddy_experiment.rs").read_text()
        self.assertIn('" guard_pages="', experiment)
        self.assertIn("active_plan.guard_page_count()", experiment)

        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertRegex(
            script,
            r"pages=\[1-9\] guard_pages=2 active_tables=.*tlb_plans=\(\[3-9\]\|1\[01\]\)",
        )
        self.assertIn(
            "ACTIVE_TLB_PLAN_COUNT != ACTIVE_PAGE_COUNT + ACTIVE_GUARD_PAGE_COUNT",
            script,
        )

    def test_parent_path_and_leaf_slots_fail_closed(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        for expected in (
            "entry & PRESENT == 0",
            "entry != 0",
            "entry & HUGE_PAGE != 0",
            "entry & WRITABLE == 0",
            "entry & USER_ACCESSIBLE != 0",
            "TargetLeafAlreadyOccupied",
            "record.level() == level - 1",
        ):
            self.assertIn(expected, source)

    def test_buddy_allocates_exact_bounded_frames_zeroes_and_releases(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        for expected in (
            "MAX_ACTIVE_TRANSACTION_TABLE_FRAMES: usize = 4",
            "active_transaction_plan.required_table_frames()",
            "provider.zero_frame(direct_map, frame)",
            "free_frame_workspace(",
            "active_transaction_frames[..required_active_table_frames]",
            "final_accounting.free_frames() != ZONE_FRAME_COUNT",
        ):
            self.assertIn(expected, source)

    def test_qemu_requires_plan_marker_and_forbids_it_in_normal_boot(self):
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn("ZYROS_APIC_ACTIVE_TRANSACTION_PLAN_PASSED", script)
        self.assertIn("[APIC-ACTIVE-TXN-PLAN]", script)
        self.assertIn("active_root_unchanged=1 interrupts_disabled=1 software_pte_writes=0 tlb_invalidations=0", script)
        self.assertIn("Production QEMU profile unexpectedly included", script)


if __name__ == "__main__":
    unittest.main()
