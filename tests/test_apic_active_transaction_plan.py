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
            "inspect_active_apic_paths(active, direct_map, window, active_tables)",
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

    def test_retained_ownership_parser_normalizes_carriage_returns(self):
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn('gsub(/\\r/, "", $i);', script)
        self.assertNotIn('gsub(/\\\\r/, "", $i);', script)
        normalize_at = script.index('gsub(/\\r/, "", $i);')
        split_at = script.index("split($i, pair, \"=\");", normalize_at)
        self.assertLess(normalize_at, split_at)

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

    def test_a22202a_models_exact_parent_path_and_full_cpu_state_read_only(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        apic = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        for expected in (
            "struct PageTableParentSlot",
            "struct PageTablePathPlan",
            "raw_entry: u64",
            "inspect_active_apic_paths",
            "inspect_page_table_path",
            "verify_empty_leaf_slot",
            "first_missing_level",
            "missing_table_levels",
            "first_missing_parent",
            "target_missing_parent_table",
            "target_missing_parent_index",
            "paging_levels",
            "leading_guard_missing_parent_table",
            "leading_guard_missing_level_mask",
            "PagingCpuState::capture()",
            ".validate()",
            "paging_before.nx_enabled()",
            "candidate.current_apic_base_matches",
            "PagingCpuStateChanged",
            "ApicBaseSnapshotChanged",
        ):
            self.assertIn(expected, source)
        self.assertIn("ApicBaseSnapshot::capture", apic)
        self.assertIn("current_apic_base_matches", apic)

        for forbidden in (
            r"write_volatile", r"execute_local", r"map_mmio_4k",
            r"rdmsr", r"wrmsr", r"asm!\s*\(", r"alloc::", r"\bVec\b",
        ):
            self.assertIsNone(re.search(forbidden, source, re.IGNORECASE))

    def test_a22202a_qemu_marker_requires_exact_target_and_guard_path_evidence(self):
        experiment = (ROOT / "src/boot/orchestrator/buddy_experiment.rs").read_text()
        for field in (
            "paging_levels", "target_path_entries", "target_first_missing_level",
            "target_missing_level_mask", "target_missing_parent_table",
            "target_missing_parent_index", "target_leaf_table_present",
            "target_leaf_index_first", "target_leaf_index_last",
            "trailing_guard_leaf_index", "leading_guard_path_entries",
            "leading_guard_first_missing_level", "leading_guard_missing_level_mask",
            "leading_guard_missing_parent_table",
            "leading_guard_missing_parent_index", "leading_guard_leaf_table_present",
            "leading_guard_leaf_index", "paging_state_verified", "nxe_enabled",
            "apic_base_verified",
        ):
            self.assertIn(f'" {field}="', experiment)

        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn('values["target_missing_parent_table"]', script)
        self.assertIn('values["leading_guard_leaf_index"]', script)
        self.assertIn("TARGET_LEAF_INDEX_LAST != ACTIVE_PAGE_COUNT - 1", script)
        self.assertIn("ACTIVE_MISSING_TABLES != TARGET_FIRST_MISSING_LEVEL - 1", script)
        self.assertIn("EXPECTED_TARGET_MISSING_LEVEL_MASK", script)
        self.assertIn("EXPECTED_LEADING_MISSING_LEVEL_MASK", script)
        self.assertIn("paging_state_verified=1 nxe_enabled=1 apic_base_verified=1", script)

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


    def test_a22202b_builds_only_the_missing_offline_suffix(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        for expected in (
            "build_offline_apic_subtree",
            "prepare_active_transaction(",
            "OfflineFrameCountMismatch",
            "OfflineFrameHhdmMismatch",
            "OfflineFrameHhdmNotWritable",
            "OfflineFrameHhdmUserAccessible",
            "OfflineFrameHhdmExecutable",
            "OfflineTableNotZero",
            "first_missing_parent",
            "missing_table_levels",
            "audit.pat_index().leaf_flags_4k()",
            "PatMemoryType::Uncacheable",
            "PAGE_TABLE_ENTRY_COUNT",
            "view.write_u64",
            ".read_u64(",
            "OfflineActivePathChanged",
            "active_parent_unchanged: first_missing_parent.raw_entry == 0",
        ):
            self.assertIn(expected, source)

        planner = source.split("fn prepare_active_transaction(", 1)[1].split(
            "/// Prepare a bounded active-root transaction plan", 1
        )[0]
        for forbidden in (
            r"write_u64",
            r"write_volatile",
            r"execute_local",
            r"map_mmio_4k",
            r"wrmsr",
            r"asm!\s*\(",
            r"alloc::",
            r"\bVec\b",
        ):
            self.assertIsNone(re.search(forbidden, planner, re.IGNORECASE))

        builder = source.split("pub(crate) fn build_offline_apic_subtree", 1)[1].split(
            "fn page_table_index", 1
        )[0]
        self.assertIn("direct_map.view_frame(frame)", builder)
        self.assertIn("RetainedOfflineApicSubtree", source)
        self.assertIn("into_frame_slots(self)", source)
        self.assertIn("Ok(RetainedOfflineApicSubtree { report, frames })", builder)
        self.assertIn("view.write_u64", builder)
        self.assertIn(".read_u64(", builder)
        self.assertNotIn("mapped_page_entries", builder)
        for forbidden in (
            r"write_volatile",
            r"execute_local",
            r"map_mmio_4k",
            r"rdmsr",
            r"wrmsr",
            r"asm!\s*\(",
            r"alloc::",
            r"\bVec\b",
        ):
            self.assertIsNone(re.search(forbidden, builder, re.IGNORECASE))

        buddy = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        self.assertIn("retained.report()", buddy)
        self.assertIn("retained.into_frame_slots()", buddy)
        self.assertIn("retained.frame_tokens_complete()", buddy)
        self.assertIn("apic_retained_frame_tokens_verified", buddy)
        self.assertIn("frame_tokens_complete(&self)", source)
        self.assertIn("frames_for_cleanup", buddy)
        for expected in (
            "build_offline_apic_subtree(",
            "buddy_apic_offline_subtree_build_attempted",
            "buddy_apic_offline_subtree_frames_cleared",
            "free_frame_workspace(",
            "apic_active_plan_frames_cleared",
        ):
            self.assertIn(expected, buddy)

        experiment = (ROOT / "src/boot/orchestrator/buddy_experiment.rs").read_text()
        self.assertIn("[APIC-ACTIVE-SUBTREE]", experiment)
        self.assertIn("[APIC-RETAINED-OWNERSHIP]", experiment)
        self.assertIn(
            "active_root_pte_writes=0 tlb_invalidations=0 mmio_dereferences=0",
            experiment,
        )

        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn("[APIC-RETAINED-OWNERSHIP]", script)
        self.assertIn("RETAINED_TOKENS_VERIFIED != 1", script)
        self.assertIn("ZYROS_APIC_OFFLINE_SUBTREE_PASSED", script)
        self.assertIn("[APIC-ACTIVE-SUBTREE]", script)
        self.assertIn("SUBTREE_FRAMES != ACTIVE_MISSING_TABLES", script)
        self.assertIn("SUBTREE_PARENT_INDEX != TARGET_MISSING_PARENT_INDEX", script)
        self.assertIn("SUBTREE_LEAVES != ACTIVE_PAGE_COUNT", script)
        self.assertIn("SUBTREE_ACTIVE_WRITES != 0", script)
        self.assertIn("Production QEMU profile unexpectedly included", script)

    def test_qemu_requires_plan_marker_and_forbids_it_in_normal_boot(self):
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertIn("ZYROS_APIC_ACTIVE_TRANSACTION_PLAN_PASSED", script)
        self.assertIn("ZYROS_APIC_OFFLINE_SUBTREE_PASSED", script)
        self.assertIn("[APIC-ACTIVE-TXN-PLAN]", script)
        self.assertIn("[APIC-ACTIVE-SUBTREE]", script)
        self.assertIn("active_root_unchanged=1 interrupts_disabled=1 software_pte_writes=0 tlb_invalidations=0", script)
        normal_branch = script.split("else\n  if grep", 1)[1].split("\n  fi", 1)[0]
        self.assertIn("ZYROS_APIC_OFFLINE_SUBTREE_PASSED", normal_branch)
        self.assertIn("[APIC-ACTIVE-SUBTREE]", normal_branch)
        self.assertIn("Production QEMU profile unexpectedly included", script)


if __name__ == "__main__":
    unittest.main()
