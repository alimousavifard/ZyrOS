#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the GATE-02 runtime replay checker."""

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
[RT-BASE] root=0x0000000000012000 gate_retained=9 arena_frames=64 table_frames=5 buddy_free_before=64918 buddy_alloc_before=9 workers=4 quantum=4 tick_cap=512 init_pid=1 init_frames=10 init_tick_cap=1024 apic_window=0xfffffe0000000000 stack_window=0xfffffe0200000000 if=0
[RT-APIC] window=0xfffffe0000000000 apic_phys=0x00000000fee00000 aliases=1 pat_uc_index=3 exact_uc=1 calibration_lower=996920847 calibration_upper=1000263216 initial_count=997047 pred_min_pm=3568 pred_max_pm=3580 svr=511 tpr=0 lvtt=65536 unmasked_lvt=0 published=1 retained=1 if=0
[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 quantum=4 workers=4 tick_cap=512 masked_lvt=0 svr_writes=0 gates_permanent=1 retained=1
[RT-WAKE] seq=1 id=1 source=wake-sequence
[RT-WAKE] seq=2 id=1 source=wake-sequence
[RT-WAKE] seq=3 id=2 source=wake-sequence
[RT-WAKE] seq=4 id=3 source=wake-sequence
[RT-WAKE] seq=5 id=2 source=wake-sequence
[RT-WAKE] seq=6 id=4 source=wake-sequence
[RT-WAKE] seq=7 id=3 source=wake-sequence
[RT-WAKE] seq=8 id=4 source=wake-sequence
[RT-INIT-BASE] pid=1 root=0x000000000fce6000 production_root=0x0000000000012000 frames=10 user_leaves=6 guard=1 kernel_half_equal=1 retained=1 if=0
[RT-INIT-LIVE] lvtt=131136 vector=64 spurious_vector=255 syscall_vector=128 quantum=4 pid=1 tick_cap=1024 gates_permanent=1 retained=1
[RT-INIT-WRITE] pid=1 len=11 checksum=0x4dcbdaaefdc849ad
[RT-INIT-EXIT] pid=1 code=0 dispatches=36 syscalls=7 yields=1 terminal=clean
[RT-RESULT] terminal=clean ticks=155 eois=155 isr_evidence=155 spurious=0 kernel_ticks=0 quantum_ticks=94 solo_ticks=0 idle_ticks=32 stop_ticks=0 preemptions=29 deferred_preemptions=0 preempt_min=7 preempt_max=8 switches=82 yields=32 sleeps=8 wakes=8 wake_sequence=11232434 sleep_min_slack=0 sleep_max_slack=0 idle_entries=32 exits=4 work_total=24000000 lock_acquisitions=144 lock_releases=144 lock_max_depth=1 heap_allocs=72 heap_frees=72 heap_live=0 worker_heap_allocs=64 worker_heap_frees=64 buddy_free_before=64918 buddy_free_after=64823 buddy_delta=95 arena_frames=64 stack_frames=16 table_frames=5 init_frames=10 guard_pages=5 max_watermark=856 min_headroom=15528 closure_latched=0 masked_lvt=0 svr_writes=0 init_pid=1 init_exit_code=0 init_faults=0 init_ticks=150 init_eois=150 init_isr_evidence=150 init_spurious=0 init_kernel_ticks=0 init_quantum_ticks=89 init_preempt_ticks=29 init_solo_ticks=0 init_idle_ticks=32 init_preemptions=29 init_dispatches=36 init_syscalls=7 init_yields=1 init_sleeps=1 init_wakes=1 init_sleep_observed=32 init_sleep_slack_max=0 init_write_ok=1 init_write_efault=1 init_enosys=1 init_getpid=1 init_spin=24000000 init_error_mask=3 init_closure_latched=1 init_root=0x000000000fce6000 retained=1 if=0
[ OK ] ZyrOS is alive. CPU halted safely.
"""

SKIP_LOG = "[RT-SKIP] class=buddy-capacity retained=1\n[ OK ] alive\n"


class RuntimeGateCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_runtime(GOOD)
        self.assertEqual(evidence["ticks"], 155)
        self.assertEqual(evidence["buddy_delta"], 95)
        self.assertEqual(evidence["init_ticks"], 150)
        self.assertEqual(evidence["init_preemptions"], 29)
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
            ("buddy_delta=95", "buddy_delta=94"),
            ("buddy_free_after=64823", "buddy_free_after=64824"),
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
            ("init_ticks=150", "init_ticks=1024"),
            ("init_eois=150", "init_eois=149"),
            ("init_kernel_ticks=0", "init_kernel_ticks=1"),
            ("init_preemptions=29", "init_preemptions=3"),
            ("init_sleep_observed=32", "init_sleep_observed=31"),
            ("init_exit_code=0", "init_exit_code=1"),
            ("init_faults=0", "init_faults=1"),
            ("init_write_efault=1", "init_write_efault=0"),
            ("init_enosys=1", "init_enosys=0"),
            ("init_getpid=1", "init_getpid=2"),
            ("checksum=0x4dcbdaaefdc849ad", "checksum=0x4dcbdaaefdc849ae"),
            ("terminal=clean", "terminal=kill"),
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
        with self.assertRaises(CheckError):
            check_runtime(GOOD.replace("[RT-INIT-EXIT]", "[RT-INIT-KILL]", 1))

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
