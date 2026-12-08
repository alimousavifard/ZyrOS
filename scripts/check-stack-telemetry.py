#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Validate phase-specific bootstrap stack watermark records from a QEMU log."""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

STACK_RECORD = re.compile(
    r"\[STACK\]\s+phase=(pre_reclaim|pre_cr3_transition|final_runtime_ready).*?"
    r"stack_bytes=(\d+).*?"
    r"high_water_bytes=(\d+).*?"
    r"headroom_bytes=(\d+).*?"
    r"canary_bytes=(\d+)"
)
REQUIRED_PHASES = ("pre_reclaim", "pre_cr3_transition", "final_runtime_ready")


def parse_records(text: str) -> dict[str, dict[str, int]]:
    records: dict[str, dict[str, int]] = {}
    for line_number, line in enumerate(text.splitlines(), start=1):
        match = STACK_RECORD.search(line)
        if match is None:
            continue
        phase, stack_bytes, high_water, headroom, canary = match.groups()
        if phase in records:
            raise ValueError(f"duplicate {phase} stack record at line {line_number}")
        records[phase] = {
            "stack_bytes": int(stack_bytes),
            "high_water_bytes": int(high_water),
            "headroom_bytes": int(headroom),
            "canary_bytes": int(canary),
        }
    missing = [phase for phase in REQUIRED_PHASES if phase not in records]
    if missing:
        raise ValueError(f"missing stack telemetry phase(s): {', '.join(missing)}")
    return records


def validate_records(
    records: dict[str, dict[str, int]],
    expected_stack_bytes: int,
    minimum_headroom_bytes: int,
    expected_canary_bytes: int,
) -> None:
    for phase in REQUIRED_PHASES:
        record = records[phase]
        if record["stack_bytes"] != expected_stack_bytes:
            raise ValueError(
                f"{phase}: expected stack_bytes={expected_stack_bytes}, "
                f"observed {record['stack_bytes']}"
            )
        if record["canary_bytes"] != expected_canary_bytes:
            raise ValueError(
                f"{phase}: expected canary_bytes={expected_canary_bytes}, "
                f"observed {record['canary_bytes']}"
            )
        if record["headroom_bytes"] < minimum_headroom_bytes:
            raise ValueError(
                f"{phase}: headroom {record['headroom_bytes']} is below "
                f"minimum {minimum_headroom_bytes}"
            )
        accounted = (
            record["high_water_bytes"]
            + record["headroom_bytes"]
            + record["canary_bytes"]
        )
        if accounted != record["stack_bytes"]:
            raise ValueError(
                f"{phase}: high-water + headroom + canary = {accounted}, "
                f"expected {record['stack_bytes']}"
            )

    previous_phase = REQUIRED_PHASES[0]
    for phase in REQUIRED_PHASES[1:]:
        previous = records[previous_phase]
        current = records[phase]
        if current["high_water_bytes"] < previous["high_water_bytes"]:
            raise ValueError(f"{phase} high-water regressed below {previous_phase}")
        if current["headroom_bytes"] > previous["headroom_bytes"]:
            raise ValueError(f"{phase} headroom increased above {previous_phase}")
        previous_phase = phase


def main() -> int:
    argument_parser = argparse.ArgumentParser(description=__doc__)
    argument_parser.add_argument("--serial-log", required=True, type=Path)
    argument_parser.add_argument("--expected-stack-bytes", type=int, default=65536)
    argument_parser.add_argument("--minimum-headroom-bytes", type=int, default=2048)
    argument_parser.add_argument("--expected-canary-bytes", type=int, default=256)
    args = argument_parser.parse_args()

    try:
        text = args.serial_log.read_text(encoding="utf-8", errors="replace")
        records = parse_records(text)
        validate_records(
            records,
            expected_stack_bytes=args.expected_stack_bytes,
            minimum_headroom_bytes=args.minimum_headroom_bytes,
            expected_canary_bytes=args.expected_canary_bytes,
        )
    except (OSError, ValueError) as error:
        print(f"BOOT DIAGNOSIS: {error}", file=sys.stderr)
        return 1

    for phase in REQUIRED_PHASES:
        record = records[phase]
        print(
            "\t".join(
                (
                    phase,
                    str(record["stack_bytes"]),
                    str(record["high_water_bytes"]),
                    str(record["headroom_bytes"]),
                    str(record["canary_bytes"]),
                )
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
