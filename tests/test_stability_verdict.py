# SPDX-License-Identifier: MIT OR Apache-2.0
"""FIX-01 (ADR-108): stability verdict must never report
a false clean boot. Regression for the reproduced case:
a watchdog-killed boot whose log contains "shutdown"
was previously accepted."""
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
from check_runtime_gate import RESULT_FIELDS
from check_stability_boot import verdict


def operational_log(mode="production", **overrides):
    fields = {name: 0 for name in RESULT_FIELDS}
    fields.update(
        ticks=5000, eois=5000, isr_evidence=5000,
        user_quantum_ticks=100, user_preempt_ticks=50,
        idle_ticks=4850, dispatches=2000, switches=4000,
        exits=28, first_runs=28, spawn_ok=27, reaps=27,
        buddy_child_frames=10, buddy_free_before=64899,
        buddy_free_after=64798, buddy_delta=101,
        arena_frames=64, table_frames=5, init_frames=27,
        guard_pages=1, init_pid=1, store_dma_frames=5,
        power_shutdown=1)
    fields.update(overrides)
    result = " ".join(f"{name}={fields[name]}"
                       for name in RESULT_FIELDS)
    return (
        "[RT-BASE] root=0x0000000000012000 gate_retained=9 "
        "arena_frames=64 table_frames=5 buddy_free_before=64899 "
        "buddy_alloc_before=9 workers=0 users=1 entities=1 "
        "quantum=4 tick_cap=0 init_pid=1 init_frames=27 "
        "apic_window=0xfffffe0000000000 "
        "stack_window=0xfffffe0200000000 "
        f"mode={mode} watchdog=progress if=0\n"
        "[RT-LOAD] id=1 kind=user_process pid=1 "
        "root=0x000000000fcb2000 user_leaves=23 guard=1 "
        "frames=27 kernel_half_equal=1\n"
        "[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 "
        "syscall_vector=128 quantum=4 workers=0 users=1 "
        "entities=1 tick_cap=0 "
        f"mode={mode} watchdog=progress masked_lvt=0 "
        "svr_writes=0 gates_permanent=1 retained=1\n"
        f"[RT-PHASE] mode={mode} console_tick=100 "
        "net_first_rx_tick=0 store_write_tick=0 "
        "shutdown_tick=4000 console_ticks=100 net_ticks=0 "
        "store_ticks=0 shutdown_ticks=3900 "
        "console_over_budget=0 net_over_budget=0 "
        "store_over_budget=0 shutdown_over_budget=1 "
        "net_present=0 net_wait_ticks=0 ticks=5000 "
        "kernel_ticks=5000\n"
        f"[RT-PERF] mode={mode} console_tick=100 "
        "console_dispatches=500 console_trace_bytes=3000 "
        "trace_bytes=9000 dispatches=2000 ticks=5000 "
        "log_suppressed_records=300 log_suppressed_bytes=58000 "
        "log_ring_drains=25 io_timeouts=0 "
        "io_last_success_tick=4500 console_echo_batches=3 "
        "console_echo_bytes=25 ipc_wake_coalesced=2 "
        "sched_wake_scan_skips=4000 spawn_frames=270 "
        "spawn_zero_bytes=552960 "
        "spawn_zero_skipped_bytes=552960 frames_freed=270 "
        "child_frames_max=20 net_rx_polls=0 "
        "net_rx_harvested=0 net_rx_batches=0 "
        "net_rx_held_max=0 net_rx_isr_reads=0 "
        "net_rx_notifies=0 tx_reap_skips=0 "
            "quota_cpu_ticks=400 quota_cpu_throttled_skips=0 "
            "quota_cpu_throttle_idles=0 quota_ipc_rejects=0 "
            "quota_storage_rejects=0 quota_net_tx_rejects=0 "
            "quota_net_rx_drops=0 quota_child_rejects=0 "
            "quota_log_drops=0 net_rx_ring_drops=0 "
            "net_rx_queued=0 net_tx_full_drops=0 "
            "net_tx_link_drops=0 net_link_up=0 "
            "net_link_transitions=0\n"
        f"[RT-RESULT] terminal=clean {result} mode={mode} "
        "watchdog=progress node_id=0x0123456789abcdef "
        "init_root=0x000000000fcb2000 retained=1 if=0\n"
        "[RT-POWER] request=shutdown mechanism=debug-exit "
        "port=0x501 deferred=finalize\n")



class StabilityVerdictTests(unittest.TestCase):
    def clean_log(self):
        return operational_log()

    def test_clean_boot_passes(self):
        ok, reason = verdict(self.clean_log(), 33)
        self.assertTrue(ok, reason)

    def test_reproduced_watchdog_false_pass_rejected(self):
        log = "shutdown\n[RT-RESULT] terminal=watchdog ticks=1024\n"
        ok, _ = verdict(log, 1)
        self.assertFalse(ok)
        # Even with the shutdown exit status, the watchdog
        # terminal record alone rejects the boot.
        ok, _ = verdict(log, 33)
        self.assertFalse(ok)

    def test_wrong_exit_status_rejected(self):
        for exit_code in (0, 1, 124, 137):
            ok, _ = verdict(self.clean_log(), exit_code)
            self.assertFalse(ok, exit_code)

    def test_rt_fail_rejected(self):
        ok, _ = verdict(self.clean_log() + "[RT-FAIL] class=x\n", 33)
        self.assertFalse(ok)

    def test_missing_power_shutdown_rejected(self):
        log = self.clean_log().replace("power_shutdown=1",
                                       "power_shutdown=0")
        ok, _ = verdict(log, 33)
        self.assertFalse(ok)

    def test_shutdown_word_alone_rejected(self):
        ok, _ = verdict("shutdown\n", 33)
        self.assertFalse(ok)


if __name__ == "__main__":
    unittest.main()
