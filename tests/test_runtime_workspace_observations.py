#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for cross-profile runtime workspace observations."""

from __future__ import annotations

import copy
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS = ROOT / "scripts"
sys.path.insert(0, str(SCRIPTS))

from runtime_workspace_observations import (  # noqa: E402
    FALLBACK_PROFILES,
    PROFILE_ORDER,
    collect_report,
    render_markdown,
)

WORKSPACE_REGISTRY = ROOT / "docs" / "resource-workspaces.json"
FOOTPRINT = {
    "provenance": {
        "source_commit": "abc123",
        "ci_run_id": "42",
        "rust_toolchain": "rustc test",
        "target_triple": "x86_64-unknown-none",
        "build_profile": "release",
        "qemu_guest_ram_mib": 256,
    }
}


def make_serial(profile: str) -> str:
    total_frames = 1024 if profile == "cr3-rollback" else 19
    usable_frames = total_frames - 3
    bitmap_words = 16 if profile == "cr3-rollback" else 1
    metadata_bytes = total_frames * 16 + bitmap_words * 8 + 2 * 32 + 8
    max_order = 10 if profile == "cr3-rollback" else 4
    largest_zone_frames = 1024 if profile == "cr3-rollback" else 16
    lines = [
        "[BOOT] memory_regions=3 hhdm_offset=0xffff800000000000 retained_bootloader_pointers=0",
        "[MEM] entries=3",
        "[ACPI-ROOT] available=1 kind=RSDT physical=0x1000 revision=1 length=44 entries=1 checksum=valid",
        "[RESERVATION] records=1 claim_bytes=4096 kernel_owned_records=1 bootloader_owned_records=0 firmware_owned_records=0 device_owned_records=0 unknown_owned_records=0 active_table_frames=1",
        "[MEMORY] active_page_table_frames=1 bootloader_reclaimable=1 other_protected=0",
        f"[PMM] frame_size=0x1000 total_frames={total_frames} usable_frames={usable_frames} reclaimed_bootloader_frames=3 bootloader_reserved_frames=1 free_storage_capacity=640 reserved_frames=1 reservation_records=1",
        f"[BUDDY-PLAN] zones=2 frames={total_frames} max_order={max_order} largest_zone_frames={largest_zone_frames}",
        f"[BUDDY-METADATA] zones=2 frames={total_frames} bitmap_words={bitmap_words} free_block_slots={total_frames} claim_words=1 raw_bytes={metadata_bytes}",
        f"[BUDDY-BATCH-PREFLIGHT] zones=2 frames={total_frames} prepared=2 audited=2 free_block_slots={total_frames} bitmap_words={bitmap_words} prepared_slot_bytes=16 prepared_required_bytes=32 prepared_capacity_bytes=65536 committed_slot_bytes=16 committed_required_bytes=32 committed_capacity_bytes=65536 manager_preflight=1 committed=0 restored=1",
        "[PAGING] critical_pages_mapped=4 critical_mappings_verified=5",
        "[PAGING] detached_root=0x12000 levels=4 physical_bits=40 mappings=10 table_frames_used=1 table_frames_capacity=512 table_frames_available=511",
        "[BUDDY-PHYSICAL-ALIASES] entries=2 hhdm_pages=1 kernel_image_pages=1 executable_entries=1 wx_entries_before=1 writable_table_pages=0 mutation=committed",
        "[BUDDY-PHYSICAL-ALIASES-POST] entries=2 hhdm_pages=1 kernel_image_pages=1 executable_entries=0 wx_entries=0 writable_table_pages=0 status=verified",
    ]
    if profile == "normal":
        lines = [
            line for line in lines
            if not line.startswith("[BUDDY-PHYSICAL-ALIASES]")
            and not line.startswith("[BUDDY-PHYSICAL-ALIASES-POST]")
        ]
    if profile == "cr3-rollback":
        lines.extend(
            [
                "[PMM-LATE-CHECK] mode=cr3-rollback-test consistent=1 allocated=512 candidate_frames=512 candidate_used=1 candidate_available=511 claims_clear=1 interrupts_disabled=1 quiescence=deferred",
                "[CR3-POST-RESUME-WORKSPACE] capacity=512 expected_capacity=512 used=1 expected_used=1 available=511 expected_available=511 used_plus_available_valid=1 mappings=10 expected_mappings=10 slots=512 active_slots=1 unique_aligned_frames=1 frame_issue_index=18446744073709551615 frame_issue_kind=0 frame_issue_address=0x0 capacity_match=1 used_match=1 available_match=1 mapping_count_match=1 slots_match=1 active_slots_match=1 workspace_verified=1",
                "[CR3-POST-RESUME-PMM] consistent=1 allocated=512 expected_allocated=512 total=1024 expected_total=1024 issued=517 reusable=5 never_issued_present=1 never_issued=507 allocated_match=1 total_match=1 claims_clear=1 interrupts_disabled=1 verified=1",
                "[PMM-CR3-POST-RESUME] consistent=1 allocated=512 candidate_frames=512 candidate_used=1 candidate_available=511 workspace_slots=512 active_slots=1 unique_frames=1 root_slot_verified=1 mappings=10 candidate_root=0x12000 active_root=0xffd000 root_verified=1 kernel_translation_verified=1 stack_translation_verified=1 claims_clear=1 interrupts_disabled=1 quiescence=deferred status=verified",
            ]
        )
    else:
        lines.extend(
            [
                "[PMM-LATE-CHECK] consistent=1 quiescent=1 allocated=0 total=19 expected=19 issued=3 reusable=2 claims_clear=1 interrupts_disabled=1 candidate_table_capacity=512 candidate_table_used=1 candidate_table_available=511 failed_mask=0",
                "[PMM-LATE-QUIESCENCE] consistent=1 quiescent=1 allocated=0 frames=19 issued=3 reusable=2 claims_clear=1 interrupts_disabled=1",
                "[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=1 retained=1 returned=511 root_active_production=1",
            ]
        )
        if profile in FALLBACK_PROFILES:
            workspace = FALLBACK_PROFILES[profile]
            lines.append(
                f"[BUDDY-CAPACITY-FAULT-INJECTION] workspace={workspace}"
            )
            lines.append(
                f"[BUDDY-CAPACITY-FALLBACK] workspace={workspace} frames=19 reservations=1 pmm_probe=1 committed=0 restored=1"
            )
        else:
            lines.extend(
                [
                    "[BUDDY-OWNERSHIP-COMMIT] zones=2 frames=19 claims=2 committed=1 pmm_restoration=forbidden",
                    "[BUDDY-COMMITTED-ZONE] index=0 base=0x1000 free=9 allocated=1 class=1",
                    "[BUDDY-COMMITTED-ZONE] index=1 base=0xb000 free=9 allocated=0 class=1",
                    "[BUDDY-RUNTIME-STRESS] orders=0,1,2,3 allocations=4 allocated_frames=15 aligned=1 disjoint=1 freed=4 free_frames=18 coalesced=1 committed=1",
                ]
            )
    return "\n".join(lines) + "\n"


class RuntimeWorkspaceObservationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.profiles = {name: make_serial(name) for name in PROFILE_ORDER}

    def collect(self, profiles: dict[str, str] | None = None) -> dict:
        return collect_report(
            copy.deepcopy(self.profiles if profiles is None else profiles),
            copy.deepcopy(FOOTPRINT),
            WORKSPACE_REGISTRY,
        )

    def test_all_nine_profiles_produce_a_provenanced_report(self) -> None:
        report = self.collect()
        self.assertEqual(report["provenance"]["source_commit"], "abc123")
        self.assertEqual(report["profile_count"], 9)
        self.assertEqual(
            [item["profile"] for item in report["profiles"]],
            list(PROFILE_ORDER),
        )
        summary = {
            item["workspace_id"]: item
            for item in report["cross_profile_workspace_summary"]
        }
        self.assertEqual(summary["buddy-free-blocks"]["max_observed"], 1024)
        self.assertEqual(summary["buddy-free-blocks"]["capacity"], 1048576)
        self.assertEqual(summary["pmm-free"]["max_observed"], 5)
        self.assertEqual(summary["buddy-alias-inventory"]["max_observed"], 2)
        self.assertNotIn("buddy-alias-inventory", report["profiles"][0]["workspaces"])
        self.assertIn("buddy-alias-inventory", report["profiles"][1]["workspaces"])
        self.assertEqual(
            report["profiles"][3]["pmm"]["late_snapshot_kind"],
            "post-resume retained-candidate snapshot",
        )

    def test_normal_production_profile_rejects_validation_alias_records(self) -> None:
        profiles = dict(self.profiles)
        profiles["normal"] = make_serial("exception")
        with self.assertRaisesRegex(RuntimeError, "normal production profile unexpectedly includes"):
            self.collect(profiles)

    def test_validation_profile_requires_physical_alias_experiment(self) -> None:
        profiles = dict(self.profiles)
        profiles["exception"] = "\n".join(
            line for line in profiles["exception"].splitlines()
            if not line.startswith("[BUDDY-PHYSICAL-ALIASES]")
            and not line.startswith("[BUDDY-PHYSICAL-ALIASES-POST]")
        )
        with self.assertRaisesRegex(RuntimeError, "missing the Buddy physical-alias experiment"):
            self.collect(profiles)

    def test_missing_profile_is_rejected(self) -> None:
        selected = {key: value for key, value in self.profiles.items() if key != "ist"}
        with self.assertRaisesRegex(RuntimeError, "missing QEMU profile"):
            self.collect(selected)

    def test_unknown_profile_is_rejected(self) -> None:
        selected = dict(self.profiles)
        selected["unexpected"] = make_serial("normal")
        with self.assertRaisesRegex(RuntimeError, "unknown QEMU profile"):
            self.collect(selected)

    def test_duplicate_profile_cli_argument_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            footprint = root / "footprint.json"
            footprint.write_text(json.dumps(FOOTPRINT), encoding="utf-8")
            registry = WORKSPACE_REGISTRY
            log = root / "normal.log"
            log.write_text(make_serial("normal"), encoding="utf-8")
            command = [
                sys.executable,
                str(SCRIPTS / "runtime_workspace_observations.py"),
                "--footprint-json",
                str(footprint),
                "--workspace-registry",
                str(registry),
                "--output-dir",
                str(root / "report"),
                "--profile",
                f"normal={log}",
                "--profile",
                f"normal={log}",
            ]
            result = subprocess.run(command, text=True, capture_output=True, check=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("duplicate QEMU profile", result.stderr)

    def test_buddy_zone_frame_mismatch_is_rejected(self) -> None:
        broken = dict(self.profiles)
        broken["normal"] = broken["normal"].replace(
            "zones=2 frames=19 bitmap_words=1",
            "zones=2 frames=20 bitmap_words=1",
        )
        with self.assertRaisesRegex(RuntimeError, "metadata and plan inventories differ"):
            self.collect(broken)

    def test_buddy_raw_metadata_bytes_must_reconcile(self) -> None:
        broken = dict(self.profiles)
        broken["normal"] = broken["normal"].replace("claim_words=1 raw_bytes=384", "claim_words=1 raw_bytes=385")
        with self.assertRaisesRegex(RuntimeError, "raw metadata bytes"):
            self.collect(broken)

    def test_candidate_token_count_must_match_page_table_inventory(self) -> None:
        broken = dict(self.profiles)
        broken["normal"] = broken["normal"].replace(
            "table_frames_used=1 table_frames_capacity=512",
            "table_frames_used=2 table_frames_capacity=512",
        )
        with self.assertRaisesRegex(RuntimeError, "page-table token inventory.*table_frames_used"):
            self.collect(broken)

    def test_descriptor_capacity_must_match_workspace_registry(self) -> None:
        broken = dict(self.profiles)
        broken["normal"] = broken["normal"].replace(
            "prepared_capacity_bytes=65536",
            "prepared_capacity_bytes=32768",
        )
        with self.assertRaisesRegex(RuntimeError, "prepared descriptor capacity"):
            self.collect(broken)

    def test_capacity_fallback_profile_must_restore_pmm(self) -> None:
        broken = dict(self.profiles)
        broken["buddy-capacity-free-blocks"] = broken[
            "buddy-capacity-free-blocks"
        ].replace("pmm_probe=1 committed=0 restored=1", "pmm_probe=1 committed=0 restored=0")
        with self.assertRaisesRegex(RuntimeError, "restored"):
            self.collect(broken)

    def test_capacity_fallback_requires_the_matching_fault_injection(self) -> None:
        broken = dict(self.profiles)
        broken["buddy-capacity-bitmap"] = broken["buddy-capacity-bitmap"].replace(
            "[BUDDY-CAPACITY-FAULT-INJECTION] workspace=bitmap\n",
            "[BUDDY-CAPACITY-FAULT-INJECTION] workspace=free-blocks\n",
        )
        with self.assertRaisesRegex(RuntimeError, "capacity fault injection.*workspace"):
            self.collect(broken)

    def test_capacity_fallback_must_not_claim_buddy_commit(self) -> None:
        broken = dict(self.profiles)
        broken["buddy-capacity-bitmap"] += (
            "[BUDDY-OWNERSHIP-COMMIT] zones=2 frames=19 claims=2 committed=1 pmm_restoration=forbidden\n"
        )
        with self.assertRaisesRegex(RuntimeError, "capacity fallback"):
            self.collect(broken)

    def test_cr3_candidate_retention_is_not_mislabeled_as_quiescence(self) -> None:
        broken = dict(self.profiles)
        broken["cr3-rollback"] += (
            "[PMM-LATE-QUIESCENCE] consistent=1 quiescent=1 allocated=0 frames=19 issued=3 reusable=2 claims_clear=1 interrupts_disabled=1\n"
        )
        with self.assertRaisesRegex(RuntimeError, "must not be reported as quiescent"):
            self.collect(broken)

    def test_post_mutation_alias_audit_must_be_non_executable_and_verified(self) -> None:
        broken = dict(self.profiles)
        broken["exception"] = broken["exception"].replace("wx_entries=0", "wx_entries=1")
        with self.assertRaisesRegex(RuntimeError, "wx_entries"):
            self.collect(broken)

    def test_committed_zone_totals_must_match_pmm_inventory(self) -> None:
        broken = dict(self.profiles)
        broken["normal"] = broken["normal"].replace("free=9 allocated=0", "free=8 allocated=0")
        with self.assertRaisesRegex(RuntimeError, "committed-zone frame totals"):
            self.collect(broken)

    def test_committed_zone_physical_ranges_must_not_overlap(self) -> None:
        broken = dict(self.profiles)
        broken["normal"] = broken["normal"].replace(
            "index=1 base=0xb000",
            "index=1 base=0xa000",
        )
        with self.assertRaisesRegex(RuntimeError, "ranges overlap or overflow"):
            self.collect(broken)

    def test_workspace_requirement_over_capacity_is_rejected(self) -> None:
        broken = dict(self.profiles)
        broken["normal"] = broken["normal"].replace(
            "free_block_slots=19",
            "free_block_slots=65537",
        )
        with self.assertRaisesRegex(RuntimeError, "free-block requirement"):
            self.collect(broken)

    def test_markdown_does_not_call_observations_temporal_peaks(self) -> None:
        markdown = render_markdown(self.collect())
        self.assertIn("not proven temporal high-water marks", markdown)
        self.assertIn("not live occupancy", markdown)
        self.assertIn("CR3 candidate retained", markdown)


if __name__ == "__main__":
    unittest.main()
