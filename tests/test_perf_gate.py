# SPDX-License-Identifier: MIT OR Apache-2.0
"""PERF-12 (ADR-117) performance regression gate tests.

Synthetic logs are built from the calibrated baseline
values themselves, so the pass case is exactly the
calibration point; negative cases inflate one count
metric past its threshold, drop a record, duplicate a
record, drop a gated field, and mismatch the scenario.
"""
import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = json.loads(
    (ROOT / "docs" / "perf-baseline.json").read_text(encoding="utf-8"))

spec = importlib.util.spec_from_file_location(
    "perf_gate", ROOT / "scripts" / "perf_gate.py")
perf_gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(perf_gate)


def synthetic_log(scenario, inflate=None, drop_record=None,
                  duplicate=False, drop_field=None):
    """One [RT-PERF] + one [RT-PHASE] line at baseline."""
    fields = {"RT-PERF": {"mode": scenario},
              "RT-PHASE": {"mode": scenario}}
    for metric, metric_spec in (
            BASELINE["scenarios"][scenario]["metrics"].items()):
        record, _, field = metric.partition(".")
        value = metric_spec["baseline"]
        if inflate == metric:
            value = metric_spec["max"] + 1
        if drop_field != metric:
            fields[record][field] = value
    lines = []
    for record in ("RT-PERF", "RT-PHASE"):
        if record == drop_record:
            continue
        body = " ".join(f"{k}={v}" for k, v in fields[record].items())
        lines.append(f"[{record}] {body}")
        if duplicate and record == "RT-PERF":
            lines.append(f"[{record}] {body}")
    return "\n".join(lines) + "\n"


class PerfGateTests(unittest.TestCase):
    def test_baseline_logs_pass_both_scenarios(self):
        for scenario in ("validation", "production"):
            checked, rows = perf_gate.check_log(
                synthetic_log(scenario), BASELINE)
            self.assertEqual(checked, scenario)
            self.assertEqual(
                len(rows),
                len(BASELINE["scenarios"][scenario]["metrics"]))

    def test_regressed_count_metric_rejected(self):
        log = synthetic_log(
            "validation", inflate="RT-PERF.dispatches")
        with self.assertRaises(perf_gate.PerfGateError) as ctx:
            perf_gate.check_log(log, BASELINE)
        self.assertIn("RT-PERF.dispatches", str(ctx.exception))
        self.assertIn("exceeds max", str(ctx.exception))

    def test_regressed_trace_bytes_rejected(self):
        log = synthetic_log(
            "production", inflate="RT-PERF.trace_bytes")
        with self.assertRaises(perf_gate.PerfGateError):
            perf_gate.check_log(log, BASELINE)

    def test_missing_record_rejected(self):
        for record in ("RT-PERF", "RT-PHASE"):
            log = synthetic_log("validation", drop_record=record)
            with self.assertRaises(perf_gate.PerfGateError) as ctx:
                perf_gate.check_log(log, BASELINE)
            self.assertIn(f"missing [{record}]", str(ctx.exception))

    def test_duplicate_record_rejected(self):
        log = synthetic_log("validation", duplicate=True)
        with self.assertRaises(perf_gate.PerfGateError) as ctx:
            perf_gate.check_log(log, BASELINE)
        self.assertIn("duplicate", str(ctx.exception))

    def test_missing_gated_field_rejected(self):
        log = synthetic_log(
            "validation", drop_field="RT-PERF.console_dispatches")
        with self.assertRaises(perf_gate.PerfGateError) as ctx:
            perf_gate.check_log(log, BASELINE)
        self.assertIn("missing", str(ctx.exception))

    def test_scenario_mismatch_rejected(self):
        log = synthetic_log("production")
        with self.assertRaises(perf_gate.PerfGateError) as ctx:
            perf_gate.check_log(log, BASELINE, scenario="validation")
        self.assertIn("requested scenario", str(ctx.exception))

    def test_thresholds_have_documented_headroom(self):
        # Every max must exceed its calibrated baseline;
        # tick kinds must be the generous/budget forms,
        # never a tight count-style bound.
        for scenario in BASELINE["scenarios"].values():
            for metric, metric_spec in scenario["metrics"].items():
                self.assertGreater(
                    metric_spec["max"], metric_spec["baseline"],
                    metric)
                if metric.endswith("_tick") or metric.endswith(
                        "_ticks"):
                    self.assertTrue(
                        metric_spec["kind"].startswith("tick"),
                        metric)

    def test_cli_pass_and_fail_exit_codes(self):
        with tempfile.TemporaryDirectory() as tmp:
            good = Path(tmp) / "good.log"
            good.write_text(synthetic_log("validation"))
            bad = Path(tmp) / "bad.log"
            bad.write_text(synthetic_log(
                "validation", inflate="RT-PERF.dispatches"))
            for path, expected in ((good, 0), (bad, 1)):
                result = subprocess.run(
                    [sys.executable,
                     str(ROOT / "scripts" / "perf_gate.py"),
                     str(path)],
                    capture_output=True, text=True)
                self.assertEqual(
                    result.returncode, expected,
                    result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
