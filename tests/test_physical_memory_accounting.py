#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for read-only physical-memory accounting."""

from __future__ import annotations

import copy
import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

from physical_memory_accounting import (  # noqa: E402
    PhysicalMemoryAccountingError,
    collect_accounting,
    render_markdown,
    write_report,
)


SERIAL = """\
[BOOT] memory_regions=3 hhdm_offset=0xffff800000000000 retained_bootloader_pointers=0
[ACPI-ROOT] available=1 kind=RSDT physical=0x1000 revision=1 length=44 entries=1 checksum=valid
[MEM] provider=ZyrOS-owned snapshot source=Limine
[MEM] entries=3
[MEM] #0 base=0x0000000000001000 length=0x0000000000010000 type=USABLE
[MEM] #1 base=0x0000000000011000 length=0x0000000000004000 type=BOOTLOADER_RECLAIMABLE
[MEM] #2 base=0x0000000000015000 length=0x0000000000002000 type=RESERVED
[MEM] usable_regions=1 usable_bytes=0x0000000000010000
[RESERVATION] records=1 claim_bytes=4096 kernel_owned_records=1 bootloader_owned_records=0 firmware_owned_records=0 device_owned_records=0 unknown_owned_records=0
[RECLAIM] regions=1 raw_bytes=16384 active_page_table_frames=1 bootloader_page_table_frames=1 descriptor_table_pages=0 task_state_segment_pages=0 direct_map_regions=2 reservation_records=1
[PMM] frame_size=0x0000000000001000 total_frames=19 usable_frames=16 reclaimed_bootloader_frames=3 bootloader_reserved_frames=1 free_storage_capacity=32 reserved_frames=1 reservation_records=1
[MEMORY] active_page_table_frames=1 bootloader_reclaimable=1 other_protected=0
[MEMORY] hhdm_regions=2 mapping_spans=20 bytes_audited=81920
[HHDM-AUDIT] regions=2 pages=20 bytes=81920
[BUDDY-PLAN] zones=2 frames=19 max_order=4 largest_zone_frames=16
[BUDDY-METADATA] zones=2 frames=19 bitmap_words=1 free_block_slots=19 claim_words=1 raw_bytes=384
[BUDDY-BATCH-PREFLIGHT] zones=2 frames=19 prepared=2 audited=2 free_block_slots=19 bitmap_words=1 prepared_slot_bytes=16 prepared_required_bytes=32 prepared_capacity_bytes=128 committed_slot_bytes=16 committed_required_bytes=32 committed_capacity_bytes=128 manager_preflight=1 committed=0 restored=1
[PMM-LATE-QUIESCENCE] consistent=1 quiescent=1 allocated=0 frames=19 issued=3 reusable=2 claims_clear=1 interrupts_disabled=1
[BUDDY-OWNERSHIP-COMMIT] zones=2 frames=19 claims=2 committed=1 pmm_restoration=forbidden
[BUDDY-COMMITTED-ZONE] index=0 base=0x0000000000001000 free=9 allocated=1 class=1
[BUDDY-COMMITTED-ZONE] index=1 base=0x000000000000b000 free=9 allocated=0 class=1
[PMM-CRITICAL-TABLES-RETAINED] capacity=4 used=1 retained=1 returned=3 root_active_production=1
[PAGING] kernel_image_pages=4 total_critical_pages=5
[PAGING] critical_pages_mapped=4 critical_mappings_verified=5
[PAGING] detached_root=0x0000000000012000 levels=4 physical_bits=40 mappings=10 table_frames_used=1 table_frames_capacity=4 table_frames_available=3
[BUDDY-PHYSICAL-ALIASES] entries=2 hhdm_pages=1 kernel_image_pages=1 executable_entries=1 wx_entries_before=1 writable_table_pages=0 mutation=committed
[DESC] TR=0x48 GDTR.base=0xffffffff80256010 GDTR.limit=0x7 IDTR.base=0xffffffff80223840 IDTR.limit=0xff
[KIMG] total_pages=4 writable_executable_pages=0
[STACK] phase=final_runtime_ready stack_bytes=81920 high_water_bytes=1000 headroom_bytes=80664 canary_bytes=256
"""


def workspace_entry(identifier: str, capacity: int, element_size: int) -> dict[str, object]:
    return {
        "id": identifier,
        "capacity": capacity,
        "element_size_bytes": element_size,
    }


WORKSPACES = {
    "schema_version": 1,
    "entries": [
        workspace_entry("buddy-free-blocks", 32, 16),
        workspace_entry("buddy-bitmap", 4, 8),
        workspace_entry("buddy-zone-plans", 4, 32),
        workspace_entry("buddy-zone-claims", 2, 8),
        workspace_entry("buddy-prepared-descriptors", 16, 8),
        workspace_entry("buddy-committed-descriptors", 16, 8),
        workspace_entry("pmm-free", 32, 8),
        workspace_entry("memory-reservations", 8, 32),
        workspace_entry("active-page-table-frames", 4, 16),
        workspace_entry("critical-table-frame-tokens", 4, 24),
        workspace_entry("buddy-alias-inventory", 8, 64),
        workspace_entry("critical-mapping-workspace", 16, 16),
        workspace_entry("critical-page-workspace", 16, 8),
        workspace_entry("kernel-gdt", 16, 8),
        workspace_entry("kernel-idt", 256, 16),
    ],
}

FOOTPRINT = {
    "provenance": {
        "source_commit": "abc123",
        "ci_run_id": "42",
        "rust_toolchain": "rustc test",
        "target_triple": "x86_64-unknown-none",
        "build_profile": "release",
        "qemu_guest_ram_mib": 256,
    },
    "image": {"file_size_bytes": 1000, "sha256": "0" * 64},
    "program_headers": {"summary": {"pt_load_virtual_union_bytes": 8192}},
    "sections": {"summary": {"allocated_nobits_bytes": 4096}},
}


class PhysicalMemoryAccountingTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.workspace_path = Path(self.temporary.name) / "workspaces.json"
        self.workspace_path.write_text(json.dumps(WORKSPACES), encoding="utf-8")

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def collect(self, serial: str = SERIAL, footprint: dict | None = None) -> dict:
        return collect_accounting(
            serial,
            copy.deepcopy(FOOTPRINT if footprint is None else footprint),
            self.workspace_path,
        )

    def test_valid_report_reconciles_map_pmm_hhdm_and_buddy(self) -> None:
        report = self.collect()
        self.assertEqual(report["memory_map"]["entry_count"], 3)
        self.assertEqual(report["memory_map"]["categories"]["USABLE"]["bytes"], 65536)
        self.assertEqual(report["memory_map"]["categories"]["BOOTLOADER_RECLAIMABLE"]["bytes"], 16384)
        self.assertEqual(report["pmm"]["total_frames"], 19)
        self.assertEqual(report["pmm"]["total_bytes"], 19 * 4096)
        self.assertEqual(report["pmm"]["reserved_bytes_in_allocatable_ranges"], 4096)
        self.assertEqual(report["direct_map"]["audited_bytes"], 20 * 4096)
        self.assertEqual(report["buddy"]["committed_snapshot"]["free_frames"], 18)
        self.assertEqual(report["buddy"]["committed_snapshot"]["allocated_frames"], 1)
        self.assertTrue(report["page_tables"]["candidate_root_activated_production"])
        self.assertEqual(report["page_tables"]["critical_table_workspace"]["retained_slots"], 1)
        self.assertEqual(report["pmm"]["quiescent_snapshot"]["never_issued_frames"], 16)
        self.assertEqual(report["pmm"]["quiescent_snapshot"]["retained_table_frames"], 1)

    def test_production_profile_can_omit_validation_only_alias_inventory(self) -> None:
        production = "\n".join(
            line for line in SERIAL.splitlines()
            if not line.startswith("[BUDDY-PHYSICAL-ALIASES]")
            and not line.startswith("[BUDDY-PHYSICAL-ALIASES-POST]")
        )
        report = self.collect(production)
        observed = {item["workspace_id"] for item in report["workspace_observations"]}
        self.assertNotIn("buddy-alias-inventory", observed)

    def test_unaligned_map_edges_are_reported_without_fabricating_frames(self) -> None:
        unaligned = SERIAL.replace(
            "base=0x0000000000001000 length=0x0000000000010000",
            "base=0x0000000000001001 length=0x000000000000ffff",
        )
        unaligned = unaligned.replace("usable_bytes=0x0000000000010000", "usable_bytes=0x000000000000ffff")
        unaligned = unaligned.replace("total_frames=19 usable_frames=16", "total_frames=18 usable_frames=15")
        unaligned = unaligned.replace("frames=19 issued=3", "frames=18 issued=3")
        unaligned = unaligned.replace("free_block_slots=19", "free_block_slots=18")
        unaligned = unaligned.replace("zones=2 frames=19", "zones=2 frames=18")
        unaligned = unaligned.replace("raw_bytes=384", "raw_bytes=368")
        unaligned = unaligned.replace("bytes_audited=81920", "bytes_audited=81919")
        unaligned = unaligned.replace("bytes=81920", "bytes=81919")
        unaligned = unaligned.replace("free=9 allocated=0", "free=8 allocated=0")
        report = self.collect(unaligned)
        self.assertEqual(
            report["pmm"]["alignment_excluded_bytes_from_allocatable_map_ranges"],
            4095,
        )
        self.assertEqual(report["pmm"]["total_frames"], 18)

    def test_workspace_observations_compare_requirements_with_declared_capacity(self) -> None:
        report = self.collect()
        observed = {item["workspace_id"]: item for item in report["workspace_observations"]}
        self.assertEqual(observed["buddy-free-blocks"]["headroom"], 13)
        self.assertEqual(observed["buddy-free-blocks"]["utilization_percent"], 59.38)
        self.assertEqual(observed["memory-reservations"]["observed"], 1)
        self.assertEqual(observed["critical-table-frame-tokens"]["observed"], 1)

    def test_report_explicitly_separates_non_additive_accounting_domains(self) -> None:
        report = self.collect()
        self.assertFalse(report["reservations"]["claim_bytes_sum_is_unique"])
        self.assertIsNone(report["pmm"]["quiescent_snapshot"]["peak_concurrent_allocated_frames"])
        self.assertIn("not installed physical RAM", " ".join(report["limitations"]))
        self.assertIn("physical RAM consumption", report["direct_map"]["note"])

    def test_overlapping_memory_map_ranges_are_rejected(self) -> None:
        broken = SERIAL.replace(
            "base=0x0000000000011000 length=0x0000000000004000",
            "base=0x0000000000010000 length=0x0000000000004000",
        )
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "overlaps"):
            self.collect(broken)

    def test_pmm_frame_mismatch_is_rejected(self) -> None:
        broken = SERIAL.replace("total_frames=19 usable_frames=16", "total_frames=20 usable_frames=16")
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "PMM total-frame"):
            self.collect(broken)

    def test_incomplete_reservation_parity_is_rejected(self) -> None:
        broken = SERIAL.replace("reserved_frames=1 reservation_records=1", "reserved_frames=1 reservation_records=2")
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "PMM and reservation ledger record counts differ"):
            self.collect(broken)

    def test_duplicate_required_diagnostic_is_rejected(self) -> None:
        broken = SERIAL + "\n" + "[PMM] frame_size=0x1000 total_frames=19 usable_frames=16 reclaimed_bootloader_frames=3 bootloader_reserved_frames=1 free_storage_capacity=32 reserved_frames=1 reservation_records=1\n"
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "exactly one"):
            self.collect(broken)

    def test_buddy_zone_frame_mismatch_is_rejected(self) -> None:
        broken = SERIAL.replace("free=9 allocated=0", "free=8 allocated=0")
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "Buddy committed-zone frame totals"):
            self.collect(broken)

    def test_buddy_metadata_size_must_match_registered_element_sizes(self) -> None:
        broken = SERIAL.replace("claim_words=1 raw_bytes=384", "claim_words=1 raw_bytes=385")
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "raw metadata bytes"):
            self.collect(broken)

    def test_workspace_capacity_overrun_is_rejected(self) -> None:
        broken = SERIAL.replace("free_block_slots=19", "free_block_slots=33")
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "free-block slot requirement"):
            self.collect(broken)

    def test_non_normal_profile_is_not_accepted_as_the_baseline(self) -> None:
        with self.assertRaisesRegex(PhysicalMemoryAccountingError, "only the normal"):
            collect_accounting(SERIAL, copy.deepcopy(FOOTPRINT), self.workspace_path, profile="exception")

    def test_markdown_and_json_artifacts_are_written(self) -> None:
        report = self.collect()
        markdown = render_markdown(report)
        self.assertIn("Memory-map categories", markdown)
        self.assertIn("Reservation claim_bytes_sum", markdown)
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary)
            write_report(report, output)
            self.assertTrue((output / "physical-memory-accounting.json").is_file())
            self.assertTrue((output / "physical-memory-accounting.md").is_file())


if __name__ == "__main__":
    unittest.main()
