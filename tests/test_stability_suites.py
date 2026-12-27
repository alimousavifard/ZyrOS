# SPDX-License-Identifier: MIT OR Apache-2.0
"""STB-01 (ADR-109) stability suites, TEST-01
(ADR-114) semantic verdict: suite command generation,
marker counts, and parsed-reply checks (health
identity/uptime advance, mixed ping 4/4, churn
spawn/reap/buddy bounds, boot-loop identity sequence).
The QEMU driver itself is exercised by short proof
runs, not CI; everything decidable without a guest is
pinned here, including the reproduced false passes:
identical idle uptimes and a 0/4 mixed ping."""
import importlib.util
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
from stability_suites import (SUITES, Step, check_boot_sequence,
                              check_suite_log, expected_markers,
                              parse_health, plan_boot, qemu_args)

_spec = importlib.util.spec_from_file_location(
    "test_stability_verdict", ROOT / "tests" / "test_stability_verdict.py")
_verdict_tests = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_verdict_tests)
operational_log = _verdict_tests.operational_log


class PlanTests(unittest.TestCase):
    def test_every_plan_ends_with_one_shutdown(self):
        for suite in SUITES:
            steps = plan_boot(suite, count=3, seconds=7)
            commands = [s.command for s in steps if s.command]
            self.assertEqual(commands[-1], "shutdown", suite)
            self.assertEqual(commands.count("shutdown"), 1, suite)
            self.assertNotIn("reboot", commands, suite)

    def test_boot_loop_plan_is_health_then_shutdown(self):
        self.assertEqual(
            plan_boot("boot-loop"),
            [Step("health", "health: id="),
             Step("shutdown")])

    def test_idle_plan_sleeps_between_health_checks(self):
        steps = plan_boot("idle", seconds=42)
        self.assertEqual([s.sleep for s in steps], [0.0, 42.0, 0.0, 0.0])
        self.assertEqual(
            [s.command for s in steps],
            ["health", None, "health", "shutdown"])

    def test_mixed_cycles_repeat_the_operator_surface(self):
        steps = plan_boot("mixed", count=2)
        commands = [s.command for s in steps if s.command]
        cycle = ["help", "health", "status", "spawn",
                 "write note stb-mixed", "read note",
                 "net status", "ping 10.0.2.2", "svc restart net"]
        self.assertEqual(commands, cycle * 2 + ["shutdown"])
        # Every non-shutdown command waits for its reply.
        for step in steps[:-1]:
            self.assertIsNotNone(step.expect, step)

    def test_churn_cycles_spawn_and_restart_then_kill_once(self):
        steps = plan_boot("churn", count=4)
        commands = [s.command for s in steps if s.command]
        self.assertEqual(commands.count("spawn"), 4)
        self.assertEqual(commands.count("svc restart net"), 4)
        # killsvc budget exhausts by design: exactly once.
        self.assertEqual(commands.count("kill"), 1)
        self.assertEqual(
            commands[-6:],
            ["svc stop net", "svc start net", "kill",
             "health", "status", "shutdown"])

    def test_unknown_suite_rejected(self):
        with self.assertRaises(ValueError):
            plan_boot("bogus")
        with self.assertRaises(ValueError):
            expected_markers("bogus")

    def test_qemu_args_are_the_production_shape(self):
        args = qemu_args("build/zyros.iso", "build/disk.img")
        joined = " ".join(args)
        for needle in ("-machine q35", "-cdrom build/zyros.iso",
                       "isa-debug-exit,iobase=0x501",
                       "file=build/disk.img",
                       "virtio-blk-pci", "virtio-net-pci",
                       "mac=52:54:00:12:34:56"):
            self.assertIn(needle, joined)


def health_line(up, boot=3, node="0123456789abcdef"):
    return (f"health: id={node} boot={boot:04d} up={up:06d} "
            "svc=idle/0,run/0,idle/0,run/0,idle/0 cpu=1 "
            "ram=064899 dev=blk,com1,lapic,net1\n")


STATUS_LINE = ("status: fault=idle/0/none ok=running/0/none "
               "once=idle/0/none net=running/0/none "
               "kill=idle/0/none\n")


class SuiteVerdictTests(unittest.TestCase):
    def log_with_markers(self, suite, count):
        log = operational_log()
        healths = {"boot-loop": 1, "idle": 2,
                   "mixed": count, "churn": 1}[suite]
        for index in range(healths):
            log += health_line(1000 + index * 5000)
        for marker, want in expected_markers(suite, count).items():
            if marker in ("health: id=", "status: fault=",
                          "ping: replies="):
                continue
            log += (marker + "\n") * want
        if suite == "mixed":
            log += STATUS_LINE * count
            log += "ping: replies=4/4 arp=ok drops=0 timeout=0\n" * count
        if suite == "churn":
            log += STATUS_LINE
        return log

    def test_clean_suite_boots_pass(self):
        for suite, count in (("boot-loop", 1), ("idle", 1),
                             ("mixed", 3), ("churn", 10)):
            ok, reason = check_suite_log(
                suite, count, self.log_with_markers(suite, count),
                33, seconds=5.0)
            self.assertTrue(ok, f"{suite}: {reason}")

    def test_missing_marker_rejected(self):
        log = self.log_with_markers("churn", 2).replace(
            "spawn: exit=42\n", "", 1)
        ok, reason = check_suite_log("churn", 2, log, 33)
        self.assertFalse(ok)
        self.assertIn("spawn: exit=42", reason)

    def test_extra_marker_rejected(self):
        log = self.log_with_markers("mixed", 1) + "note: stored\n"
        ok, _ = check_suite_log("mixed", 1, log, 33)
        self.assertFalse(ok)

    def test_idle_identical_uptime_rejected(self):
        # Reproduced TEST-01 false pass: two health
        # replies with identical uptime passed on marker
        # counts alone.
        log = self.log_with_markers("idle", 1).replace(
            "up=006000", "up=001000")
        ok, reason = check_suite_log(
            "idle", 1, log, 33, seconds=5.0)
        self.assertFalse(ok)
        self.assertIn("uptime gained", reason)

    def test_idle_uptime_must_match_duration(self):
        log = self.log_with_markers("idle", 1)
        ok, _ = check_suite_log("idle", 1, log, 33, seconds=60.0)
        self.assertFalse(ok)

    def test_mixed_ping_zero_replies_rejected(self):
        # Reproduced TEST-01 false pass: ping 0/4 passed
        # because only the "ping: replies=" prefix counted.
        log = self.log_with_markers("mixed", 2).replace(
            "ping: replies=4/4 arp=ok drops=0 timeout=0",
            "ping: replies=0/4 arp=no drops=0 timeout=1", 1)
        ok, reason = check_suite_log("mixed", 2, log, 33)
        self.assertFalse(ok)
        self.assertIn("ping", reason)

    def test_mixed_status_net_not_running_rejected(self):
        log = self.log_with_markers("mixed", 1).replace(
            "net=running/0/none", "net=stopped/1/operator-stop")
        ok, reason = check_suite_log("mixed", 1, log, 33)
        self.assertFalse(ok)
        self.assertIn("netsvc not running", reason)

    def test_health_identity_change_rejected(self):
        log = self.log_with_markers("idle", 1).replace(
            "id=0123456789abcdef boot=0003 up=006000",
            "id=fedcba9876543210 boot=0003 up=006000")
        ok, reason = check_suite_log(
            "idle", 1, log, 33, seconds=5.0)
        self.assertFalse(ok)
        self.assertIn("node id changed", reason)

    def test_churn_frame_leak_rejected(self):
        log = operational_log(buddy_delta=4096,
                              buddy_free_after=64899 - 4096)
        log += health_line(1000) + STATUS_LINE
        for marker, want in expected_markers("churn", 2).items():
            if marker in ("health: id=", "status: fault="):
                continue
            log += (marker + "\n") * want
        ok, reason = check_suite_log("churn", 2, log, 33)
        self.assertFalse(ok)
        # The operational checker already pins the exact
        # retained set; the suite bound is the second
        # layer if that ever loosens.
        self.assertTrue("buddy" in reason.lower(), reason)

    def test_boot_sequence_identity_and_count(self):
        first = health_line(1000, boot=3)
        ok, reason, current = check_boot_sequence(None, first)
        self.assertTrue(ok, reason)
        ok, reason, current = check_boot_sequence(
            current, health_line(900, boot=4))
        self.assertTrue(ok, reason)
        # Same boot count again: identity did not persist
        # as a fresh boot record.
        ok, reason, _ = check_boot_sequence(
            current, health_line(900, boot=4))
        self.assertFalse(ok)
        self.assertIn("boot count", reason)
        # New node id on the shared disk: identity replaced.
        ok, reason, _ = check_boot_sequence(
            current, health_line(900, boot=5,
                                 node="fedcba9876543210"))
        self.assertFalse(ok)
        self.assertIn("node id changed", reason)

    def test_parse_health(self):
        self.assertEqual(
            parse_health(health_line(123456, boot=7)),
            [("0123456789abcdef", 7, 123456)])
        self.assertEqual(parse_health("health: id=\n"), [])

    def test_strict_boot_verdict_still_applies(self):
        log = self.log_with_markers("idle", 1)
        for exit_code in (0, 1, 124):
            ok, _ = check_suite_log("idle", 1, log, exit_code)
            self.assertFalse(ok, exit_code)
        ok, _ = check_suite_log(
            "idle", 1, log + "[RT-FAIL] class=x domain=resource\n", 33)
        self.assertFalse(ok)


if __name__ == "__main__":
    unittest.main()
