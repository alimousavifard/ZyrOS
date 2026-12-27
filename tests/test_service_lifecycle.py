# SPDX-License-Identifier: MIT OR Apache-2.0
"""SVC-01 (ADR-111) source audits: production heartbeat
service, stop deadline, backoff cap, dependency order,
operator commands for all services, shutdown order.

These pin the cross-file constants the host model tests
cannot see (userspace period vs kernel window, Rust init
command codes vs operator parser, shutdown order usage).
"""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


class ServiceLifecycleAuditTests(unittest.TestCase):
    def test_heartbeat_period_matches_kernel_window(self):
        userspace = read("userspace/oksvc/src/main.rs")
        process = read("src/process/supervisor.rs")
        period = re.search(
            r"const HEARTBEAT_PERIOD_TICKS: u64 = (\d+);", userspace)
        kernel = re.search(
            r"pub const HEARTBEAT_PERIOD_TICKS: u64 = (\d+);", process)
        self.assertIsNotNone(period)
        self.assertIsNotNone(kernel)
        self.assertEqual(period.group(1), kernel.group(1))
        self.assertEqual(period.group(1), "1024")
        # Window is four periods; oksvc is production,
        # on-failure, heartbeat-supervised.
        self.assertTrue("heartbeat_window_ticks: 4 * HEARTBEAT_PERIOD_TICKS" in process, "heartbeat_window_ticks: 4 * HEARTBEAT_PERIOD_TICKS")
        oksvc = re.search(r'name: "oksvc",.*?\n    \},', process, re.S)
        self.assertIsNotNone(oksvc)
        self.assertIn("validation_only: false", oksvc.group(0))
        self.assertIn("policy: RestartPolicy::OnFailure", oksvc.group(0))
        self.assertIn("heartbeat: true", oksvc.group(0))
        # The service loops; it never exits 0 after one beat.
        self.assertTrue("loop {" in userspace, "loop {")
        self.assertTrue("exit(0)" not in userspace, "exit(0)")

    def test_stop_timeout_and_backoff_cap_in_table(self):
        process = read("src/process/supervisor.rs")
        self.assertEqual(
            len(re.findall(r"stop_timeout_ticks: 64", process)), 5)
        self.assertTrue("max_backoff_ticks: 32" in process, "max_backoff_ticks: 32")
        self.assertTrue("pub const fn effective_backoff_ticks" in process, "pub const fn effective_backoff_ticks")
        self.assertTrue("pub fn stop_escalation" in process, "pub fn stop_escalation")
        guest = read("src/execution/unified_guest/recovery.rs")
        self.assertTrue("[RT-SVC-STOP-TIMEOUT]" in guest, "[RT-SVC-STOP-TIMEOUT]")
        dispatcher = read("src/execution/unified_guest/dispatcher.rs")
        self.assertTrue("with_context(svc_stop_escalation_check)" in dispatcher, "with_context(svc_stop_escalation_check)")

    def test_operator_commands_all_services(self):
        process = read("src/process/operator.rs")
        for name in ("fault", "ok", "once", "net", "kill"):
            for op in ("start", "stop", "restart"):
                self.assertTrue(f'b"svc {op} {name}"' in process, f'b"svc {op} {name}"')
        # Net codes stay 14/15/16; others follow in order.
        for base in ("4 => 14", "1 => 17", "2 => 20",
                     "3 => 23", "5 => 26"):
            self.assertTrue(base in process, base)
        init = read("userspace/init/src/main.rs")
        self.assertTrue("SVC_CODE_ORDER" in init, "SVC_CODE_ORDER")
        self.assertTrue("fn svc_command" in init, "fn svc_command")
        self.assertTrue("fn stop_all" in init, "fn stop_all")
        # Shutdown order in init: kill, net, ok.
        stop_all = init[init.index("fn stop_all"):]
        self.assertIn("[SVC_KILL, SVC_NET, SVC_OK]", stop_all[:200])

    def test_shutdown_order_generic(self):
        process = read("src/process/supervisor.rs")
        self.assertTrue("pub fn shutdown_order" in process, "pub fn shutdown_order")
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertTrue("shutdown_order()" in syscall, "shutdown_order()")
        self.assertNotIn("[(1, 5), (2, 4), (3, 3), (4, 2), (5, 1)]",
                         syscall)

    def test_heartbeat_kernel_consumed(self):
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertTrue("is_heartbeat_service" in syscall, "is_heartbeat_service")


if __name__ == "__main__":
    unittest.main()
