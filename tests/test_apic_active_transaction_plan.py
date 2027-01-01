import pathlib
import re
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicActiveTransactionPlanTests(unittest.TestCase):
    def test_planner_is_validation_feature_only(self):
        # GATE-02a: the module also compiles in normal boot for
        # its calibration/audit submodules, with the transaction
        # body dead-code-allowed (LTO-stripped); the planner entry
        # points are still only called from the Buddy experiment.
        interrupts = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        self.assertIn("pub mod active_apic_transaction;", interrupts)
        self.assertIn("allow(dead_code)", interrupts)
        runtime = (ROOT / "src/boot/orchestrator/runtime.rs").read_text()
        self.assertNotIn("prepare_active_transaction_plan", runtime)
        self.assertNotIn("build_offline_apic_subtree", runtime)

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
        # The retained experiment has one separate executor. Planning
        # and read-only path inspection remain free of instruction calls.
        before, tail = source.split("fn invalidate_private_window(", 1)
        executor, after = tail.split("fn prepare_once(", 1)
        self.assertEqual(executor.count("tlb::execute_local("), 1)
        self.assertNotIn("execute_local", before + after)
        for forbidden in (
            r"write_volatile", r"map_mmio_4k", r"rdmsr", r"wrmsr", r"asm!\s*\(", r"alloc::", r"\bVec\b",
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

    def run_ownership_gate(self, log, frames=3, levels=4, plans=4, parent_index=508):
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        gate = script.split("  # Reconcile the prefix probes", 1)[1].split(
            "  ACTIVE_SUBTREE_LINE=", 1
        )[0]
        harness = (
            "set -euo pipefail\nSERIAL_LOG=/dev/stdin\n"
            "ACTIVE_MISSING_TABLES=$1\nACTIVE_PAGING_LEVELS=$2\nACTIVE_TLB_PLAN_COUNT=$3\n"
            "TARGET_FIRST_MISSING_LEVEL=$((ACTIVE_MISSING_TABLES + 1))\nTARGET_MISSING_PARENT_INDEX=$4\n"
            + gate[gate.index("  if ! awk"):]
        )
        return subprocess.run(
            ["bash", "-c", harness, "_", str(frames), str(levels), str(plans), str(parent_index)],
            input=log.encode(), capture_output=True, timeout=5,
        )

    @staticmethod
    def ownership_log(frames=3, levels=4, plans=4):
        releases = frames * (frames - 1) // 2
        events = levels + 1 + frames + releases
        return (
            f"[APIC-RETAINED-PREFLIGHT] frames={frames} entries_checked={frames * 512} "
            f"tlb_plans={plans} post_tlb_plans={plans} gap_rejected=1 swap_rejected=1 "
            "active_root_pte_writes=0 tlb_invalidations=0 status=passed\n"
            f"[APIC-PARENT-CAS-PROBE] parent_level={frames + 1} parent_index=508 "
            f"parent_aliases=1 parent_edges={levels - frames - 1} "
            f"conflicts_rejected=7 held_tokens={frames} blocked_returns=3 recovery_blocks=3 "
            f"linked_allocated={frames} linked_free={16 - frames} linked_entries={frames * 512} "
            f"atomic_leaves={plans - 2} simulated_accessed_retries=1 detach_conflicts=8 local_unlinks=1 "
            "local_installs=1 live_zero_cas=1 active_root_pte_writes=1 active_publications=0 "
            f"pre_invlpg={plans} linked_invlpg={plans} "
            f"detached_invlpg={plans} window_unmapped=1 tlb_invalidations={3 * plans} status=passed\n"
            f"[APIC-RETAINED-ABORT] frames_cleared={frames} zero_entries={frames * 512} "
            f"frames_released={frames} free_frames=16 conflict_rejected=1 atomic_parent_zero=1 bad_slots_rejected=2 "
            "active_root_pte_writes=0 tlb_invalidations=0 status=passed\n"
            "[ALLOCATOR-TELEMETRY] backend=buddy scope=page_table_validation "
            "zones=1 total_frames=16 current_allocated_frames=0 current_allocated_blocks=0 "
            f"current_free_block_slots=1 peak_allocated_frames={levels + 1} "
            f"peak_allocated_blocks={levels + 1} allocations={events} releases={events} valid=1\n"
            "[ALLOCATOR-TELEMETRY] backend=buddy scope=page_table_validation zone=0\n"
            f"[APIC-RETAINED-OWNERSHIP] frames={frames} token_slots_verified=1 "
            f"buddy_allocated_frames={frames} buddy_free_frames={16 - frames} "
            f"abort_probes={frames} abort_releases={releases} "
            "active_root_pte_writes=0 tlb_invalidations=0 status=passed\n"
        )

    def test_retained_ownership_parser_normalizes_carriage_returns(self):
        for levels in (4, 5):
            for frames in range(1, levels):
                for newline in ("\n", "\r\n"):
                    with self.subTest(frames=frames, levels=levels, newline=newline):
                        log = self.ownership_log(frames, levels).replace("\n", newline)
                        result = self.run_ownership_gate(log, frames, levels)
                        self.assertEqual(result.returncode, 0, result.stderr)

    def test_rejects_missing_duplicate_or_inconsistent_retained_preflight(self):
        log = self.ownership_log()
        line = next(row for row in log.splitlines(True) if row.startswith("[APIC-RETAINED-PREFLIGHT]"))
        for bad in (
            "", line + line, line.replace("frames=3", "frames=2"),
            line.replace("entries_checked=1536", "entries_checked=1535"),
            line.replace("entries_checked=1536", "entries_checked=01536"),
            line.replace("tlb_plans=4", "tlb_plans=3", 1),
            line.replace("tlb_plans=4", "frames=3", 1),
            line.replace("active_root_pte_writes=0", "active_root_pte_writes=1"),
            line.replace("tlb_invalidations=0", "tlb_invalidations=1"),
            line.replace("status=passed", "status=failed"),
        ):
            with self.subTest(bad=bad):
                self.assertNotEqual(self.run_ownership_gate(log.replace(line, bad)).returncode, 0)

    def test_paired_plan_counts_match_the_full_target_and_guard_window(self):
        for count in range(3, 12):
            with self.subTest(plans=count):
                log = self.ownership_log(plans=count).replace("\n", "\r\n")
                result = self.run_ownership_gate(log, plans=count)
                self.assertEqual(result.returncode, 0, result.stderr)
                wrong = 3 if count != 3 else 4
                self.assertNotEqual(self.run_ownership_gate(log, plans=wrong).returncode, 0)
        for count in (0, 2, 12):
            log = self.ownership_log(plans=count)
            self.assertNotEqual(self.run_ownership_gate(log, plans=count).returncode, 0)

    def test_each_invlpg_batch_covers_both_guards_and_all_targets(self):
        for plans in range(3, 12):
            log = self.ownership_log(plans=plans).replace("\n", "\r\n")
            self.assertEqual(self.run_ownership_gate(log, plans=plans).returncode, 0)
            for field, count in (("pre_invlpg", plans), ("linked_invlpg", plans),
                                 ("detached_invlpg", plans), ("window_unmapped", 1),
                                 ("tlb_invalidations", 3 * plans)):
                token = f"{field}={count}"
                self.assertIn(token, log)
                for bad in ("", token + " " + token, f"{field}=0{count}", f"{field}={count-1}",
                            f"{field}={count+1}", f"{field}=0", "other_" + token):
                    with self.subTest(plans=plans, field=field, bad=bad):
                        self.assertNotEqual(self.run_ownership_gate(log.replace(token, bad), plans=plans).returncode, 0)
        # Keep the sum at 12 while shifting a page between phases.
        drift = self.ownership_log().replace("pre_invlpg=4 linked_invlpg=4", "pre_invlpg=3 linked_invlpg=5")
        self.assertNotEqual(self.run_ownership_gate(drift).returncode, 0)

    def test_executor_validates_every_plan_before_counting_completed_invlpg(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        run = tx.split("fn invalidate_private_window(", 1)[1].split("fn prepare_once(", 1)[0]
        cursor = 0
        for step in ("base.window.page_count() + APIC_GUARD_PAGE_COUNT", "!covers_window(",
                     "count != base.report.tlb_plan_count()", "self.completed > end", "end > count",
                     "verify_cpu_state(", "for slot in &plans[self.completed..end]",
                     "tlb::execute_local(plan)", "Ok(TlbInvalidationStrategy::InvlpgCurrentPage)",
                     "WindowInvalidationFailed", "self.completed += 1", "self.completed != end",
                     "verify_cpu_state(", "Ok(self)", "self.advance(count)?.completed()"):
            cursor = run.index(step, cursor) + len(step)
        self.assertEqual(tx.count("tlb::execute_local("), 1)
        for forbidden in ("flatten(", "filter_map(", "asm!(", "write_u64(", "compare_exchange("):
            self.assertNotIn(forbidden, run)

    def test_invalidation_cursor_cannot_be_reconstructed_by_publication(self):
        tx = ROOT / "src/arch/x86_64/interrupts/active_apic_transaction"
        batch = tx.with_suffix(".rs").read_text().split("mod invalidation {", 1)[1].split("fn prepare_once(", 1)[0]
        self.assertNotIn("derive(", batch)
        self.assertIn("completed: 0,", batch)
        self.assertNotIn("pub completed:", batch)
        self.assertIn("advance(mut self, end: usize)", batch)
        self.assertIn("finish(self)", batch)
        live = (tx / "publication.rs").read_text().split("if let Some(cut) = CANCEL_AFTER", 1)[1]
        pos = 0
        for step in (".advance(cut)?", "completed != cut", "APIC-LIVE-CANCELLED", "check_unlinked()?",
                     "audit_zone()?", "verify_cpu_state(", "reader.parent_alias(", "reader.load(",
                     "batch.finish()?", "total != pre", "APIC-LIVE-FLUSH-COMPLETE"):
            pos = live.index(step, pos) + len(step)

    def test_three_invalidation_passes_and_explicit_absence_before_token_return(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        begin = tx.split("fn revalidate_retained_subtree", 1)[1].split("fn page_table_index", 1)[0]
        linked = tx.split("fn verify_and_detach(", 1)[1].split("impl OfflineBaseline", 1)[0]
        abort = tx.split("fn verify_detached(", 1)[1].split("struct LocalParentSlot", 1)[0]
        for section, steps in (
            (begin, ("let mut pending =", "invalidate_private_window(candidate, &pending.retained.baseline, pending.pre)",
                     "pending.halt_retained(error)", ".probe_parent_cas(", "link.verify_and_detach(", "pending.abort(")),
            (linked, ("slot.0.load(", "invalidate_private_window(candidate, base, owner.post)",
                      "owner.halt_retained(error)", "audit_offline_entries(", "slot.detach_parent(desired)",
                      "owner.blocked_recovery_return()", "owner.pre.fill_with(|| None)", "build_window_plans(owner.pre",
                      "invalidate_private_window(candidate, base, owner.pre)", "owner.halt_retained(error)",
                      "Ok(ParentProbeReport")),
            (abort, ("verify_cpu_state(", "preflight_window(candidate, active)", "!= base.window",
                     "audit_reclaim_frames(", "inspect_active_apic_paths(", "verify_cpu_state(",
                     "confirm_absent_parent(parent)")),
        ):
            cursor = 0
            for step in steps:
                cursor = section.index(step, cursor) + len(step)
        self.assertEqual(begin.count("retained_plan_workspace()"), 1)
        self.assertIn("workspace.pre.iter_mut().chain(workspace.post.iter_mut())", begin)
        self.assertEqual(tx.count("invalidate_private_window("), 4)

    def test_pair_gate_requires_independent_counts_and_both_rejections(self):
        log = self.ownership_log()
        for old, new in (
            ("post_tlb_plans=4", "post_tlb_plans=3"),
            ("post_tlb_plans=4", "post_tlb_plans=04"),
            ("post_tlb_plans=4", "tlb_plans=4"),
            ("post_tlb_plans=4", ""),
            ("gap_rejected=1", "gap_rejected=0"),
            ("gap_rejected=1", "gap_rejected=01"),
            ("swap_rejected=1", "swap_rejected=0"),
            ("swap_rejected=1", "extra=1"),
            ("swap_rejected=1", "swap_rejected=1 swap_rejected=1"),
        ):
            with self.subTest(old=old, new=new):
                self.assertIn(old, log)
                self.assertNotEqual(self.run_ownership_gate(log.replace(old, new)).returncode, 0)

    def test_real_plan_operations_are_checked_and_restored_before_return(self):
        tlb = (ROOT / "src/arch/x86_64/tlb.rs").read_text()
        matcher = tlb.split("fn matches_current_page(", 1)[1].split("fn is_canonical", 1)[0]
        for token in ("self.cpu_state == cpu", "Operation::Invlpg { linear_address }",
                      "self.operation == expected", "TlbInvalidationStrategy::InvlpgCurrentPage"):
            self.assertIn(token, matcher)
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        check = tx.split("fn revalidate_retained_subtree", 1)[1].split("fn page_table_index", 1)[0]
        steps = (
            "let workspace = retained_plan_workspace();", "let pre = &mut workspace.pre;",
            "let post = &mut workspace.post;", "prepare_active_transaction(",
            "audit_offline_entries(", "build_window_plans(post",
            "pre_plans != post_plans", "!covers_window(pre", "!covers_window(post",
            "pre[1].take()", "let gap_rejected = !covers_window(pre", "pre[1] = target",
            "post.swap(0, post_plans - 1)", "let swap_rejected = !covers_window(post",
            "post.swap(0, post_plans - 1)", "!gap_rejected", "!swap_rejected",
            "!covers_window(pre", "!covers_window(post", "verify_cpu_state(",
            "let mut pending = UnpublishedApicTransaction", "retained,", "pre,", "post,",
            ".probe_parent_cas(", "link.verify_and_detach(", "pending.abort(", "Ok(CheckedApicAbort",
        )
        cursor = 0
        for token in steps:
            cursor = check.index(token, cursor) + len(token)
        coverage = tx.split("fn covers_window(", 1)[1].split("fn append_current_page", 1)[0]
        for token in ("plans[count..]", "window.leading_guard()", "matches_current_page(cpu, address)",
                      "address.checked_add(PAGE_BYTES)", "window.reserved_end_exclusive()"):
            self.assertIn(token, coverage)

    def test_revalidation_precedes_guard_consumption_and_checks_every_offline_entry(self):
        buddy = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        guard = buddy.split("Ok(retained) => {", 1)[1].split("Err(error) => {", 1)[0]
        order = [guard.index(step) for step in (
            "let live = manager", "audit_physical_aliases(", "aliases != nx_transition.post_alias_audit",
            "revalidate_retained_subtree(", "[APIC-RETAINED-PREFLIGHT]", "[APIC-PARENT-CAS-PROBE]", "proof.slots",
        )]
        self.assertEqual(order, sorted(order))
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        check = tx.split("fn revalidate_retained_subtree", 1)[1].split("fn page_table_index", 1)[0]
        order = [check.index(step) for step in (
            "frame_tokens_complete()", "prepare_active_transaction(", "fresh.baseline() != retained.baseline",
            "first_missing_parent().is_none()", "validate_offline_mapping(", "audit_offline_entries(",
            "verify_cpu_state(",
        )]
        self.assertEqual(order, sorted(order))
        audit = tx.split("fn audit_offline_entries", 1)[1].split("fn revalidate_retained_subtree", 1)[0]
        for token in ("0..required_frames", "0..PAGE_TABLE_ENTRY_COUNT", "observed != expected",
                      "frame_addresses[frame_index + 1] | PRESENT | WRITABLE | NX_BIT"):
            self.assertIn(token, audit)
        self.assertIn("child_address | PRESENT | WRITABLE | NX_BIT", tx)
        for token in ("write_u64", "execute_local", "map_mmio_4k", "write_volatile", "alloc::"):
            self.assertNotIn(token, audit + check)

    def test_parent_probe_must_match_path_and_reject_all_conflicts(self):
        log = self.ownership_log()
        row = log.splitlines(keepends=True)[1]
        self.assertTrue(row.startswith("[APIC-PARENT-CAS-PROBE]"))
        for bad in (
            "", row + row, row.replace("parent_level=4", "parent_level=3"),
            row.replace("parent_index=508", "parent_index=507"),
            row.replace("parent_index=508", "parent_index=0508"),
            row.replace("conflicts_rejected=7", "conflicts_rejected=6"),
            row.replace("conflicts_rejected=7", "local_installs=1"),
            row.replace("local_installs=1", "local_installs=2"),
            row.replace("active_root_pte_writes=1", "active_root_pte_writes=0"),
            row.replace("tlb_invalidations=12", "tlb_invalidations=1"),
            row.replace("status=passed", "status=failed"),
        ):
            with self.subTest(bad=bad):
                self.assertNotEqual(self.run_ownership_gate(log.replace(row, bad)).returncode, 0)
        for index in (0, 511, 512):
            altered = log.replace("parent_index=508", f"parent_index={index}")
            result = self.run_ownership_gate(altered, parent_index=index)
            self.assertEqual(result.returncode == 0, index < 512, result.stderr)

    def test_parent_alias_and_depth_must_match_the_live_walk(self):
        for levels in (4, 5):
            for frames in range(1, levels):
                log = self.ownership_log(frames, levels).replace("\n", "\r\n")
                self.assertEqual(self.run_ownership_gate(log, frames, levels).returncode, 0)
                for field, count in (("parent_aliases", 1), ("parent_edges", levels - frames - 1)):
                    token = f"{field}={count}"
                    for bad in ("", f"{field}=0{count}", f"{field}={count + 1}",
                                f"{field}={count - 1}", token + " " + token, "other_" + token):
                        with self.subTest(levels=levels, frames=frames, bad=bad):
                            result = self.run_ownership_gate(log.replace(token, bad), frames, levels)
                            self.assertNotEqual(result.returncode, 0)

    def test_parent_access_rechecked_before_return_and_bound_to_the_same_leaf(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        pre = tx.split("let pre_invlpg =", 1)[1].split("Ok(CheckedApicAbort", 1)[0]
        post = tx.split("fn verify_detached(", 1)[1].split("struct LocalParentSlot", 1)[0]
        for section, sequence in (
            (pre, ("invalidate_private_window(", "pending.halt_retained(error)", "pending.probe_live_parent(",
                   "&mut active_table_storage[..fresh.report.active_table_frame_count as usize]",
                   "let live_zero_cas = pending.live_zero_cas", ".probe_parent_cas(",
                   "pending.abort(", "&cas_probe,", "&access,")),
            (post, ("audit_reclaim_frames(", "inspect_active_apic_paths(", "verify_cpu_state(",
                    "reader.parent_access(active, base)? != *access", "ParentAccessInvalid",
                    "verify_cpu_state(", "confirm_absent_parent(parent)")),
        ):
            cursor = 0
            for item in sequence:
                cursor = section.index(item, cursor) + len(item)
        access = tx.split("fn parent_access(", 1)[1].split("fn verify_empty_leaf_slot(", 1)[0]
        for item in ("active.root_physical_address()", "page_table_index(base.window.base().value(), level)",
                     "[PageTableLeafRecord::EMPTY; 1]", "collect_physical_aliases(table, PAGE_BYTES, &mut leaf)",
                     "aliases != 1", "alias.virtual_base() != address", "alias.physical_base() != table",
                     "alias.page_size_bytes() != PAGE_BYTES", "!permissions.is_writable()",
                     "permissions.is_user_accessible()", "permissions.is_executable()",
                     "Some(PatMemoryType::WriteBack)", "self.unique_parent_edges(",
                     "self.load(alias.table_physical_address(), 1, alias.entry_index())? != alias.raw_entry()",
                     "self.load(table, level, index)? != 0", "alias.raw_entry() & !(ACCESSED | DIRTY)"):
            self.assertIn(item, access)
        result = tx.split("struct ParentAccess {", 1)[1].split("}", 1)[0]
        for item in ("&", "*", "NonNull", "AtomicU64"):
            self.assertNotIn(item, result)

    def test_live_parent_probe_requires_ownership_and_fresh_evidence(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        live = tx.split("fn probe_live_parent(", 1)[1].split("fn probe_parent_cas(", 1)[0]
        cursor = 0
        for item in ("&mut self", "tables: &mut [PageTableFrameRecord]", "-> ParentAccess",
                     "self.live_zero_cas || self.recovery != Recovery::Unattempted", "self.halt_retained(",
                     "self.check_unlinked()", "self.audit_zone()", "base.target_path.first_missing_parent()",
                     "AuditedPathReader { direct_map, tables }", ".parent_access(active, base)",
                     "self.halt_retained(error)", "verify_cpu_state(", "self.halt_retained(error)",
                     "if !unsafe { compare_empty_parent(direct_map, parent) }",
                     "self.halt_retained(ActiveApicTransactionPlanError::LiveParentCasFailed)",
                     "verify_cpu_state(", "self.halt_retained(error)", "self.live_zero_cas = true;"):
            cursor = live.index(item, cursor) + len(item)
        self.assertEqual(tx.count("self.live_zero_cas = true;"), 1)
        self.assertEqual(tx.count("pending.probe_live_parent("), 1)
        abort = tx.split("fn abort(", 1)[1].split("fn verify_detached(", 1)[0]
        self.assertLess(abort.index("if !self.live_zero_cas"), abort.index("self.verify_detached("))
        self.assertNotIn("return Err", live)
        self.assertNotIn("into_frame_slots", live)

    def test_active_cas_only_accepts_and_writes_zero_once_then_reloads(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        writer = tx.split("unsafe fn compare_empty_parent(", 1)[1].split("fn build_window_plans(", 1)[0]
        cursor = 0
        for item in ("parent: PageTableParentSlot) -> bool", "parent.raw_entry != 0",
                     "!(2..=5).contains(&parent.table_level)", "index >= PAGE_TABLE_ENTRY_COUNT",
                     "frame_size().bytes() != PAGE_BYTES", "mapped_page_entries(parent.table_physical_address)",
                     "wrapping_add(index)", "align_of::<AtomicU64>()", "AtomicU64::from_ptr(slot)",
                     "word.compare_exchange(0, 0, Ordering::AcqRel, Ordering::Acquire) == Ok(0)",
                     "&& word.load(Ordering::Acquire) == 0"):
            cursor = writer.index(item, cursor) + len(item)
        self.assertEqual(writer.count("compare_exchange"), 1)
        self.assertEqual(tx.count("compare_empty_parent("), 2)
        for forbidden in (".store(", ".swap(", "fetch_", "volatile", "desired", "loop {", "while "):
            self.assertNotIn(forbidden, writer)

    def test_live_cas_counts_one_write_without_any_publication(self):
        for ending in ("\n", "\r\n"):
            log = self.ownership_log().replace("\n", ending)
            row = log.splitlines(keepends=True)[1]
            self.assertEqual(self.run_ownership_gate(log).returncode, 0)
            for field, count in (("live_zero_cas", 1), ("active_root_pte_writes", 1),
                                 ("active_publications", 0)):
                token = f"{field}={count}"
                for bad in ("", token + " " + token, f"{field}=0{count}", f"{field}={1 - count}",
                            f"{field}=2", f"{field}=-1", "other_" + token):
                    with self.subTest(ending=ending, field=field, bad=bad):
                        altered = log.replace(row, row.replace(token, bad))
                        self.assertNotEqual(self.run_ownership_gate(altered).returncode, 0)

    def test_shared_ancestor_detection_checks_every_incoming_edge(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        walk = tx.split("fn unique_parent_edges(", 1)[1].split("fn parent_access(", 1)[0]
        cursor = 0
        for item in ("levels.checked_sub(parent.table_level)", "path.parent_slot_count != depth + 1",
                     "if depth == 0", "for record in self.tables", "level <= parent.table_level",
                     "levels.checked_sub(level)", "path.parent_slots[step + 1].table_physical_address",
                     "for index in 0..PAGE_TABLE_ENTRY_COUNT", "load_table_word(entries, index)",
                     "word & (PRESENT | HUGE_PAGE) != PRESENT", "word & mask != child",
                     "seen & bit != 0", "source.table_level != level",
                     "source.table_physical_address != table", "source.entry_index as usize != index",
                     "source.raw_entry != word", "seen |= bit", "seen != (1u8 << depth) - 1"):
            cursor = walk.index(item, cursor) + len(item)

    def test_zero_parent_probe_uses_one_strong_install_and_one_unlink_primitive(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        probe = tx.split("fn probe_parent_cas(", 1)[1].split("fn abort(", 1)[0]
        for required in ("first_missing_parent()", "parent.raw_entry != 0", "frame_tokens_complete()",
                         "page_table_index(", "align_of::<AtomicU64>()", "frame_addresses[0]",
                         "probe_exact_zero_cas(self, child | PRESENT | WRITABLE | NX_BIT)"):
            self.assertIn(required, probe)
        local = tx.split("struct LocalParentSlot(AtomicU64);", 1)[1].split("impl OfflineBaseline", 1)[0]
        primitives = local.split("fn probe_detach_conflicts", 1)[0]
        self.assertEqual(primitives.count(".compare_exchange("), 2)
        self.assertEqual(local.count(".compare_exchange("), 3)
        self.assertIn("compare_exchange(desired, accessed, Ordering::AcqRel, Ordering::Acquire)", local)
        self.assertIn("compare_exchange(installed, 0, Ordering::AcqRel, Ordering::Acquire)", local)
        self.assertIn("local_parent: LocalParentSlot(AtomicU64::new(0))", tx)
        self.assertIn("compare_exchange(0, desired, Ordering::AcqRel, Ordering::Acquire)", local)
        for required in ("let slot = &owner.local_parent", "!= Ok(0)", "rejects_unchanged(desired, desired)",
                         "== Err(expected)", "load(Ordering::Acquire) == expected", "ACCESSED | DIRTY",
                         "desired & !NX_BIT", "desired | ACCESSED | DIRTY", "SOFTWARE,"):
            self.assertIn(required, local)
        for forbidden in ("from_ptr", "as *mut", "unsafe", "write_volatile", ".store(",
                          "compare_exchange_weak", "execute_local", "mapped_page_entries"):
            self.assertNotIn(forbidden, local + probe)

    def test_detach_allows_only_one_exact_accessed_transition(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        detach = tx.split("fn detach_parent(", 1)[1].split("fn rejects_unchanged", 1)[0]
        cursor = 0
        for token in ("PRESENT | WRITABLE | NX_BIT", "installed & (LOW_ENTRY_FLAG_MASK | NX_BIT) != flags",
                      "installed == flags", "match self.try_unlink(installed)", "Ok((removed, 0))",
                      "observed == (installed | ACCESSED)", "self.try_unlink(observed)",
                      "(removed, 1)", "Err(conflict) => Err(conflict)"):
            cursor = detach.index(token, cursor) + len(token)
        self.assertEqual(detach.count("self.try_unlink("), 2)
        for forbidden in ("loop {", "while ", "DIRTY", ".store(", ".fetch_", "observed &"):
            self.assertNotIn(forbidden, detach)

    def test_simulated_accessed_is_scoped_to_the_private_parent(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        check = tx.split("fn verify_and_detach(", 1)[1].split("impl OfflineBaseline", 1)[0]
        cursor = 0
        for step in ("let slot = &owner.local_parent", "audit_offline_entries(", "probe_detach_conflicts(desired)",
                     "let accessed = desired | ACCESSED", "compare_exchange(desired, accessed,",
                     "owner.check_return() != Err(ActiveApicTransactionPlanError::ParentStillLinked)",
                     "blocked_returns + 1", "slot.detach_parent(desired)", "ParentDetachConflict",
                     "removed != accessed || simulated_accessed_retries != 1", "owner.blocked_recovery_return()",
                     "Ok(ParentProbeReport"):
            cursor = check.index(step, cursor) + len(step)
        self.assertNotIn("mapped_page_entries", check)
        probe = tx.split("fn probe_detach_conflicts(", 1)[1].split("pub(crate) struct ParentProbeReport", 1)[0]
        for token in ("Ok((desired, 0))", "[DIRTY, SOFTWARE, NX_BIT, PAGE_BYTES]", "[0, ACCESSED]",
                      "copy.detach_parent(desired) != Err(changed)", "copy.0.load(Ordering::Acquire) != changed"):
            self.assertIn(token, probe)

    def test_detach_proof_rejects_missing_duplicate_or_stale_simulation_counts(self):
        for ending in ("\n", "\r\n"):
            log = self.ownership_log().replace("\n", ending)
            self.assertEqual(self.run_ownership_gate(log).returncode, 0)
            for key, count in (("blocked_returns", 3), ("simulated_accessed_retries", 1),
                               ("detach_conflicts", 8), ("recovery_blocks", 3)):
                field = f"{key}={count}"
                for change in ("", field + " " + field, f"{key}=0{count}", f"{key}={count-1}",
                               f"{key}={count+1}", f"{key}=-1", "other_" + field):
                    with self.subTest(change=change, key=key):
                        self.assertNotEqual(self.run_ownership_gate(log.replace(field, change)).returncode, 0)

    def test_zero_parent_blocks_return_at_each_unverified_recovery_step(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        probe = tx.split("fn probe_exact_zero_cas", 1)[1].split("impl OfflineBaseline", 1)[0]
        cursor = 0
        for step in ("owner.check_unlinked()?", "owner.recovery != Recovery::Unattempted",
                     "owner.recovery = Recovery::InstallArmed", "owner.blocked_recovery_return()",
                     "slot.try_install(desired)", "slot.detach_parent(desired)",
                     "owner.recovery != Recovery::InstallArmed", "owner.recovery = Recovery::Detached",
                     "owner.blocked_recovery_return()", "invalidate_private_window(candidate, base, owner.pre)",
                     "owner.recovery != Recovery::Detached", "detached_invlpg != base.report.tlb_plan_count()",
                     "owner.recovery = Recovery::Invalidated", "owner.blocked_recovery_return()",
                     "Ok(ParentProbeReport", "recovery_blocks,"):
            cursor = probe.index(step, cursor) + len(step)
        self.assertEqual(probe.count("owner.blocked_recovery_return()"), 3)
        gate = tx.split("fn check_return(", 1)[1].split("fn audit_zone(", 1)[0]
        self.assertIn("self.check_return() != Err(ActiveApicTransactionPlanError::RecoveryIncomplete)", gate)
        self.assertLess(gate.index("self.check_unlinked()?"), gate.index("self.recovery != Recovery::Verified"))

    def test_only_untouched_errors_or_fully_invalidated_success_can_enter_audit(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        rule = tx.split("fn permits_audit(", 1)[1].split("// Keep the two arrays", 1)[0]
        self.assertIn("(Self::Unattempted, false) | (Self::Invalidated, true)", rule)
        self.assertEqual(rule.count("Self::"), 2)
        self.assertNotIn("_ =>", rule)
        abort = tx.split("fn abort(", 1)[1].split("fn verify_detached(", 1)[0]
        cursor = 0
        for step in ("!self.recovery.permits_audit(probe.is_ok())", "self.halt_retained(",
                     "self.verify_detached(", "self.halt_retained(error)",
                     "self.recovery = Recovery::Verified", "self.into_frame_slots()"):
            cursor = abort.index(step, cursor) + len(step)
        self.assertEqual(tx.count("self.recovery = Recovery::Verified"), 1)
        self.assertEqual(tx.count("self.into_frame_slots()"), 1)

    def test_probe_error_still_requires_checked_abort_before_cleanup(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        self.assertIn("letcas_probe=pending.probe_parent_cas(direct_map)"
                      ".and_then(|link|link.verify_and_detach(candidate,&fresh,direct_map));", "".join(tx.split()))
        self.assertIn("pending.abort(&cas_probe,&access,candidate,active,direct_map,active_table_storage,);",
                      "".join(tx.split()))
        buddy = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        step = buddy.split("let outcome = match proof.cas_probe", 1)[1]
        cursor = 0
        for token in ("Err(error) => Err(error.as_str())", "proof.slots", "provider.zero_frame(",
                      "release_apic_frames(", "final_accounting != apic_baseline", "offline_outcome?",
                      "[APIC-RETAINED-ABORT]"):
            cursor = step.index(token, cursor) + len(token)

    def test_token_transfer_is_bounded_ordered_and_late(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        preflight = tx.split("fn revalidate_retained_subtree", 1)[1].split("fn page_table_index", 1)[0]
        cursor = 0
        for step in ("audit_offline_entries(", "verify_cpu_state(", "let mut held = core::array::from_fn",
                     "held[..retained.frames.len()].swap_with_slice(retained.frames)",
                     "let mut pending = UnpublishedApicTransaction", "held,", ".probe_parent_cas(", "link.verify_and_detach(",
                     "pending.abort("):
            cursor = preflight.index(step, cursor) + len(step)
        owner = tx.split("struct UnpublishedApicTransaction", 1)[1].split("fn probe_parent_cas(", 1)[0]
        for step in ("held: [Option<T>; MAX_PAGE_TABLE_PARENT_LEVELS]",
                     "self.retained.frames.iter().all(Option::is_none)",
                     "self.held[count..].iter().all(Option::is_none)",
                     "self.retained.tokens_match(&self.held[..count])",
                     "self.local_parent.0.load(Ordering::Acquire) != 0", "ParentStillLinked"):
            self.assertIn(step, owner)
        restore = owner.split("fn into_frame_slots", 1)[1]
        self.assertLess(restore.index("self.check_return()"), restore.index("slots.swap_with_slice("))
        self.assertEqual(tx.count(".swap_with_slice("), 2)
        self.assertNotIn("Drop for UnpublishedApicTransaction", tx)

    def test_stale_unlink_keeps_tokens_until_exact_detach(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        probe = tx.split("fn probe_exact_zero_cas", 1)[1].split("impl OfflineBaseline", 1)[0]
        cursor = 0
        for step in ("owner.check_unlinked()?", "slot.try_install(desired)", "ParentStillLinked",
                     "owner.check_return() != linked", "owner.held.iter().flatten().count()",
                     "slot.try_unlink(desired & !NX_BIT) != Err(desired)",
                     "slot.0.load(Ordering::Acquire) != desired", "owner.check_return() != linked",
                     "slot.detach_parent(desired)", "owner.blocked_recovery_return()", "Ok(ParentProbeReport"):
            cursor = probe.index(step, cursor) + len(step)
        self.assertNotIn("into_frame_slots", probe)
        abort = tx.split("fn abort(", 1)[1].split("struct LocalParentSlot", 1)[0]
        self.assertIn("&self.held[..self.retained.frames.len()]", abort)
        self.assertLess(abort.index("self.verify_detached("), abort.index("self.into_frame_slots()"))
        self.assertIn("confirm_absent_parent(parent)", abort.split("fn verify_detached(", 1)[1])

    def test_rejects_false_token_counts_or_incomplete_detachment(self):
        for newline in ("\n", "\r\n"):
            log = self.ownership_log().replace("\n", newline)
            for key, expected in (("held_tokens", 3), ("blocked_returns", 3), ("local_unlinks", 1)):
                token = f"{key}={expected}"
                self.assertIn(token, log)
                for bad in ("", token + " " + token, "other_" + token, f"{key}=0",
                            f"{key}=0{expected}", f"{key}={expected + 1}", f"{key}=-1"):
                    with self.subTest(newline=newline, bad=bad):
                        self.assertNotEqual(self.run_ownership_gate(log.replace(token, bad)).returncode, 0)

    def test_linked_zone_must_match_both_tokens_and_inventory(self):
        for levels, frames in ((4, 1), (4, 3), (5, 4)):
            for newline in ("\n", "\r\n"):
                log = self.ownership_log(frames, levels).replace("\n", newline)
                for key, expected in (("linked_allocated", frames), ("linked_free", 16 - frames)):
                    token = f"{key}={expected}"
                    self.assertIn(token, log)
                    for bad in ("", token + " " + token, f"{key}=0{expected}", "unknown=" + str(expected),
                                f"{key}={expected+1}", f"{key}={expected-1}", f"{key}=0"):
                        with self.subTest(levels=levels, frames=frames, key=key, bad=bad):
                            result = self.run_ownership_gate(log.replace(token, bad), frames, levels)
                            self.assertNotEqual(result.returncode, 0)
                # A different partition still sums to 16 but has the wrong owner count.
                drift = log.replace(f"linked_allocated={frames} linked_free={16-frames}",
                                    "linked_allocated=2 linked_free=14")
                self.assertNotEqual(self.run_ownership_gate(drift, frames, levels).returncode, 0)

    def test_linked_audit_requires_a_second_complete_entry_count(self):
        for levels, frames in ((4, 1), (4, 2), (4, 3), (5, 4)):
            count = frames * 512
            token = f"linked_entries={count}"
            log = self.ownership_log(frames, levels)
            self.assertEqual(self.run_ownership_gate(log, frames, levels).returncode, 0)
            for bad in ("", token + " " + token, f"linked_entries=0{count}", "linked_entries=0",
                        f"linked_entries={count-1}", f"linked_entries={count+1}", "linked_entries=512.0",
                        f"linked_entries={count+512}", f"unrelated={count}"):
                with self.subTest(frames=frames, bad=bad):
                    self.assertNotEqual(self.run_ownership_gate(log.replace(token, bad), frames, levels).returncode, 0)

    def test_atomic_leaf_count_must_match_targets_excluding_both_guards(self):
        for pages in range(1, 10):
            plans = pages + 2
            log = self.ownership_log(plans=plans).replace("\n", "\r\n")
            token = f"atomic_leaves={pages}"
            self.assertIn(token, log)
            self.assertEqual(self.run_ownership_gate(log, plans=plans).returncode, 0)
            for bad in ("", token + " " + token, "atomic_leaves=0", f"atomic_leaves=0{pages}",
                        f"atomic_leaves={pages + 1}", f"atomic_leaves={plans}", f"other={pages}"):
                with self.subTest(pages=pages, bad=bad):
                    result = self.run_ownership_gate(log.replace(token, bad), plans=plans)
                    self.assertNotEqual(result.returncode, 0)

    def test_atomic_suffix_audit_uses_the_bounded_word_reader_and_exact_private_bits(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        audit = tx.split("fn audit_offline_entries", 1)[1].split("struct CheckedApicAbort", 1)[0]
        cursor = 0
        for token in ("frames: &[Option<T>]", "frame_size().bytes() != PAGE_BYTES",
                      "validate_leaf_layout(prepared.window)?", "physical != frame_addresses[frame_index]",
                      "level as usize != required_frames - frame_index", "mapped_page_entries(physical)",
                      "0..PAGE_TABLE_ENTRY_COUNT", "entry_index < prepared.window.page_count()",
                      ".page_at(entry_index)", "audit.leaves += 1", "load_table_word(entries, entry_index)",
                      "observed != expected", "audit.entries += 1", "audit.leaves != prepared.evidence.page_count()"):
            cursor = audit.index(token, cursor) + len(token)
        for forbidden in ("view_frame(", "read_u64(", "for page_index", "observed &", "write_u64("):
            self.assertNotIn(forbidden, audit)
        reader = tx.split("unsafe fn load_table_word(", 1)[1].split("fn inspect_active_apic_paths", 1)[0]
        checks = [reader.index(step) for step in ("index >= PAGE_TABLE_ENTRY_COUNT",
                  "wrapping_add(index)", "align_of::<AtomicU64>()", "AtomicU64::from_ptr(slot)",
                  ".load(Ordering::Acquire)")]
        self.assertEqual(checks, sorted(checks))
        self.assertIn("unsafe { load_table_word(entries, index) }", tx)

    def test_linear_leaf_lookup_requires_an_aligned_prefix_with_a_guard(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        layout = tx.split("fn validate_leaf_layout(", 1)[1].split("struct SubtreeAudit", 1)[0]
        for token in ("leaf_index(window.base()) != 0", "window.page_count() == 0",
                      "window.page_count() >= PAGE_TABLE_ENTRY_COUNT",
                      "leaf_index(window.trailing_guard()) as usize != window.page_count()"):
            self.assertIn(token, layout)
        builder = tx.split("let leaf_frame_index =", 1)[1].split("audit_offline_entries(", 1)[0]
        checks = [builder.index(step) for step in ("validate_leaf_layout(prepared.window)?",
                  "for page_index", "entry_index != page_index", "view.write_u64(")]
        self.assertEqual(checks, sorted(checks))
        self.assertNotIn("for previous in", builder)

    def test_local_link_exclusively_borrows_transaction_until_consuming_audit(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        link = tx.split("struct LinkedLocalSubtree", 1)[1].split("impl OfflineBaseline", 1)[0]
        cursor = 0
        for step in ("owner: &'link mut UnpublishedApicTransaction", "slot.try_install(desired)",
                     "slot.try_unlink(desired & !NX_BIT)", "Ok(LinkedLocalSubtree {",
                     "fn verify_and_detach(", "self,", "slot.0.load(Ordering::Acquire) != desired",
                     "owner.halt_retained(", ".audit_zone()", "audit_offline_entries(",
                     "&owner.held[..owner.retained.frames.len()]", "&owner.retained.frame_addresses",
                     "owner.halt_retained(error)", "slot.detach_parent(desired)",
                     "owner.halt_retained(", "owner.blocked_recovery_return()", "Ok(ParentProbeReport"):
            cursor = link.index(step, cursor) + len(step)
        for forbidden in ("swap_with_slice", "into_frame_slots", "release_apic_frames", "write_u64"):
            self.assertNotIn(forbidden, link)
        self.assertNotIn("pub(crate) struct LinkedLocalSubtree", tx)
        self.assertNotIn("Drop for LinkedLocalSubtree", tx)

    def test_transaction_borrows_issuing_manager_and_audits_inside_link(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        buddy = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        call = buddy.split("revalidate_retained_subtree(", 1)[1].split(")", 1)[0]
        self.assertEqual(call.split()[:3], ["retained,", "&mut", "manager,"])
        self.assertIn("ZONE_FRAME_COUNT,", call)
        self.assertIn("zone: &'plans mut B", tx)
        self.assertIn("B: PhysicalFrameBackend<FrameToken = T>", tx)
        audit = tx.split("fn audit_zone(", 1)[1].split("fn halt_retained", 1)[0]
        for token in (".audit()", "!state.is_consistent()", "state.frame_size().bytes() != PAGE_BYTES",
                      "state.total_frames() != self.zone_frames", "state.allocated_frames() !=",
                      "!self.frame_tokens_complete()", "RetainedZoneMismatch"):
            self.assertIn(token, audit)
        probe = tx.split("fn probe_exact_zero_cas", 1)[1].split("impl OfflineBaseline", 1)[0]
        cursor = 0
        for step in ("slot.try_unlink(desired & !NX_BIT)", "invalidate_private_window(candidate, base, owner.post)",
                     "owner.halt_retained(error)", ".audit_zone()", "owner.halt_retained(error)",
                     "audit_offline_entries(", "slot.detach_parent(desired)", "linked_zone.available_frames()"):
            cursor = probe.index(step, cursor) + len(step)

    def test_uncertain_ownership_halts_before_return_or_cleanup(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        stop = tx.split("fn halt_retained(", 1)[1].split("fn into_frame_slots", 1)[0]
        for token in ("&self", "-> !", "held_tokens=", "return_slots_used=",
                      "ZYROS_APIC_RETAINED_TRANSACTION_FAILED", "halt_forever()"):
            self.assertIn(token, stop)
        for forbidden in ("swap_with_slice", ".take()", "free_frame", "zero_frame", "return Err"):
            self.assertNotIn(forbidden, stop)
        release = tx.split("fn into_frame_slots(", 1)[1].split("fn probe_parent_cas(", 1)[0]
        self.assertLess(release.index("self.halt_retained(error)"), release.index("slots.swap_with_slice("))
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        self.assertLess(script.index("ZYROS_APIC_RETAINED_TRANSACTION_FAILED"), script.index("wait \"$QEMU_PID\""))
        self.assertIn("BOOT DIAGNOSIS: kernel emitted failure marker", script)

    def test_halted_buddy_and_retained_failures_both_trigger_prompt_shutdown(self):
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        poll = script.split("while (( SECONDS < QEMU_DEADLINE )); do", 1)[1]
        condition = poll.split("if ", 1)[1].split("; then", 1)[0]
        with tempfile.TemporaryDirectory() as directory:
            log = pathlib.Path(directory) / "debug.log"
            for marker, terminal in (("ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_FAILED", True),
                                     ("ZYROS_APIC_RETAINED_TRANSACTION_FAILED", True),
                                     ("ZYROS_KERNEL_ENTRY", False),
                                     ("ZYROS_ACTIVE_TABLE_HHDM_NX_COMMIT_PASSED", False)):
                log.write_text(f"[DEBUG] {marker}\r\n")
                command = 'COMPLETION_MARKER=unused COMPLETION_LOG="$1" DEBUGCON_LOG="$1"\n' + condition
                result = subprocess.run(["bash", "-c", command, "poll", str(log)])
                self.assertEqual(result.returncode, 0 if terminal else 1, marker)

    def test_plan_buffers_do_not_escape_the_retained_experiment(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        output = tx.split("struct CheckedApicAbort", 1)[1].split("}", 1)[0]
        self.assertIn("slots: &'frames mut [Option<T>]", output)
        for token in ("WindowPlans", "UnpublishedApicTransaction", "TlbInvalidationPlan"):
            self.assertNotIn(token, output)
        self.assertNotIn("pub(crate) struct UnpublishedApicTransaction", tx)

    def test_retained_abort_is_ordered_unique_and_complete(self):
        log = self.ownership_log()
        rows = log.splitlines(keepends=True)
        abort = rows[2]
        self.assertTrue(abort.startswith("[APIC-RETAINED-ABORT]"))
        for bad in (
            "", abort + abort, abort.replace("frames_cleared=3", "frames_cleared=2"),
            abort.replace("zero_entries=1536", "zero_entries=1535"),
            abort.replace("zero_entries=1536", "zero_entries=01536"),
            abort.replace("frames_released=3", "frames_released=0"),
            abort.replace("free_frames=16", "free_frames=15"),
            abort.replace("conflict_rejected=1", "conflict_rejected=0"),
            abort.replace("conflict_rejected=1", "frames_released=3"),
            abort.replace("active_root_pte_writes=0", "active_root_pte_writes=1"),
            abort.replace("tlb_invalidations=0", "tlb_invalidations=1"),
            abort.replace("status=passed", "status=failed"),
        ):
            with self.subTest(bad=bad):
                self.assertNotEqual(self.run_ownership_gate(log.replace(abort, bad)).returncode, 0)
        for order in (
            (1, 0, 2, 3, 4, 5), (0, 2, 1, 3, 4, 5), (0, 1, 3, 2, 4, 5),
            (0, 1, 2, 5, 3, 4), (0, 1, 2, 3, 3, 4, 5),
        ):
            with self.subTest(order=order):
                bad = "".join(rows[i] for i in order)
                self.assertNotEqual(self.run_ownership_gate(bad).returncode, 0)

    def test_abort_requires_exact_atomic_parent_evidence(self):
        log = self.ownership_log()
        for ending in ("\n", "\r\n"):
            valid = log.replace("\n", ending)
            self.assertEqual(self.run_ownership_gate(valid).returncode, 0)
            for key, value in (("atomic_parent_zero", 1), ("bad_slots_rejected", 2)):
                token = f"{key}={value}"
                for bad in ("", f"{key}=0", f"{key}=0{value}", f"{key}=3", token + " " + token,
                            "wrong_" + token):
                    with self.subTest(ending=ending, bad=bad):
                        self.assertNotEqual(self.run_ownership_gate(valid.replace(token, bad)).returncode, 0)

    def test_active_path_load_checks_inventory_and_bounds_before_atomic_borrow(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        reader = tx.split("struct AuditedPathReader", 1)[1]
        cursor = 0
        for token in ("index >= PAGE_TABLE_ENTRY_COUNT", "frame_size().bytes() != PAGE_BYTES",
                      "record.physical_address() == table && record.level() == level",
                      "mapped_page_entries(table)", "wrapping_add(index)", "align_of::<AtomicU64>()",
                      "AtomicU64::from_ptr(slot)", ".load(Ordering::Acquire)"):
            cursor = reader.index(token, cursor) + len(token)
        self.assertEqual(reader.count("AtomicU64::from_ptr("), 1)
        self.assertEqual(tx.count("AtomicU64::from_ptr("), 2)
        self.assertIn("reader.load(table_physical, level, index)?", reader)
        self.assertIn("self.load(table, 1, leaf_index(address) as usize)?", reader)
        self.assertNotIn("read_volatile", tx)
        for forbidden in ("compare_exchange", ".store(", "write_volatile", "-> &AtomicU64", "execute_local"):
            self.assertNotIn(forbidden, reader)

    def test_checked_abort_reloads_the_exact_parent_before_returning_tokens(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        abort = tx.split("fn abort(", 1)[1].split("struct LocalParentSlot", 1)[0]
        cursor = 0
        for token in ("if let Err(error) = self.verify_detached(", "self.halt_retained(error);",
                      "self.into_frame_slots()", "fn verify_detached(", "self.check_unlinked()?",
                      "self.audit_zone()?", "audit_reclaim_frames(", "inspect_active_apic_paths(",
                      "!base.permits_abort(", "AbortConflictAccepted", "verify_cpu_state(",
                      ".first_missing_parent()", ".confirm_absent_parent(parent)"):
            cursor = abort.index(token, cursor) + len(token)
        check = tx.split("fn confirm_absent_parent(", 1)[1].split("fn inspect_active_apic_paths(", 1)[0]
        for token in ("level < 2", "self.load(table, 1, index) != invalid",
                      "self.load(table, level, PAGE_TABLE_ENTRY_COUNT) != invalid",
                      "parent.raw_entry != 0 || self.load(table, level, index)? != 0",
                      "OfflineActivePathChanged"):
            self.assertIn(token, check)

    def test_abort_owns_both_sets_and_rejects_reachable_tables_before_cleanup(self):
        tx = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        self.assertNotIn("pub(crate) fn into_frame_slots", tx)
        owner = tx.split("struct UnpublishedApicTransaction", 1)[1].split("impl OfflineBaseline", 1)[0]
        cursor = 0
        for step in (
            "retained: RetainedOfflineApicSubtree", "pre: &'plans mut WindowPlans", "post: &'plans mut WindowPlans",
            "fn abort(", "self,", "self.verify_detached(", "self.halt_retained(error)",
            "self.into_frame_slots()", "fn verify_detached(", "self.check_unlinked()?", "self.audit_zone()?",
            "!covers_window(self.pre",
            "!covers_window(self.post", "verify_cpu_state(", "audit_reclaim_frames(",
            "inspect_active_apic_paths(", "!base.permits_abort(&target, &leading)",
            "let mut conflict = target", "raw_entry |= PRESENT", "base.permits_abort(&conflict, &leading)",
            "AbortConflictAccepted", "verify_cpu_state(", "confirm_absent_parent(parent)",
        ):
            cursor = owner.index(step, cursor) + len(step)
        audit = tx.split("fn audit_reclaim_frames", 1)[1].split("fn revalidate_retained_subtree", 1)[0]
        for token in ("inventory_table_frames(storage)", "audit_active_table_hhdm(",
                      "OfflineFrameDuplicate", "validate_offline_mapping("):
            self.assertIn(token, audit)
        for forbidden in ("write_u64", "execute_local", "zero_frame(", "free_frame_workspace("):
            self.assertNotIn(forbidden, owner + audit)

    def test_abort_scrubs_and_reads_back_before_free_and_reports_after_baseline(self):
        buddy = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        segment = buddy.split("Ok(retained) => {", 1)[1]
        cursor = 0
        for step in (
            "let proof =", "revalidate_retained_subtree(", "proof.slots", "Err(error) => {",
            "audit_reclaim_frames(", "has_release_capacity(frames_for_cleanup)",
            "frames_for_cleanup.iter_mut()", "provider.zero_frame(", "direct_map.view_frame(",
            ".read_u64(offset)", "if value != 0", "zero_entries += 1", "cleared += 1",
            "release_apic_frames(&mut manager, frames_for_cleanup)", "final_accounting != apic_baseline",
            "[APIC-RETAINED-ABORT]",
        ):
            cursor = segment.index(step, cursor) + len(step)

    def test_rejects_incomplete_or_contradictory_abort_and_buddy_proofs(self):
        log = self.ownership_log()
        for old, new in (
            ("buddy_allocated_frames=3", "buddy_allocated_frames=2"),
            ("buddy_free_frames=13", "buddy_free_frames=14"),
            ("buddy_free_frames=13 ", ""),
            ("active_root_pte_writes=0 ", ""),
            ("tlb_invalidations=0", "tlb_invalidations=1"),
            ("token_slots_verified=1", "token_slots_verified=0"),
            ("abort_probes=3", "abort_probes=2"),
            ("abort_releases=3", "abort_releases=1"),
            ("abort_releases=3", "abort_releases=03"),
            ("abort_probes=3", "abort_probes=3 abort_probes=3"),
            ("status=passed", "status=failed"),
            ("status=passed", "status=pas\rsed"),
            ("allocations=11 releases=11", "allocations=8 releases=8"),
            ("releases=11", "releases=10"),
            ("current_allocated_frames=0", "current_allocated_frames=1"),
            ("current_free_block_slots=1", "current_free_block_slots=2"),
            ("peak_allocated_frames=5", "peak_allocated_frames=6"),
            ("peak_allocated_blocks=5", "peak_allocated_blocks=7"),
            ("valid=1", "valid=0"),
            ("zones=1", "zones=1 zones=1"),
        ):
            with self.subTest(old=old, new=new):
                self.assertIn(old, log)
                self.assertNotEqual(self.run_ownership_gate(log.replace(old, new)).returncode, 0)
        lines = log.splitlines(keepends=True)
        for bad in ("", lines[0], lines[-1], log + lines[0], log + lines[-1]):
            self.assertNotEqual(self.run_ownership_gate(bad).returncode, 0)
        self.assertNotEqual(self.run_ownership_gate(log, frames=2).returncode, 0)
        impossible = self.ownership_log(frames=4, levels=4)
        self.assertNotEqual(self.run_ownership_gate(impossible, frames=4).returncode, 0)

    def test_unpublished_allocation_prefix_reclaimed_before_retry(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        probe = source.split("let mut abort_probes", 1)[1].split(
            '"buddy_apic_active_plan_frames_allocated"', 1
        )[0]
        order = [
            "for limit in 0..=slots.len()", "if index == limit", "manager.allocate_frame(None)",
            "partial.allocated_frames()", "release_apic_frames(&mut manager, &mut slots[..acquired])",
            "restored != apic_baseline", "if backend_error", "if acquired != limit",
            "abort_probes += 1", "abort_releases += released as u8",
        ]
        offsets = [probe.index(item) for item in order]
        self.assertEqual(offsets, sorted(offsets))
        for forbidden in ("view_frame(", "zero_frame(", "write_u64(", "unsafe {"):
            self.assertNotIn(forbidden, probe)
        release = source.split("fn release_apic_frames", 1)[1].split("pub fn run(", 1)[0]
        self.assertLess(release.index("has_release_capacity"), release.index("free_frame_workspace"))
        self.assertIn("frames[index] = Some(rejected.into_frame())", release)
        self.assertIn("frames.iter().all(Option::is_none)", release)

    def test_live_retention_reconciles_before_releasing_guard(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        self.assertIn("token.start_address() != self.frame_addresses[index]", source)
        buddy = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        guard = buddy.split("Ok(retained) => {", 1)[1].split("Err(error) => {", 1)[0]
        self.assertLess(guard.index("let live = manager"), guard.index("proof.slots"))
        self.assertIn("live.allocated_frames() != required_active_table_frames as u64", guard)
        self.assertIn("apic_baseline.free_frames() - required_active_table_frames as u64", guard)
        self.assertIn("apic_baseline.is_quiescent()", buddy)
        self.assertIn("final_accounting != apic_baseline", buddy)
        self.assertIn("final_accounting.free_frames() != ZONE_FRAME_COUNT", buddy)

    def test_parent_path_and_leaf_slots_fail_closed(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        for expected in (
            "entry & PRESENT == 0",
            "entry != 0",
            "entry & HUGE_PAGE != 0",
            "entry & WRITABLE == 0",
            "entry & USER_ACCESSIBLE != 0",
            "TargetLeafAlreadyOccupied",
            "record.physical_address() == table && record.level() == level",
            "for level in (2..=active.levels()).rev()",
            "reader.load(table_physical, level, index)?",
            "table_physical = child",
            "reader.verify_empty_leaf_slot(table_physical, address)?",
            "self.load(table, 1, leaf_index(address) as usize)?",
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

        # The retained experiment has one separate executor. Planning
        # and read-only path inspection remain free of instruction calls.
        before, tail = source.split("fn invalidate_private_window(", 1)
        executor, after = tail.split("fn prepare_once(", 1)
        self.assertEqual(executor.count("tlb::execute_local("), 1)
        self.assertNotIn("execute_local", before + after)
        for forbidden in (
            r"write_volatile", r"map_mmio_4k",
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
        self.assertRegex(source, r"fn into_frame_slots\(\s*mut self,?\s*\)")
        self.assertRegex(builder, r"Ok\(RetainedOfflineApicSubtree\s*\{\s*report,\s*frames,\s*frame_addresses,")
        self.assertIn("view.write_u64", builder)
        self.assertIn(".read_u64(", builder)
        self.assertNotIn("mapped_page_entries", builder.split("fn audit_offline_entries", 1)[0])
        self.assertEqual(builder.count("mapped_page_entries("), 1)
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
        self.assertIn("pending.abort(", source)
        self.assertNotIn(".into_frame_slots()", buddy)
        self.assertIn("self.into_frame_slots()", source)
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
        self.assertIn('proof["token_slots_verified"] !~ /^1$/', script)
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
