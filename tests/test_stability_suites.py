# SPDX-License-Identifier: MIT OR Apache-2.0
"""STB-01 (ADR-109): stability suite command generation
and suite verdict. The QEMU driver itself is exercised
by short proof runs, not CI; everything decidable
without a guest is pinned here."""
import importlib.util
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
from stability_suites import (SUITES, Step, check_suite_log,
                              expected_markers, plan_boot, qemu_args)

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
            commands[-5:],
            ["svc stop net", "svc start net", "kill",
             "health", "shutdown"])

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


class SuiteVerdictTests(unittest.TestCase):
    def log_with_markers(self, suite, count):
        log = operational_log()
        for marker, want in expected_markers(suite, count).items():
            log += (marker + "\n") * want
        return log

    def test_clean_suite_boots_pass(self):
        for suite, count in (("boot-loop", 1), ("idle", 1),
                             ("mixed", 3), ("churn", 10)):
            ok, reason = check_suite_log(
                suite, count, self.log_with_markers(suite, count), 33)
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
