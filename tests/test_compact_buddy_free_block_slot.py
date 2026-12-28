from __future__ import annotations

import json
import re
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


class CompactBuddyFreeBlockSlotTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.buddy_source = (ROOT / "crates/zyros-memory-core/src/buddy.rs").read_text(
            encoding="utf-8"
        )
        cls.workspace_source = (ROOT / "src/boot/workspaces.rs").read_text(
            encoding="utf-8"
        )
        cls.registry = json.loads(
            (ROOT / "docs/resource-workspaces.json").read_text(encoding="utf-8")
        )

    def test_slot_uses_explicit_occupancy_instead_of_option_payload(self) -> None:
        match = re.search(
            r"pub struct BuddyFreeBlockSlot\s*\{(?P<body>.*?)\n\}",
            self.buddy_source,
            flags=re.DOTALL,
        )
        self.assertIsNotNone(match)
        body = match.group("body")
        self.assertIn("start_frame: u64", body)
        self.assertIn("order: u8", body)
        self.assertIn("occupied: bool", body)
        self.assertNotIn("Option<FreeBlock>", body)

    def test_compact_layout_has_compile_time_and_rust_unit_guards(self) -> None:
        self.assertIn(
            "const _: () = assert!(core::mem::size_of::<BuddyFreeBlockSlot>() == 16);",
            self.buddy_source,
        )
        self.assertIn(
            "fn free_block_slot_uses_compact_explicit_occupancy_layout()",
            self.buddy_source,
        )

    def test_workspace_capacity_is_preserved_and_registry_matches_layout(self) -> None:
        self.assertIn("const BUDDY_FREE_BLOCK_STORAGE_CAPACITY: usize = 1_048_576;", self.workspace_source)
        entry = next(
            item for item in self.registry["entries"] if item["id"] == "buddy-free-blocks"
        )
        self.assertEqual(entry["capacity"], 1_048_576)
        self.assertEqual(entry["element_size_bytes"], 16)

    def test_accounting_fixture_uses_compact_slot_byte_count(self) -> None:
        fixture = (ROOT / "tests/test_physical_memory_accounting.py").read_text(
            encoding="utf-8"
        )
        self.assertIn("free_block_slots=19 claim_words=1 raw_bytes=384", fixture)
        self.assertIn('workspace_entry("buddy-free-blocks", 32, 16)', fixture)


if __name__ == "__main__":
    unittest.main()
