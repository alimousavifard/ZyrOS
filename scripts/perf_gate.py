#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""PERF-12 (ADR-117) performance regression gate.

Parses the count-based `[RT-PERF]` / `[RT-PHASE]` records
from one boot serial log and compares the gated metrics
against the calibrated thresholds in
`docs/perf-baseline.json`. Fails loudly (exit 1) when a
metric exceeds its threshold, when a record is missing,
duplicated or malformed, or when the log mode does not
match the requested scenario.

Count metrics (dispatches, trace bytes, ring drains) are
deterministic for a scripted boot and carry ~10% headroom.
Tick metrics are host/QEMU-dependent: they are gated only
against the existing PERF-05 phase budgets / tick cap and
a generous console bound, never against a tight value.
Production total ticks are not gated at all: the serial
script's deliberate idle dominates them.

This gate is local/manual until it is wired into CI
(ADR-117 records the exact step); thresholds were
calibrated on one host's QEMU and must be recalibrated
before they can fail a shared CI runner.
"""
import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_BASELINE = ROOT / "docs" / "perf-baseline.json"
RECORD = re.compile(r"\[(RT-PERF|RT-PHASE)\] ([^\r\n]+)")
FIELD = re.compile(r"(\w+)=(\w+)")


class PerfGateError(Exception):
    """A missing/malformed record or a regressed metric."""


def parse_records(text):
    """Return {record_name: {field: int_or_str}}.

    Exactly one `[RT-PERF]` and one `[RT-PHASE]` record
    must be present; numeric fields become ints.
    """
    records = {}
    for name, body in RECORD.findall(text):
        if name in records:
            raise PerfGateError(f"duplicate [{name}] record in log")
        fields = {}
        for key, value in FIELD.findall(body):
            fields[key] = int(value) if value.isdigit() else value
        records[name] = fields
    for required in ("RT-PERF", "RT-PHASE"):
        if required not in records:
            raise PerfGateError(
                f"missing [{required}] record: log is not a "
                "complete runtime boot or predates PERF-01")
    return records


def check_log(text, baseline, scenario=None):
    """Check one boot log; return (scenario, rows).

    Rows are (metric, observed, threshold_max, kind).
    Raises PerfGateError on any regression or gap.
    """
    records = parse_records(text)
    mode = records["RT-PERF"].get("mode")
    if records["RT-PHASE"].get("mode") != mode:
        raise PerfGateError(
            f"[RT-PHASE] mode {records['RT-PHASE'].get('mode')!r} "
            f"!= [RT-PERF] mode {mode!r}")
    if scenario is None:
        scenario = mode
    if scenario != mode:
        raise PerfGateError(
            f"log mode {mode!r} != requested scenario {scenario!r}")
    scenarios = baseline.get("scenarios", {})
    if scenario not in scenarios:
        raise PerfGateError(
            f"no perf baseline for scenario {scenario!r} "
            f"(have: {sorted(scenarios)})")
    rows = []
    failures = []
    for metric, spec in scenarios[scenario]["metrics"].items():
        record_name, _, field = metric.partition(".")
        value = records.get(record_name, {}).get(field)
        if not isinstance(value, int):
            failures.append(
                f"{metric}: missing from [{record_name}] record")
            continue
        rows.append((metric, value, spec["max"], spec["kind"]))
        if value > spec["max"]:
            failures.append(
                f"{metric}={value} exceeds max {spec['max']} "
                f"(calibrated baseline {spec['baseline']}, "
                f"kind={spec['kind']})")
    if failures:
        raise PerfGateError(
            "performance regression gate FAILED:\n  "
            + "\n  ".join(failures))
    return scenario, rows


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="PERF-12 performance regression gate")
    parser.add_argument("log", help="boot serial log to check")
    parser.add_argument(
        "--baseline", default=str(DEFAULT_BASELINE),
        help="baseline JSON (default docs/perf-baseline.json)")
    parser.add_argument(
        "--scenario", choices=("validation", "production"),
        default=None,
        help="expected scenario (default: infer from log mode)")
    args = parser.parse_args(argv)
    try:
        baseline = json.loads(
            Path(args.baseline).read_text(encoding="utf-8"))
        text = Path(args.log).read_text(
            encoding="utf-8", errors="replace")
        scenario, rows = check_log(text, baseline, args.scenario)
    except (OSError, ValueError, PerfGateError) as error:
        print(f"[PERF-GATE] FAIL {args.log}: {error}",
              file=sys.stderr)
        return 1
    print(f"[PERF-GATE] PASS scenario={scenario} log={args.log}")
    for metric, value, maximum, kind in rows:
        print(f"  {metric}={value} max={maximum} kind={kind}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
