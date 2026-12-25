#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the NV-01b unified runtime replay checker."""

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
[RT-BASE] root=0x0000000000012000 gate_retained=9 arena_frames=64 table_frames=5 buddy_free_before=64918 buddy_alloc_before=9 workers=4 users=1 entities=5 quantum=4 tick_cap=1024 init_pid=1 init_frames=10 apic_window=0xfffffe0000000000 stack_window=0xfffffe0200000000 if=0
[RT-APIC] window=0xfffffe0000000000 apic_phys=0x00000000fee00000 aliases=1 pat_uc_index=3 exact_uc=1 calibration_lower=992122262 calibration_upper=1001244909 initial_count=992248 pred_min_pm=3547 pred_max_pm=3580 svr=511 tpr=0 lvtt=65536 unmasked_lvt=0 published=1 retained=1 if=0
[RT-INIT-BASE] pid=1 root=0x000000000ff46000 production_root=0x0000000000012000 frames=10 user_leaves=6 guard=1 kernel_half_equal=1 retained=1 if=0
[RT-LOAD] id=1 kind=kernel_worker stack=0xfffffe0200001000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=2 kind=kernel_worker stack=0xfffffe0200006000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=3 kind=kernel_worker stack=0xfffffe020000b000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=4 kind=kernel_worker stack=0xfffffe0200010000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=5 kind=user_process pid=1 root=0x000000000ff46000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1
[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 syscall_vector=128 quantum=4 workers=4 users=1 entities=5 tick_cap=1024 masked_lvt=0 svr_writes=0 gates_permanent=1 retained=1
[RT-INIT-WRITE] pid=1 len=11 checksum=0x4dcbdaaefdc849ad
[RT-INIT-EXIT] pid=1 code=0 dispatches=37 syscalls=7 yields=1 terminal=clean
[RT-WAKE] seq=1 id=1 source=wake-sequence
[RT-WAKE] seq=2 id=2 source=wake-sequence
[RT-WAKE] seq=3 id=1 source=wake-sequence
[RT-WAKE] seq=4 id=3 source=wake-sequence
[RT-WAKE] seq=5 id=2 source=wake-sequence
[RT-WAKE] seq=6 id=4 source=wake-sequence
[RT-WAKE] seq=7 id=3 source=wake-sequence
[RT-WAKE] seq=8 id=4 source=wake-sequence
[RT-RESULT] terminal=clean ticks=274 eois=274 isr_evidence=274 spurious=0 kernel_worker_ticks=122 user_quantum_ticks=90 user_preempt_ticks=30 idle_ticks=32 dispatcher_ticks=0 irq_ticks=0 preemptions=59 deferred_preemptions=0 preempt_min=7 preempt_max=30 worker_preempt_min=7 dispatches=110 switches=220 yields=33 sleeps=9 wakes=9 wake_sequence=12132434 sleep_requested=112 sleep_observed=112 sleep_min_slack=0 sleep_max_slack=0 idle_entries=32 idle_dispatches=1 exits=5 resumes=4 first_runs=5 queue_max_len=5 trans_kk=52 trans_ku=23 trans_uk=21 trans_uu=14 cr3_loads=44 idle_cr3_loads=1 cr3_setup_loads=1 cr3_total_loads=46 work_total=24000000 lock_acquisitions=128 lock_releases=128 lock_max_depth=1 heap_allocs=64 heap_frees=64 heap_live=0 worker_heap_allocs=64 worker_heap_frees=64 buddy_free_before=64918 buddy_free_after=64823 buddy_delta=95 arena_frames=64 stack_frames=16 table_frames=5 init_frames=10 guard_pages=5 max_watermark=1304 min_headroom=15080 closure_latched=1 masked_lvt=0 svr_writes=0 init_pid=1 init_exit_code=0 init_faults=0 init_preemptions=30 init_dispatches=37 init_syscalls=7 init_yields=1 init_sleeps=1 init_wakes=1 init_sleep_observed=32 init_sleep_slack_max=0 init_write_ok=1 init_write_efault=1 init_write_einval=0 init_enosys=1 init_getpid=1 init_spin=24000000 init_error_mask=3 init_root=0x000000000ff46000 retained=1 if=0
[ OK ] ZyrOS is alive. CPU halted safely.
"""

SKIP_LOG = "[RT-SKIP] class=buddy-capacity retained=1\n[ OK ] alive\n"


class RuntimeGateCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_runtime(GOOD)
        self.assertEqual(evidence["ticks"], 274)
        self.assertEqual(evidence["buddy_delta"], 95)
        self.assertEqual(evidence["dispatches"], 110)
        self.assertEqual(evidence["init_preemptions"], 30)
        self.assertEqual(evidence["root"], "0x0000000000012000")

    def test_identity_mutations_rejected(self):
        mutations = [
            ("ticks=274 eois=274", "ticks=274 eois=273"),
            ("isr_evidence=274", "isr_evidence=275"),
            ("spurious=0", "spurious=1"),
            ("dispatcher_ticks=0", "dispatcher_ticks=1"),
            ("irq_ticks=0", "irq_ticks=1"),
            ("kernel_worker_ticks=122", "kernel_worker_ticks=123"),
            ("user_preempt_ticks=30", "user_preempt_ticks=29"),
            ("idle_ticks=32", "idle_ticks=0"),
            ("preempt_min=7", "preempt_min=3"),
            ("worker_preempt_min=7", "worker_preempt_min=3"),
            ("ticks=274", "ticks=1024"),
            ("dispatches=110", "dispatches=111"),
            ("switches=220", "switches=219"),
            ("yields=33", "yields=32"),
            ("exits=5", "exits=4"),
            ("wakes=9", "wakes=8"),
            ("resumes=4", "resumes=3"),
            ("queue_max_len=5", "queue_max_len=4"),
            ("trans_ku=23", "trans_ku=22"),
            ("cr3_loads=44", "cr3_loads=43"),
            ("cr3_total_loads=46", "cr3_total_loads=45"),
            ("cr3_setup_loads=1", "cr3_setup_loads=2"),
            ("buddy_delta=95", "buddy_delta=94"),
            ("buddy_free_after=64823", "buddy_free_after=64824"),
            ("heap_live=0", "heap_live=1"),
            ("heap_allocs=64", "heap_allocs=72"),
            ("lock_releases=128", "lock_releases=127"),
            ("terminal=clean", "terminal=fail"),
            ("root=0x0000000000012000", "root=0x0000000000013000"),
            ("aliases=1", "aliases=2"),
            ("tpr=0", "tpr=64"),
            ("wake_sequence=12132434", "wake_sequence=12132443"),
            ("seq=8 id=4", "seq=8 id=3"),
            ("guard_pages=5", "guard_pages=4"),
            ("closure_latched=1", "closure_latched=2"),
            ("init_preemptions=30", "init_preemptions=3"),
            ("init_sleep_observed=32", "init_sleep_observed=31"),
            ("init_exit_code=0", "init_exit_code=1"),
            ("init_faults=0", "init_faults=1"),
            ("init_write_efault=1", "init_write_efault=0"),
            ("init_enosys=1", "init_enosys=0"),
            ("init_getpid=1", "init_getpid=2"),
            ("checksum=0x4dcbdaaefdc849ad", "checksum=0x4dcbdaaefdc849ae"),
            ("terminal=clean", "terminal=kill"),
            ("entities=5", "entities=4"),
            ("[RT-LOAD] id=5", "[RT-LOAD] id=6"),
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
