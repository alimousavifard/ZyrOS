# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for the QEMU runtime allocator telemetry collector."""

from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/runtime_allocator_telemetry.py"
SPEC = importlib.util.spec_from_file_location("zyros_runtime_allocator_telemetry", SCRIPT)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError(f"could not load runtime allocator telemetry collector: {SCRIPT}")
COLLECTOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(COLLECTOR)


class RuntimeAllocatorTelemetryTests(unittest.TestCase):
    def write_log(self, text: str) -> Path:
        temporary = tempfile.NamedTemporaryFile("w", encoding="utf-8", delete=False)
        with temporary:
            temporary.write(text)
        self.addCleanup(Path(temporary.name).unlink, missing_ok=True)
        return Path(temporary.name)

    @staticmethod
    def pmm_record(scope: str, *, activity: bool = True) -> str:
        if activity:
            return (
                f"[ALLOCATOR-TELEMETRY] backend=pmm scope={scope} "
                "current_allocated_frames=0 peak_allocated_frames=4 "
                "peak_reusable_slots=4 peak_instance_issued_frames=4 "
                "allocations=5 releases=5 valid=1"
            )
        return (
            f"[ALLOCATOR-TELEMETRY] backend=pmm scope={scope} "
            "current_allocated_frames=0 peak_allocated_frames=0 "
            "peak_reusable_slots=0 peak_instance_issued_frames=0 "
            "allocations=0 releases=0 valid=1"
        )

    @staticmethod
    def buddy_records(scope: str, *, frames: int = 8) -> tuple[str, str]:
        # GATE-01: the committed boot manager retains one live table
        # frame in this fixture; validation managers stay quiescent.
        retained = 1 if scope == "boot_manager" else 0
        allocations = 3 + retained
        peak_frames = min(3, frames)
        peak_blocks = min(2, frames)
        peak_free_slots = min(3, frames)
        summary = (
            f"[ALLOCATOR-TELEMETRY] backend=buddy scope={scope} zones=1 "
            f"total_frames={frames} current_allocated_frames={retained} "
            f"current_allocated_blocks={retained} current_free_block_slots=1 "
            f"peak_allocated_frames={peak_frames} peak_allocated_blocks={peak_blocks} "
            f"peak_free_block_slots={peak_free_slots} allocations={allocations} "
            "releases=3 valid=1"
        )
        zone = (
            f"[ALLOCATOR-TELEMETRY] backend=buddy scope={scope} zone=0 "
            f"base=0x8000 total_frames={frames} current_allocated_frames={retained} "
            f"current_allocated_blocks={retained} current_free_block_slots=1 "
            f"peak_allocated_frames={peak_frames} peak_allocated_blocks={peak_blocks} "
            f"peak_free_block_slots={peak_free_slots} allocations={allocations} "
            "releases=3 valid=1"
        )
        return summary, zone

    def valid_log(self, *, specialized: bool = False, capacity_fallback: bool = False) -> str:
        lines = [self.pmm_record("boot_domain")]
        if not specialized:
            lines.append("[BUDDY-RETAINED-TABLES] retained=1 reserve_exact=1")
            lines.extend(self.buddy_records("boot_manager"))
            return "\n".join(lines)

        lines.append(self.pmm_record("buddy_page_table_validation", activity=False))
        if not capacity_fallback:
            lines.append("[BUDDY-RETAINED-TABLES] retained=1 reserve_exact=1")
            lines.extend(self.buddy_records("boot_manager"))
        lines.extend(self.buddy_records("page_table_validation", frames=16))
        return "\n".join(lines)

    def cr3_rollback_log(self) -> str:
        lines = [
            line
            for line in self.valid_log(specialized=True).splitlines()
            if "scope=boot_manager" not in line
            and "BUDDY-RETAINED-TABLES" not in line
        ]
        lines = [
            line.replace(
                "current_allocated_frames=0 peak_allocated_frames=4",
                "current_allocated_frames=1 peak_allocated_frames=4",
                1,
            ).replace("allocations=5 releases=5", "allocations=6 releases=5", 1)
            if "backend=pmm scope=boot_domain" in line
            else line
            for line in lines
        ]
        return "\n".join(lines)

    def test_valid_log_preserves_pmm_and_buddy_peaks(self) -> None:
        result = COLLECTOR.parse_profile_log("normal", self.write_log(self.valid_log()))
        self.assertEqual(result["pmm"]["boot_domain"]["peak_allocated_frames"], 4)
        summary = result["buddy"]["boot_manager"]["summary"]
        self.assertEqual(summary["peak_allocated_frames"], 3)
        self.assertEqual(summary["peak_free_block_slots"], 3)
        self.assertEqual(len(result["buddy"]["boot_manager"]["zones"]), 1)

    def test_buddy_manager_beyond_retained_baseline_is_rejected(self) -> None:
        log = self.valid_log().replace(
            "zones=1 total_frames=8 current_allocated_frames=1",
            "zones=1 total_frames=8 current_allocated_frames=2",
            1,
        )
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log(log))

    def test_pmm_high_water_and_event_counts_survive_reconstruction(self) -> None:
        log = self.valid_log().replace("scope=boot_manager", "scope=page_table_validation")
        log += (
            "\n[ALLOCATOR-TELEMETRY] backend=pmm scope=boot_domain "
            "current_allocated_frames=0 peak_allocated_frames=3 peak_reusable_slots=4 "
            "peak_instance_issued_frames=4 allocations=6 releases=6 valid=1"
            "\n[ALLOCATOR-TELEMETRY] backend=pmm scope=buddy_page_table_validation "
            "current_allocated_frames=0 peak_allocated_frames=0 peak_reusable_slots=0 "
            "peak_instance_issued_frames=0 allocations=0 releases=0 valid=1"
        )
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("buddy-capacity-free-blocks", self.write_log(log))

    def test_aggregate_peak_below_zone_peak_is_rejected(self) -> None:
        log = self.valid_log().replace(
            "peak_allocated_frames=3 peak_allocated_blocks=2",
            "peak_allocated_frames=2 peak_allocated_blocks=2",
            1,
        )
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log(log))

    def test_aggregate_zone_inventory_mismatch_is_rejected(self) -> None:
        log = self.valid_log().replace(
            "zones=1 total_frames=8", "zones=1 total_frames=9", 1
        )
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log(log))

    def test_aggregate_event_counts_must_match_per_zone_totals(self) -> None:
        log = self.valid_log().replace(
            "peak_free_block_slots=3 allocations=4 releases=3 valid=1",
            "peak_free_block_slots=3 allocations=5 releases=4 valid=1",
            1,
        )
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log(log))

    def test_duplicate_buddy_summary_is_rejected(self) -> None:
        lines = self.valid_log().splitlines()
        lines.append(lines[1])
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log("\n".join(lines)))

    def test_orphan_buddy_zone_record_is_rejected(self) -> None:
        log = self.valid_log() + (
            "\n[ALLOCATOR-TELEMETRY] backend=buddy scope=orphan zone=0 valid=0"
        )
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log(log))

    def test_negative_telemetry_value_is_rejected(self) -> None:
        log = self.valid_log().replace(
            "peak_allocated_frames=4", "peak_allocated_frames=-4", 1
        )
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log(log))

    def test_zero_activity_dedicated_pmm_scope_is_valid(self) -> None:
        result = COLLECTOR.parse_profile_log(
            "exception", self.write_log(self.valid_log(specialized=True))
        )
        self.assertEqual(
            result["pmm"]["buddy_page_table_validation"]["peak_allocated_frames"],
            0,
        )
        self.assertIn("boot_manager", result["buddy"])
        self.assertIn("page_table_validation", result["buddy"])

    def test_capacity_fallback_profile_requires_only_validation_manager(self) -> None:
        result = COLLECTOR.parse_profile_log(
            "buddy-capacity-free-blocks",
            self.write_log(self.valid_log(specialized=True, capacity_fallback=True)),
        )
        self.assertEqual(set(result["buddy"]), {"page_table_validation"})

    def test_cr3_rollback_requires_only_validation_manager_and_retains_pmm_frames(
        self,
    ) -> None:
        result = COLLECTOR.parse_profile_log(
            "cr3-rollback", self.write_log(self.cr3_rollback_log())
        )
        self.assertEqual(set(result["buddy"]), {"page_table_validation"})
        self.assertEqual(result["pmm"]["boot_domain"]["current_allocated_frames"], 1)
        self.assertEqual(result["pmm"]["boot_domain"]["allocations"], 6)
        self.assertEqual(result["pmm"]["boot_domain"]["releases"], 5)

    def test_specialized_profile_requires_both_expected_buddy_scopes(self) -> None:
        log = self.valid_log(specialized=True)
        lines = [line for line in log.splitlines()
                 if "scope=boot_manager" not in line
                 and "BUDDY-RETAINED-TABLES" not in line]
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("exception", self.write_log("\n".join(lines)))

    def test_missing_pmm_record_is_rejected(self) -> None:
        log = "\n".join(self.valid_log().splitlines()[1:])
        with self.assertRaises(COLLECTOR.RuntimeAllocatorTelemetryError):
            COLLECTOR.parse_profile_log("normal", self.write_log(log))

    def test_report_includes_per_zone_high_water_rows(self) -> None:
        profiles = {}
        for name in COLLECTOR.EXPECTED_PROFILES:
            specialized = name != "normal"
            capacity_fallback = name in COLLECTOR.CAPACITY_FALLBACK_PROFILES
            log = (
                self.cr3_rollback_log()
                if name == "cr3-rollback"
                else self.valid_log(
                    specialized=specialized,
                    capacity_fallback=capacity_fallback,
                )
            )
            profiles[name] = COLLECTOR.parse_profile_log(name, self.write_log(log))
        report = COLLECTOR.build_report(
            {
                "source_commit": "test",
                "ci_run_id": "1",
                "rust_toolchain": "rustc test",
                "target_triple": "x86_64-unknown-none",
                "build_profile": "release",
                "qemu_guest_ram_mib": 256,
            },
            profiles,
        )
        markdown = COLLECTOR.render_markdown(report)
        self.assertIn("## Rollback and capacity-fallback observations", markdown)
        self.assertEqual(
            report["summary"]["recovery"]["pmm_peak_allocated_frames"], 4
        )
        self.assertEqual(
            report["summary"]["recovery"]["cr3_rollback_retained_frames"], 1
        )
        self.assertIn("## Per-zone Buddy high-water telemetry", markdown)
        self.assertIn(
            "CR3 rollback profile exits before the normal PMM-to-Buddy ownership commit",
            markdown,
        )
        self.assertIn("| normal | boot_manager | 0 | 8 |", markdown)
        self.assertIn("| exception | page_table_validation | 0 | 16 |", markdown)


if __name__ == "__main__":
    unittest.main()
