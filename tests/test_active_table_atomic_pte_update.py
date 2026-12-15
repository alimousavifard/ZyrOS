#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Source contracts for atomic active-page-table PTE updates."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "src" / "arch" / "x86_64" / "buddy_page_table.rs"


class ActiveTableAtomicPteUpdateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.source = SOURCE.read_text(encoding="utf-8")

    def function(self, name: str, next_name: str) -> str:
        start = self.source.index(f"fn {name}(")
        end = self.source.index(f"\nfn {next_name}(", start)
        return self.source[start:end]

    def test_atomic_update_uses_aligned_atomic_u64_and_bounded_strong_cas(self) -> None:
        helper = self.function(
            "update_active_table_pte_atomic_preserving_ad",
            "verify_active_table_pte_atomic_update_contract",
        )
        self.assertIn("MAX_ACTIVE_TABLE_PTE_CAS_ATTEMPTS", helper)
        self.assertIn("entry.load(Ordering::Acquire)", helper)
        self.assertIn("entry.compare_exchange(", helper)
        self.assertIn("Ordering::AcqRel", helper)
        self.assertIn("Ordering::Acquire", helper)
        self.assertIn("HARDWARE_UPDATED_PTE_BITS", helper)
        self.assertIn("observed & HARDWARE_UPDATED_PTE_BITS", helper)
        self.assertIn("Err(actual)", helper)
        self.assertNotIn("compare_exchange_weak", helper)

    def test_deterministic_probe_covers_publish_rollback_and_unexpected_bits(self) -> None:
        probe = self.function(
            "verify_active_table_pte_atomic_update_contract",
            "update_active_table_pte_atomic_at",
        )
        self.assertIn("publish_retries != 2", probe)
        self.assertIn("restore_retries != 2", probe)
        self.assertIn("HARDWARE_UPDATED_PTE_BITS", probe)
        self.assertIn("unexpected_entry", probe)
        self.assertIn("ZYROS_ACTIVE_TABLE_PTE_ATOMIC_UPDATE_PASSED", probe)

    def test_active_pte_loads_are_atomic_and_pointer_alignment_is_checked(self) -> None:
        loader = self.function(
            "load_active_table_pte_atomic",
            "update_active_table_pte_atomic_preserving_ad",
        )
        self.assertIn("align_of::<AtomicU64>()", loader)
        self.assertIn("AtomicU64::from_ptr", loader)
        self.assertIn("entry.load(Ordering::Acquire)", loader)

    def test_real_active_pte_updates_do_not_use_volatile_read_modify_write(self) -> None:
        collector = self.function(
            "collect_active_table_nx_snapshots",
            "audit_active_table_nx_aliases",
        )
        rollback = self.function(
            "rollback_active_table_nx_transaction",
            "commit_active_table_hhdm_nx_transition",
        )
        transaction = self.function(
            "commit_active_table_hhdm_nx_transition",
            "align_up",
        )
        self.assertIn("load_active_table_pte_atomic", collector)
        self.assertIn("load_active_table_pte_atomic", rollback)
        self.assertIn("update_active_table_pte_atomic_at", rollback)
        self.assertIn("load_active_table_pte_atomic", transaction)
        self.assertIn("update_active_table_pte_atomic_at", transaction)
        self.assertNotIn("read_volatile", collector)
        self.assertNotIn("write_volatile", rollback)
        self.assertNotIn("read_volatile", transaction)
        self.assertNotIn("write_volatile", transaction)

    def test_atomic_contract_probe_runs_before_active_pte_snapshot_or_mutation(self) -> None:
        transaction = self.function(
            "commit_active_table_hhdm_nx_transition",
            "align_up",
        )
        probe = transaction.index("verify_active_table_pte_atomic_update_contract()?")
        snapshot = transaction.index("collect_active_table_nx_snapshots(")
        publish = transaction.index("update_active_table_pte_atomic_at(")
        self.assertLess(probe, snapshot)
        self.assertLess(snapshot, publish)
        self.assertIn("MAX_ACTIVE_TABLE_NX_FRAMES", transaction)


if __name__ == "__main__":
    unittest.main()
