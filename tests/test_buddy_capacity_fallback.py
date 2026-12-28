#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression gates for the final Buddy-to-PMM capacity-only fallback."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class BuddyCapacityFallbackTests(unittest.TestCase):
    def test_only_explicit_workspace_shortages_are_fallback_classified(self) -> None:
        source = (ROOT / "src/boot/buddy_handoff.rs").read_text(encoding="utf-8")
        self.assertIn("WorkspaceCapacity,", source)
        self.assertIn("WorkspaceLayout,", source)
        self.assertIn("ArithmeticOverflow,", source)
        self.assertIn("summary.full_capacity_free_block_slots() > free_blocks_storage.len()", source)
        self.assertIn("summary.required_bitmap_words() > bitmap_storage.len()", source)
        self.assertIn("prepared_required_bytes > prepared_capacity_bytes", source)
        self.assertIn("committed_required_bytes > committed_capacity_bytes", source)
        self.assertIn("return Err(BuddyBatchPreflightError::WorkspaceLayout)", source)
        self.assertIn("return Err(BuddyBatchPreflightError::InvalidPlanSet)", source)
        self.assertIn(".map_err(|_| BuddyBatchPreflightError::Preparation)?", source)

    def test_final_fallback_reconstructs_and_probes_the_same_pmm_domain(self) -> None:
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text(encoding="utf-8") + (ROOT / "src/boot/orchestrator/phases.rs").read_text(encoding="utf-8"))
        fallback = (
            ROOT / "src/boot/orchestrator/buddy_capacity_fallback.rs"
        ).read_text(encoding="utf-8")
        self.assertIn("Err(BuddyBatchPreflightError::WorkspaceCapacity) =>", orchestrator)
        self.assertIn("buddy_capacity_fallback::release_and_audit_claim_set(", orchestrator)
        self.assertIn("buddy_capacity_fallback::audit_released_claim_words_or_halt(", orchestrator)
        self.assertIn("buddy_capacity_fallback::restore_pmm_after_capacity_failure(", orchestrator)
        release = orchestrator.index("buddy_capacity_fallback::release_and_audit_claim_set(")
        audit = orchestrator.index("buddy_capacity_fallback::audit_released_claim_words_or_halt(", release)
        restore = orchestrator.index("buddy_capacity_fallback::restore_pmm_after_capacity_failure(", audit)
        self.assertLess(release, audit)
        self.assertLess(audit, restore)
        self.assertIn("drop(final_claim_set)", fallback)
        self.assertIn("word.load(Ordering::Acquire) != 0", fallback)
        self.assertIn("final_handoff_domain.into_domain_parts()", fallback)
        self.assertIn("restored_accounting.total_frames() != late_pmm_accounting.total_frames()", fallback)
        self.assertIn("restored_accounting.retained_frames() != late_pmm_accounting.retained_frames()", fallback)
        self.assertIn("late_pmm_accounting.retained_frames() != retained_addresses.len() as u64", fallback)
        self.assertIn("restored_frame_size.bytes() != frame_size.bytes()", fallback)
        self.assertIn("reservations.reservation_count() != handoff_reservation_count", fallback)
        self.assertIn("PhysicalFrameAllocator::new_with_reservations(", fallback)
        self.assertIn("restored_pmm.allocate_frame()", fallback)
        self.assertIn("restored_pmm.free_frame(pmm_probe_frame)", fallback)
        self.assertIn("pmm_probe_accounting.issued_frames() != 1", fallback)
        self.assertIn("pmm_probe_accounting.reusable_frames() != 1", fallback)
        self.assertIn("boot_pmm_fallback = Some(restored_pmm)", orchestrator)
        self.assertIn("core::hint::black_box(&boot_pmm_fallback)", orchestrator)

    def test_fallback_workspace_is_reserved_and_audited(self) -> None:
        workspaces = (ROOT / "src/boot/workspaces.rs").read_text(encoding="utf-8")
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text(encoding="utf-8") + (ROOT / "src/boot/orchestrator/phases.rs").read_text(encoding="utf-8"))
        mapping_inventory = (
            ROOT / "src/boot/orchestrator/critical_mapping_inventory.rs"
        ).read_text(encoding="utf-8")
        self.assertIn("PMM_BUDDY_FALLBACK_STORAGE_CAPACITY: usize = 640", workspaces)
        self.assertIn("ZYROS_PMM_BUDDY_FALLBACK_STORAGE", workspaces)
        self.assertIn("pmm_buddy_fallback_storage", workspaces)
        self.assertIn("buddy_fallback_free_storage_virtual_start", orchestrator)
        self.assertIn("buddy_fallback_allocator_metadata_reserved_pages", orchestrator)
        self.assertIn("buddy_fallback_free_workspace_audit", orchestrator)
        self.assertIn(
            "Buddy-fallback allocator metadata workspace dependency range",
            mapping_inventory,
        )

    def test_each_metadata_workspace_has_a_dedicated_qemu_fault_injection(self) -> None:
        cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text(encoding="utf-8") + (ROOT / "src/boot/orchestrator/phases.rs").read_text(encoding="utf-8"))
        ci = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        qemu = (ROOT / "scripts/test-qemu.sh").read_text(encoding="utf-8")
        stack = (ROOT / "scripts/check-stack-telemetry.py").read_text(encoding="utf-8")
        summary = (ROOT / "scripts/render-qemu-summary.sh").read_text(encoding="utf-8")
        workspaces = (
            "free-blocks",
            "bitmap",
            "prepared-descriptors",
            "committed-descriptors",
        )
        for workspace in workspaces:
            feature = f"qemu-buddy-capacity-{workspace}-test"
            self.assertIn(f'{feature} = ["qemu-buddy-page-table-test"]', cargo)
            self.assertIn(f"qemu-buddy-capacity-{workspace}-test", orchestrator)
            self.assertIn(workspace, ci)
            self.assertIn(f"buddy-capacity-{workspace}", summary)
        self.assertIn("QEMU_EXPECT_BUDDY_CAPACITY_FALLBACK", qemu)
        self.assertIn("ZYROS_BUDDY_CAPACITY_FALLBACK_PASSED", qemu)
        self.assertIn("post_pmm_capacity_fallback", qemu)
        self.assertIn("post_pmm_capacity_fallback", stack)

    def test_non_capacity_errors_remain_fail_closed(self) -> None:
        source = ((ROOT / "src/boot/orchestrator/mod.rs").read_text(encoding="utf-8") + (ROOT / "src/boot/orchestrator/phases.rs").read_text(encoding="utf-8"))
        fallback_module = (
            ROOT / "src/boot/orchestrator/buddy_capacity_fallback.rs"
        ).read_text(encoding="utf-8")
        fallback = source.index("Err(BuddyBatchPreflightError::WorkspaceCapacity) =>")
        fail_closed = source.index(
            "Err(error) => {\n                // Corruption, invalid plans/layout, ownership failures, and",
            fallback,
        )
        block = source[fallback:fail_closed]
        self.assertIn("buddy_capacity_fallback::restore_pmm_after_capacity_failure(", block)
        self.assertNotIn("WorkspaceLayout", fallback_module)
        self.assertNotIn("ArithmeticOverflow", fallback_module)
        self.assertIn("restored_domain", fallback_module)
        self.assertIn("Corruption, invalid plans/layout, ownership failures, and", source[fail_closed:])
        self.assertIn("ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED", source[fail_closed:])

    def test_qemu_fallback_profile_skips_final_buddy_commit_inventory(self) -> None:
        qemu = (ROOT / "scripts/test-qemu.sh").read_text(encoding="utf-8")
        start = qemu.index(
            'if [[ "$EXPECT_CR3_ROLLBACK_TEST" != "1" && -z "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]'
        )
        end = qemu.index('\nBUDDY_METADATA_LINE=', start)
        audit = qemu[start:end]
        self.assertIn('BUDDY-OWNERSHIP-COMMIT', audit)
        self.assertIn('BUDDY-COMMITTED-ZONE', audit)
        self.assertIn('elif [[ -n "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]', audit)
        self.assertIn('capacity-fallback profile unexpectedly committed Buddy ownership', audit)
        self.assertIn('ZYROS_BUDDY_OWNERSHIP_COMMITTED', audit)

    def test_normal_profile_still_requires_buddy_commit_inventory(self) -> None:
        qemu = (ROOT / "scripts/test-qemu.sh").read_text(encoding="utf-8")
        start = qemu.index(
            'if [[ "$EXPECT_CR3_ROLLBACK_TEST" != "1" && -z "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]'
        )
        end = qemu.index('\nBUDDY_METADATA_LINE=', start)
        audit = qemu[start:end]
        self.assertIn('BUDDY_COMMIT_LINE=', audit)
        self.assertIn('committed=1 pmm_restoration=forbidden', audit)
        self.assertIn('BUDDY-COMMITTED-ZONE', audit)

    def test_metadata_guard_accepts_rustfmt_generic_trailing_comma(self) -> None:
        metadata = (ROOT / "scripts/check-project-metadata.py").read_text(encoding="utf-8")
        self.assertIn("stress_workspace_matches = re.search(", metadata)
        self.assertIn("ClaimedBuddyZoneAllocation<'_,'_,'_,'_,_>,?>;4", metadata)

    def test_memory_core_capacity_failures_release_claims_and_restore_allocator(self) -> None:
        source = (ROOT / "crates/zyros-memory-core/src/integration_tests.rs").read_text(
            encoding="utf-8"
        )
        start = source.index("fn failed_buddy_construction_releases_plan_claim_and_allows_pmm_rollback")
        end = source.index("#[test]", start)
        block = source[start:end]
        self.assertIn("BuddyAllocatorError::FreeListTooSmall", block)
        self.assertIn("BuddyAllocatorError::BitmapTooSmall", block)
        self.assertIn(".into_domain_parts()", block)
        self.assertIn(".allocate_frame()", block)
        self.assertIn(".free_frame(probe)", block)
        self.assertIn("after_probe.is_consistent()", block)


if __name__ == "__main__":
    unittest.main()
