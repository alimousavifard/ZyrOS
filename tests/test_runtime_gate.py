#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the GATE-02a runtime replay checker."""

import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_runtime_gate import CheckError, check_runtime, replay

ROOT = Path(__file__).resolve().parent.parent

GOOD = """\
[GATE-ACTIVE] active_root=0x0000000000012000 active_cr3=0x0000000000012000 old_root_retained=1 interrupts_disabled=1
[RT-BASE] root=0x0000000000012000 gate_retained=9 arena_frames=64 table_frames=5 buddy_free_before=64922 buddy_alloc_before=9 workers=4 quantum=4 tick_cap=512 apic_window=0xfffffe0000000000 stack_window=0xfffffe0200000000 if=0
[RT-APIC] window=0xfffffe0000000000 apic_phys=0x00000000fee00000 aliases=1 pat_uc_index=3 exact_uc=1 calibration_lower=996925455 calibration_upper=1000337461 initial_count=997052 pred_min_pm=3567 pred_max_pm=3580 svr=511 tpr=0 lvtt=65536 unmasked_lvt=0 published=1 retained=1 if=0
[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 quantum=4 workers=4 tick_cap=512 masked_lvt=0 svr_writes=0 gates_permanent=1 retained=1
[RT-WAKE] seq=1 id=1 source=wake-sequence
[RT-WAKE] seq=2 id=1 source=wake-sequence
[RT-WAKE] seq=3 id=2 source=wake-sequence
[RT-WAKE] seq=4 id=3 source=wake-sequence
[RT-WAKE] seq=5 id=2 source=wake-sequence
[RT-WAKE] seq=6 id=4 source=wake-sequence
[RT-WAKE] seq=7 id=3 source=wake-sequence
[RT-WAKE] seq=8 id=4 source=wake-sequence
[RT-RESULT] terminal=clean ticks=155 eois=155 isr_evidence=155 spurious=0 kernel_ticks=0 quantum_ticks=94 solo_ticks=0 idle_ticks=32 stop_ticks=0 preemptions=29 deferred_preemptions=0 preempt_min=7 preempt_max=8 switches=82 yields=32 sleeps=8 wakes=8 wake_sequence=11232434 sleep_min_slack=0 sleep_max_slack=0 idle_entries=32 exits=4 work_total=24000000 lock_acquisitions=144 lock_releases=144 lock_max_depth=1 heap_allocs=72 heap_frees=72 heap_live=0 worker_heap_allocs=64 worker_heap_frees=64 buddy_free_before=64922 buddy_free_after=64837 buddy_delta=85 arena_frames=64 stack_frames=16 table_frames=5 guard_pages=5 max_watermark=776 min_headroom=15608 closure_latched=0 masked_lvt=0 svr_writes=0 retained=1 if=0
[ OK ] ZyrOS is alive. CPU halted safely.
"""

SKIP_LOG = "[RT-SKIP] class=buddy-capacity retained=1\n[ OK ] alive\n"


class RuntimeGateCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_runtime(GOOD)
        self.assertEqual(evidence["ticks"], 155)
        self.assertEqual(evidence["buddy_delta"], 85)
        self.assertEqual(evidence["root"], "0x0000000000012000")

    def test_identity_mutations_rejected(self):
        mutations = [
            ("ticks=155 eois=155", "ticks=155 eois=154"),
            ("isr_evidence=155", "isr_evidence=156"),
            ("spurious=0", "spurious=1"),
            ("kernel_ticks=0", "kernel_ticks=1"),
            ("quantum_ticks=94", "quantum_ticks=95"),
            ("idle_ticks=32", "idle_ticks=0"),
            ("preempt_min=7", "preempt_min=3"),
            ("ticks=155", "ticks=512"),
            ("exits=4", "exits=3"),
            ("wakes=8", "wakes=7"),
            ("buddy_delta=85", "buddy_delta=84"),
            ("buddy_free_after=64837", "buddy_free_after=64838"),
            ("heap_live=0", "heap_live=1"),
            ("lock_releases=144", "lock_releases=143"),
            ("terminal=clean", "terminal=fail"),
            ("root=0x0000000000012000", "root=0x0000000000013000"),
            ("aliases=1", "aliases=2"),
            ("tpr=0", "tpr=64"),
            ("wake_sequence=11232434", "wake_sequence=11232443"),
            ("seq=8 id=4", "seq=8 id=3"),
            ("guard_pages=5", "guard_pages=4"),
            ("closure_latched=0", "closure_latched=2"),
        ]
        for old, new in mutations:
            with self.subTest(old=old):
                with self.assertRaises(CheckError):
                    check_runtime(GOOD.replace(old, new, 1))

    def test_missing_duplicate_and_skip_rejected(self):
        with self.assertRaises(CheckError):
            check_runtime(GOOD.replace("[RT-LIVE]", "[RT-LIVE-X]", 1))
        with self.assertRaises(CheckError):
            check_runtime(GOOD + GOOD.splitlines()[1] + "\n")
        with self.assertRaises(CheckError):
            check_runtime(GOOD + SKIP_LOG)
        with self.assertRaises(CheckError):
            check_runtime(GOOD + "[RT-FAIL] class=x detail=0 retained=1\n")

    def test_replay_isolation(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            (directory / "qemu-normal-serial.log").write_text(GOOD)
            (directory / "qemu-kernel-heap-serial.log").write_text(
                "[HEAP-RESULT] ok\n")
            (directory / "qemu-buddy-capacity-bitmap-serial.log"
             ).write_text(SKIP_LOG)
            replay(directory, require_runtime=True)

            (directory / "qemu-kernel-heap-serial.log").write_text(
                "[RT-BASE] contaminated\n")
            with self.assertRaises(CheckError):
                replay(directory, require_runtime=True)

    def test_replay_capacity_requires_exact_skip(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            (directory / "qemu-normal-serial.log").write_text(GOOD)
            capacity = directory / "qemu-buddy-capacity-bitmap-serial.log"
            capacity.write_text("[ OK ] alive\n")
            with self.assertRaises(CheckError):
                replay(directory, require_runtime=True)
            capacity.write_text(SKIP_LOG + SKIP_LOG)
            with self.assertRaises(CheckError):
                replay(directory, require_runtime=True)

    def test_runtime_cfg_covers_every_test_feature(self):
        """The normal-profile cfg excludes three features; every
        other QEMU test feature must imply one of them, so no
        isolated profile can compile the runtime. Telemetry is
        the only feature allowed alongside it."""
        with open(ROOT / "Cargo.toml", "rb") as handle:
            features = tomllib.load(handle)["features"]
        excluded = {
            "qemu-buddy-page-table-test",
            "qemu-irq-entry-test",
            "qemu-pm-clock-test",
        }

        def closure(name, seen=None):
            seen = set() if seen is None else seen
            for dep in features.get(name, []):
                dep = dep.split("/")[0]
                if dep in features and dep not in seen:
                    seen.add(dep)
                    closure(dep, seen)
            return seen

        for name in features:
            if name in ("default", "qemu-runtime-memory-telemetry"):
                continue
            self.assertTrue(
                name in excluded or closure(name) & excluded,
                f"{name} does not imply an excluded feature; the "
                "runtime cfg would leak into its profile",
            )
        # The cfg text itself must name exactly the excluded set.
        orchestrator = (ROOT / "src/boot/orchestrator/mod.rs").read_text()
        for name in excluded:
            self.assertIn(f'feature = "{name}"', orchestrator)


if __name__ == "__main__":
    unittest.main()
