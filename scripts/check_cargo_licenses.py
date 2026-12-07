#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Audit resolved Cargo package SPDX expressions in both ZyrOS workspaces.

The report is written even when Cargo metadata fails, so CI artifacts preserve
the exact workspace and stderr that prevented the dependency audit.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

from license_policy import expression_is_allowed

ROOT = Path(__file__).resolve().parents[1]
WORKSPACES = (ROOT / "Cargo.toml", ROOT / "platform" / "Cargo.toml")


def metadata_for(manifest: Path) -> dict:
    command = [
        "cargo", "metadata", "--format-version", "1", "--locked",
        "--manifest-path", str(manifest),
    ]
    try:
        result = subprocess.run(
            command,
            cwd=ROOT,
            check=False,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
    except OSError as error:
        raise RuntimeError(
            f"could not execute {' '.join(command)} for {manifest}: {error}"
        ) from error

    if result.returncode != 0:
        detail = result.stderr.strip() or result.stdout.strip() or "no Cargo diagnostic"
        raise RuntimeError(
            f"cargo metadata failed for workspace manifest {manifest} "
            f"(exit={result.returncode}):\n{detail}"
        )

    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise RuntimeError(
            f"cargo metadata returned invalid JSON for {manifest}: {error}"
        ) from error


def audit() -> tuple[list[str], list[str]]:
    lines = [
        "ZyrOS resolved Cargo dependency license report",
        "Policy: license-policy.toml",
        "Command: cargo metadata --format-version 1 --locked",
        "",
    ]
    failures: list[str] = []
    seen: set[tuple[str, str, str]] = set()

    for manifest in WORKSPACES:
        workspace_name = "Kernel" if manifest.parent == ROOT else "Hosted Platform"
        lines.append(f"[{workspace_name} workspace]")
        try:
            metadata = metadata_for(manifest)
        except (RuntimeError, OSError, json.JSONDecodeError) as error:
            detail = f"{workspace_name}: metadata resolution failed: {error}"
            failures.append(detail)
            lines.append(f"ERROR       {detail}")
            lines.append("")
            continue

        for package in sorted(
            metadata.get("packages", []),
            key=lambda item: (item["name"], item["version"]),
        ):
            key = (
                package["name"],
                package["version"],
                package.get("source") or "path",
            )
            if key in seen:
                continue
            seen.add(key)
            license_expression = package.get("license")
            if not license_expression:
                detail = (
                    f"{package['name']} {package['version']}: "
                    "missing SPDX license expression"
                )
                failures.append(detail)
                lines.append(f"REVIEW      {detail}")
                continue

            allowed = expression_is_allowed(license_expression)
            status = "ALLOW" if allowed else "REVIEW/DENY"
            lines.append(
                f"{status:11} {package['name']} {package['version']} — "
                f"{license_expression}"
            )
            if not allowed:
                failures.append(
                    f"{package['name']} {package['version']}: "
                    f"disallowed or unrecognized license {license_expression!r}"
                )
        lines.append("")

    lines.append(f"Packages inspected: {len(seen)}")
    lines.append(f"Policy failures: {len(failures)}")
    return lines, failures


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--report",
        type=Path,
        default=ROOT / "build" / "dependency-license-report.txt",
        help="report output path (default: build/dependency-license-report.txt)",
    )
    args = parser.parse_args()

    args.report.parent.mkdir(parents=True, exist_ok=True)
    # Write a durable marker before invoking Cargo. This guarantees an artifact
    # exists even if a later metadata command or policy evaluation fails.
    args.report.write_text(
        "ZyrOS resolved Cargo dependency license report\n"
        "Status: audit started; detailed results pending\n",
        encoding="utf-8",
    )

    try:
        lines, failures = audit()
    except Exception as error:  # preserve diagnostics for unexpected audit errors
        lines = [
            "ZyrOS resolved Cargo dependency license report",
            "Status: fatal audit error",
            f"ERROR: {type(error).__name__}: {error}",
        ]
        failures = [lines[-1]]

    args.report.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))
    if failures:
        for failure in failures:
            print(f"dependency license audit: {failure}", file=sys.stderr)
        return 1
    print("Dependency license audit passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
