# SPDX-License-Identifier: MIT OR Apache-2.0
"""RES-01 (ADR-110): resource-quota source audit.

The quota model (`src/quotas.rs`) is host-tested through
the existing `MODEL=src/process.rs` steps. This test
pins the cross-file contracts the Rust tests cannot
see: the serial layer's duplicated log-quota constants
stay equal to the model's, every quota boundary is
wired at its guest site, quota class strings classify
as the STB-02 resource domain, and the `[RT-PERF]`
quota fields stay append-only after `tx_reap_skips`.
"""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def read(rel):
    return (ROOT / rel).read_text(encoding="utf-8")


def const_value(text, name):
    match = re.search(rf"pub const {name}: u64 = (\d+);", text)
    assert match, f"missing const {name}"
    return int(match.group(1))


class ResourceQuotaAuditTests(unittest.TestCase):
    def test_log_quota_constants_mirror_serial_layer(self):
        quotas = read("src/quotas.rs")
        serial = read("src/arch/x86_64/serial.rs")
        for name in ("LOG_WINDOW_TICKS", "LOG_RECORDS_PER_WINDOW"):
            self.assertEqual(const_value(quotas, name),
                             const_value(serial, name), name)

    def test_quota_values_are_generous_but_bounded(self):
        quotas = read("src/quotas.rs")
        # CPU: budget below the window (throttling is
        # reachable) but at least half of it (demo/serial
        # services are never throttled in a clean boot).
        window = const_value(quotas, "CPU_WINDOW_TICKS")
        default = const_value(quotas, "CPU_BUDGET_DEFAULT_TICKS")
        ceiling = const_value(quotas, "CPU_BUDGET_MAX_TICKS")
        self.assertLessEqual(window // 2, default)
        self.assertLessEqual(default, ceiling)
        self.assertLess(ceiling, window)
        # Child quota is the geometry maximum (8-entry
        # table minus init): the demo cap proof's eighth
        # spawn is the guest-visible quota refusal.
        self.assertEqual(const_value(quotas, "CHILD_QUOTA_PER_PARENT"), 7)
        # Storage byte quota covers the request quota at
        # the maximum note size class (64 B): requests
        # bind first for full-size notes, bytes for
        # oversized streams, neither is decorative.
        self.assertEqual(
            const_value(quotas, "STORAGE_WRITE_BYTES"),
            const_value(quotas, "STORAGE_WRITE_REQUESTS") * 64)

    def test_every_quota_boundary_is_wired(self):
        # ARCH-01: tick charge/throttle in dispatcher,
        # eligibility/net-RX admission in recovery.
        guest = (read("src/execution/unified_guest/dispatcher.rs")
                 + read("src/execution/unified_guest/recovery.rs"))
        syscall = read("src/execution/unified_guest/syscall.rs")
        serial = read("src/arch/x86_64/serial.rs")
        # CPU: tick charge + eligibility scan + throttle idle.
        self.assertIn("charge_cpu_tick", guest)
        self.assertIn("quota_eligible", guest)
        self.assertIn("begin_throttle_idle", guest)
        # IPC: stable service+generation key at send.
        self.assertIn("quota_key(context, pid, slot)", syscall)
        self.assertIn("send_with_quota", syscall)
        # Storage / net TX / child / console log at the
        # syscall boundary; net RX in the dispatcher poll.
        self.assertIn("admit_storage_write", syscall)
        self.assertIn("admit_storage_read", syscall)
        self.assertIn("admit_net_tx", syscall)
        self.assertIn("admit_net_rx", guest)
        self.assertIn("child_admissible", syscall)
        self.assertIn("admit_console_log", syscall)
        # Overall log quota in the serial layer, Error exempt.
        self.assertIn("admit_log_record", serial)
        self.assertIn("level != Level::Error", serial)

    def test_quota_classes_classify_as_resource(self):
        quotas = read("src/quotas.rs")
        classes = re.findall(r'=> "(quota-[a-z]+)"', quotas)
        self.assertEqual(
            sorted(classes),
            ["quota-child", "quota-cpu", "quota-log",
             "quota-net", "quota-storage"])
        # STB-02 prefix rule: quota- is the resource
        # domain (reject-request), never a halt class.
        errors = read("src/errors.rs")
        self.assertIn('"quota-"', errors)

    def test_rt_perf_quota_fields_append_only(self):
        runtime = read("src/boot/orchestrator/runtime.rs")
        perf = runtime[runtime.index('"[RT-PERF] mode="'):]
        fields = re.findall(r'" ([a-z_]+)=', perf[:perf.index('"\\r\\n"')])
        # NET-01 appends six net telemetry fields after
        # the RES-01 quota fields (append-only).
        self.assertEqual(fields[-15:], [
            "quota_cpu_ticks", "quota_cpu_throttled_skips",
            "quota_cpu_throttle_idles", "quota_ipc_rejects",
            "quota_storage_rejects", "quota_net_tx_rejects",
            "quota_net_rx_drops", "quota_child_rejects",
            "quota_log_drops", "net_rx_ring_drops",
            "net_rx_queued", "net_tx_full_drops",
            "net_tx_link_drops", "net_link_up",
            "net_link_transitions"])
        self.assertEqual(fields[-16], "tx_reap_skips")


if __name__ == "__main__":
    unittest.main()
