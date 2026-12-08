#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Tests for ordered, phase-specific bootstrap stack telemetry."""

from __future__ import annotations

import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PARSER = ROOT / "scripts" / "check-stack-telemetry.py"
STACK_BYTES = 65536
CANARY_BYTES = 256

COMMON = (
    ("pre_reclaim", 6184, "STACK"),
    ("pre_cr3_transition", 6184, "STACK"),
    ("post_candidate_table_pool_init", 6000, "STACK-CHECKPOINT"),
    ("post_candidate_mapping_build", 5500, "STACK-CHECKPOINT"),
    ("post_hhdm_admission", 5200, "STACK-CHECKPOINT"),
    ("post_activation_readiness", 4800, "STACK-CHECKPOINT"),
    ("post_owned_page_table_lifecycle", 4700, "STACK-CHECKPOINT"),
    ("post_registered_address_space_destruction", 4500, "STACK-CHECKPOINT"),
    ("pre_buddy_page_table_experiment", 4500, "STACK-CHECKPOINT"),
    ("post_buddy_page_table_experiment", 4300, "STACK-CHECKPOINT"),
    ("post_page_table_experiments", 4300, "STACK-CHECKPOINT"),
    ("post_hhdm_nx_audit", 4000, "STACK-CHECKPOINT"),
)
BUDDY = (
    ("post_critical_table_reclaim", 3800, "STACK-CHECKPOINT"),
    ("post_buddy_ownership_commit", 3600, "STACK-CHECKPOINT"),
    ("post_buddy_runtime", 3400, "STACK-CHECKPOINT"),
)
ALLOCATOR = ("post_allocator_pre_transition", 3300, "STACK-CHECKPOINT")
CR3 = ("post_cr3_rollback", 3200, "STACK-CHECKPOINT")
FINAL = ("final_runtime_ready", 3144, "STACK")


def make_record(phase: str, headroom: int, kind: str) -> str:
    high_water = STACK_BYTES - headroom - CANARY_BYTES
    fields = (
        f"phase={phase} stack_bytes={STACK_BYTES} "
        f"high_water_bytes={high_water} headroom_bytes={headroom} "
        f"canary_bytes={CANARY_BYTES}"
    )
    if kind == "STACK-CHECKPOINT":
        stack_start = 0xFFFFFFFF80249000
        stack_end = stack_start + STACK_BYTES
        current_depth = max(1024, high_water - 512)
        current_rsp = stack_end - current_depth
        fields += (
            f" start=0x{stack_start:016x} end=0x{stack_end:016x}"
            f" current_rsp=0x{current_rsp:016x} current_depth_bytes={current_depth}"
        )
    elif phase == "pre_cr3_transition":
        stack_start = 0xFFFFFFFF80249000
        stack_end = stack_start + STACK_BYTES
        current_rsp = 0xFFFFFFFF8024B808
        fields += (
            f" start=0x{stack_start:016x} end=0x{stack_end:016x}"
            f" current_rsp=0x{current_rsp:016x}"
        )
    return f"[{kind}] {fields}\n"


def build_log(profile: str = "normal") -> str:
    records = list(COMMON)
    if profile == "normal":
        records.extend(BUDDY)
        records.append(ALLOCATOR)
    elif profile == "cr3":
        records.append(ALLOCATOR)
        records.append(CR3)
    else:
        raise ValueError(profile)
    records.append(FINAL)
    return "".join(make_record(phase, headroom, kind) for phase, headroom, kind in records)


class StackTelemetryTests(unittest.TestCase):
    def run_parser(self, text: str) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory() as directory:
            serial_log = Path(directory) / "serial.log"
            serial_log.write_text(text, encoding="utf-8")
            return subprocess.run(
                ["python3", str(PARSER), "--serial-log", str(serial_log)],
                cwd=ROOT,
                text=True,
                capture_output=True,
                check=False,
            )

    def test_accepts_normal_profile_with_buddy_checkpoints(self) -> None:
        result = self.run_parser(build_log("normal"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("post_candidate_table_pool_init\t65536", result.stdout)
        self.assertIn("post_buddy_runtime\t65536", result.stdout)
        self.assertIn("final_runtime_ready\t65536", result.stdout)

    def test_reports_page_table_experiment_boundaries(self) -> None:
        result = self.run_parser(build_log("normal"))
        self.assertEqual(result.returncode, 0, result.stderr)
        phases = [
            "post_owned_page_table_lifecycle",
            "post_registered_address_space_destruction",
            "pre_buddy_page_table_experiment",
            "post_buddy_page_table_experiment",
            "post_page_table_experiments",
        ]
        positions = [result.stdout.index(phase) for phase in phases]
        self.assertEqual(positions, sorted(positions))

    def test_rejects_missing_buddy_experiment_boundary(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_buddy_page_table_experiment" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase", result.stderr)

    def test_accepts_cr3_profile_with_profile_specific_checkpoint(self) -> None:
        result = self.run_parser(build_log("cr3"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("post_cr3_rollback\t65536", result.stdout)
        self.assertNotIn("post_buddy_runtime", result.stdout)

    def test_rejects_stack_marker_embedded_in_another_diagnostic_line(self) -> None:
        text = build_log("normal")
        text = text.replace("[STACK] phase=pre_reclaim", "prior text [STACK] phase=pre_reclaim", 1)
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase", result.stderr)

    def test_rejects_missing_stage_checkpoint(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_hhdm_admission" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing stack telemetry phase", result.stderr)

    def test_rejects_duplicate_stage_checkpoint(self) -> None:
        text = build_log("normal")
        line = next(
            line
            for line in text.splitlines(keepends=True)
            if "phase=post_hhdm_admission" in line
        )
        result = self.run_parser(text + line)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("duplicate post_hhdm_admission", result.stderr)

    def test_rejects_out_of_order_stage_checkpoint(self) -> None:
        lines = build_log("normal").splitlines(keepends=True)
        first = next(
            i for i, line in enumerate(lines)
            if "phase=post_candidate_table_pool_init" in line
        )
        second = next(
            i for i, line in enumerate(lines)
            if "phase=post_candidate_mapping_build" in line
        )
        lines[first], lines[second] = lines[second], lines[first]
        result = self.run_parser("".join(lines))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("out of order", result.stderr)

    def test_rejects_incomplete_buddy_checkpoint_group(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if "phase=post_buddy_runtime" not in line
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete non-CR3 Buddy", result.stderr)

    def test_rejects_missing_profile_specific_checkpoint_group(self) -> None:
        text = build_log("normal")
        text = "".join(
            line for line in text.splitlines(keepends=True)
            if not any(
                phase in line
                for phase in (
                    "post_critical_table_reclaim",
                    "post_buddy_ownership_commit",
                    "post_buddy_runtime",
                )
            )
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing profile-specific", result.stderr)

    def test_rejects_cr3_and_buddy_checkpoint_groups_together(self) -> None:
        text = build_log("normal")
        cr3_line = make_record(*CR3)
        text = text.replace(
            make_record(*ALLOCATOR),
            make_record(*ALLOCATOR) + cr3_line,
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cannot coexist", result.stderr)

    def test_rejects_insufficient_headroom(self) -> None:
        text = build_log("normal").replace(
            "phase=post_hhdm_nx_audit stack_bytes=65536 high_water_bytes=61280 headroom_bytes=4000",
            "phase=post_hhdm_nx_audit stack_bytes=65536 high_water_bytes=64000 headroom_bytes=1280",
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("below minimum", result.stderr)

    def test_rejects_non_monotonic_high_water(self) -> None:
        text = build_log("normal").replace(
            "phase=post_hhdm_nx_audit stack_bytes=65536 high_water_bytes=61280 headroom_bytes=4000",
            "phase=post_hhdm_nx_audit stack_bytes=65536 high_water_bytes=60000 headroom_bytes=5280",
        ).replace(
            "current_rsp=0xffffffff8024a2a0 current_depth_bytes=60768",
            "current_rsp=0xffffffff8024a988 current_depth_bytes=59000",
            1,
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("high-water regressed", result.stderr)

    def test_rejects_inconsistent_stack_accounting(self) -> None:
        text = build_log("normal").replace(
            "phase=post_hhdm_nx_audit stack_bytes=65536 high_water_bytes=61280 headroom_bytes=4000",
            "phase=post_hhdm_nx_audit stack_bytes=65536 high_water_bytes=61000 headroom_bytes=4000",
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("high-water + headroom + canary", result.stderr)

    def test_rejects_current_depth_greater_than_high_water(self) -> None:
        text = build_log("normal").replace(
            "current_rsp=0xffffffff8024a2a0 current_depth_bytes=60768",
            "current_rsp=0xffffffff80249218 current_depth_bytes=65000",
            1,
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("current stack depth exceeds", result.stderr)

    def test_rejects_current_depth_that_disagrees_with_rsp(self) -> None:
        text = build_log("normal").replace(
            "current_depth_bytes=58768", "current_depth_bytes=58769", 1
        )
        result = self.run_parser(text)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("current depth does not match", result.stderr)


if __name__ == "__main__":
    unittest.main()
