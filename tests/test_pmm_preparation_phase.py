#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression checks for the K-04C1 typed PMM-preparation phase."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
PMM_PREPARATION = ROOT / "src" / "boot" / "orchestrator" / "pmm_preparation.rs"
BUDDY_REHEARSAL = ROOT / "src" / "boot" / "orchestrator" / "buddy_rehearsal.rs"


class PmmPreparationPhaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.orchestrator = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        self.phase = PMM_PREPARATION.read_text(encoding="utf-8")
        self.rehearsal = BUDDY_REHEARSAL.read_text(encoding="utf-8")

    def test_phase_is_registered_and_owns_reclaim_and_initial_pmm_construction(self) -> None:
        self.assertIn("mod pmm_preparation;", self.orchestrator)
        self.assertIn("pmm_preparation::prepare_reclaim_map(", self.orchestrator)
        self.assertIn("pmm_preparation::initialize_allocator(", self.orchestrator)
        self.assertIn("BootloaderReclaimMap::prepare(", self.phase)
        self.assertIn("PhysicalMemoryDomain::claim_exclusive(", self.phase)
        self.assertIn("PhysicalFrameAllocator::new_with_reservations(", self.phase)
        self.assertNotIn("BootloaderReclaimMap::prepare(", self.orchestrator)
        self.assertNotIn("PhysicalMemoryDomain::claim_exclusive(", self.orchestrator)
        self.assertIn("PhysicalFrameAllocator::new_with_reservations(", self.rehearsal)
        fallback = (
            ROOT / "src/boot/orchestrator/buddy_capacity_fallback.rs"
        ).read_text(encoding="utf-8")
        self.assertNotIn(
            "memory::PhysicalFrameAllocator::new_with_reservations(",
            self.orchestrator,
        )
        self.assertIn("PhysicalFrameAllocator::new_with_reservations(", fallback)
        self.assertIn(
            "buddy_capacity_fallback::restore_pmm_after_capacity_failure(",
            self.orchestrator,
        )
        self.assertIn("PhysicalFrameAllocator::new_with_reservations(", self.rehearsal)
        self.assertIn("handoff_domain.into_domain_parts()", self.rehearsal)

    def test_reclaim_report_is_emitted_before_domain_claim_and_pmm_report(self) -> None:
        reclaim_prepare = self.orchestrator.index(
            "pmm_preparation::prepare_reclaim_map("
        )
        reclaim_report = self.orchestrator.index('"[RECLAIM] regions="')
        pmm_initialize = self.orchestrator.index(
            "pmm_preparation::initialize_allocator("
        )
        pmm_report = self.orchestrator.index('"[PMM] frame_size="')
        self.assertLess(reclaim_prepare, reclaim_report)
        self.assertLess(reclaim_report, pmm_initialize)
        self.assertLess(pmm_initialize, pmm_report)

    def test_reclaim_map_is_typed_and_retains_its_original_report(self) -> None:
        self.assertIn("pub(super) struct ReclaimMapEvidence", self.phase)
        self.assertIn(
            "BootloaderReclaimMap<BootInfoSnapshot>", self.phase
        )
        self.assertIn("BootloaderReclaimReport", self.phase)
        self.assertIn(
            "boot_info: BootInfoSnapshot,\n"
            "    reservations: &MemoryReservationRegistry<'_>,\n"
            "    evidence: BootloaderReclaimEvidence,",
            self.phase,
        )
        self.assertIn("let report = memory_map.report();", self.phase)
        self.assertIn("pub(super) const fn report(", self.phase)

    def test_pmm_report_preserves_all_original_serial_counters(self) -> None:
        report_fields = (
            "frame_size_bytes",
            "total_frames",
            "usable_frames",
            "reclaimed_bootloader_frames",
            "bootloader_reserved_frames",
            "free_storage_capacity",
            "reserved_frames",
            "reservation_records",
        )
        for field in report_fields:
            self.assertIn(f"pub(super) {field}: u64", self.phase)
            self.assertIn(f"pmm_report.{field}", self.orchestrator)

    def test_fail_closed_errors_keep_the_original_context_and_debug_markers(self) -> None:
        for marker in (
            "ZYROS_BOOTLOADER_RECLAIM_MAP_FAILED",
            "ZYROS_PHYSICAL_MEMORY_DOMAIN_CLAIM_FAILED",
            "ZYROS_FRAME_ALLOCATOR_INIT_FAILED",
            "ZYROS_BOOTLOADER_RECLAIM_PMM_FAILED",
        ):
            self.assertIn(marker, self.orchestrator + self.phase)
        self.assertIn("Physical-memory domain claim", self.phase)
        self.assertIn("Physical frame allocator", self.phase)
        self.assertIn(
            "Bootloader reclaim did not preserve dependencies and admit free frames.",
            self.phase,
        )
        self.assertIn("error.context()", self.orchestrator)
        self.assertIn("error.detail()", self.orchestrator)
        self.assertIn("error.debug_marker()", self.orchestrator)

    def test_phase_borrows_existing_registry_and_fixed_workspace(self) -> None:
        self.assertIn(
            "reservations: &'allocator MemoryReservationRegistry<'slots>",
            self.phase,
        )
        self.assertIn("free_storage: &'allocator mut [u64]", self.phase)
        self.assertIn("owner: &'allocator PhysicalMemoryDomainOwner", self.phase)
        self.assertNotIn("Vec<", self.phase)
        self.assertNotIn("Box<", self.phase)
        self.assertNotIn("alloc::", self.phase)
        self.assertNotIn("std::", self.phase)

    def test_phase_helpers_are_non_inlined_and_do_not_commit_buddy_ownership(self) -> None:
        self.assertGreaterEqual(self.phase.count("#[inline(never)]"), 2)
        for forbidden in (
            "plan_zones(",
            "claim_zone_plans(",
            "prepare_buddy_batch_preflight(",
            "into_handoff_domain(",
            "commit(",
        ):
            self.assertNotIn(forbidden, self.phase)


if __name__ == "__main__":
    unittest.main()
