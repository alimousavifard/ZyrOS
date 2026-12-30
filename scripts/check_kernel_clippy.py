#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Kernel Clippy warning ratchet (QUAL-01, ADR-133).

Runs Clippy on the kernel package for the freestanding
target and counts diagnostics by lint code. The counts
must not exceed docs/kernel-clippy-baseline.json: a new
lint code, an increased count, or any error diagnostic
fails the gate. Decreases pass and should be recorded by
lowering the baseline in the same change that earns them
(--write-baseline regenerates it from a fresh run).

The baseline is a ratchet, not an allowance: most of the
remaining count is dead_code for host-model code that the
MODEL host tests compile with --test (net/runtime/
schedpol models) and feature-gated probe paths, which
must not be deleted to silence the default profile.
Counts are toolchain-sensitive; when the pinned/stable
toolchain moves and counts shift without a code change,
regenerate the baseline in its own reviewed change.
"""

import argparse
import collections
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "docs" / "kernel-clippy-baseline.json"
CLIPPY_CMD = [
    "cargo",
    "clippy",
    "--locked",
    "-p",
    "zyros-kernel",
    "--target",
    "x86_64-unknown-none",
    "--message-format=json",
]


def count_diagnostics(lines):
    """Count warning/error diagnostics by lint code.

    Returns (counts, errors): counts maps lint code to
    warning count; errors is the number of error-level
    diagnostics (never baselined).
    """
    counts = collections.Counter()
    errors = 0
    for line in lines:
        try:
            message = json.loads(line)
        except (ValueError, TypeError):
            continue
        if message.get("reason") != "compiler-message":
            continue
        diagnostic = message.get("message") or {}
        level = diagnostic.get("level")
        if level == "error":
            errors += 1
        elif level == "warning":
            code = (diagnostic.get("code") or {}).get("code")
            counts[code or "uncoded"] += 1
    return counts, errors


def compare(counts, errors, baseline):
    """Return a list of ratchet violations (empty = pass)."""
    problems = []
    if errors:
        problems.append(f"{errors} error diagnostic(s); errors are never baselined")
    allowed = baseline.get("by_code") or {}
    for code in sorted(set(counts) | set(allowed)):
        actual = counts.get(code, 0)
        limit = allowed.get(code, 0)
        if actual > limit:
            problems.append(
                f"{code}: {actual} warning(s) exceeds baseline {limit}"
            )
    total = sum(counts.values())
    total_limit = baseline.get("total", 0)
    if total > total_limit:
        problems.append(f"total: {total} warning(s) exceeds baseline {total_limit}")
    return problems


def run_clippy():
    proc = subprocess.run(
        CLIPPY_CMD,
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    if proc.returncode != 0 and proc.stderr.strip():
        # Keep diagnostics parseable from stdout, but do not hide
        # environment failures (missing target/toolchain) from the
        # operator running the gate.
        print(proc.stderr.rstrip(), file=sys.stderr)
    return proc.stdout.splitlines(), proc.returncode


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--write-baseline",
        action="store_true",
        help="regenerate the baseline from a fresh Clippy run",
    )
    args = parser.parse_args(argv)

    lines, returncode = run_clippy()
    counts, errors = count_diagnostics(lines)
    total = sum(counts.values())

    if args.write_baseline:
        if errors or returncode != 0:
            print(
                f"refusing to baseline: clippy exit={returncode} errors={errors}",
                file=sys.stderr,
            )
            return 1
        baseline = {
            "package": "zyros-kernel",
            "target": "x86_64-unknown-none",
            "total": total,
            "by_code": dict(sorted(counts.items())),
        }
        BASELINE.write_text(json.dumps(baseline, indent=2) + "\n")
        print(f"baseline written: total={total} codes={len(counts)}")
        return 0

    baseline = json.loads(BASELINE.read_text())
    problems = compare(counts, errors, baseline)
    if returncode != 0 and not errors:
        problems.append(f"clippy exited {returncode} without error diagnostics")
    if problems:
        print("kernel clippy ratchet FAILED (QUAL-01, ADR-133):", file=sys.stderr)
        for problem in problems:
            print(f"  {problem}", file=sys.stderr)
        print(
            "Fix the new warnings, or lower/raise the baseline only in a "
            "reviewed change that explains the shift.",
            file=sys.stderr,
        )
        return 1
    print(
        f"kernel clippy ratchet passed: total={total} "
        f"(baseline {baseline.get('total', 0)}), codes={len(counts)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
