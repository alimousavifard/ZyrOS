#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Audit resolved Cargo package SPDX expressions in both ZyrOS workspaces."""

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
    result = subprocess.run(
        [
            "cargo", "metadata", "--format-version", "1", "--locked",
            "--manifest-path", str(manifest),
        ],
        cwd=ROOT,
        check=False,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    if result.returncode != 0:
        raise RuntimeError(result.stderr.strip() or f"cargo metadata failed for {manifest}")
    return json.loads(result.stdout)


def audit() -> tuple[list[str], list[str]]:
    lines = ["ZyrOS resolved Cargo dependency license report", "Policy: license-policy.toml", ""]
    failures: list[str] = []
    seen: set[tuple[str, str, str]] = set()
    for manifest in WORKSPACES:
        metadata = metadata_for(manifest)
        workspace_name = "Kernel" if manifest.parent == ROOT else "Hosted Platform"
        lines.append(f"[{workspace_name} workspace]")
        for package in sorted(metadata.get("packages", []), key=lambda item: (item["name"], item["version"])):
            key = (package["name"], package["version"], package.get("source") or "path")
            if key in seen:
                continue
            seen.add(key)
            license_expression = package.get("license")
            if not license_expression:
                detail = f"{package['name']} {package['version']}: missing SPDX license expression"
                failures.append(detail)
                lines.append(f"REVIEW  {detail}")
                continue
            allowed = expression_is_allowed(license_expression)
            status = "ALLOW" if allowed else "REVIEW/DENY"
            lines.append(f"{status:11} {package['name']} {package['version']} — {license_expression}")
            if not allowed:
                failures.append(
                    f"{package['name']} {package['version']}: disallowed or unrecognized license {license_expression!r}"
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
    try:
        lines, failures = audit()
    except (RuntimeError, json.JSONDecodeError) as error:
        print(f"dependency license audit: {error}", file=sys.stderr)
        return 2
    args.report.parent.mkdir(parents=True, exist_ok=True)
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
