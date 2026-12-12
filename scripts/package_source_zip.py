#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Create a clean full-source ZIP from the Git index plus generated lockfile."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXCLUDED_PARTS = {
    ".git", "target", "build", "__pycache__", ".pytest_cache", ".mypy_cache",
    ".ruff_cache", ".venv", "venv", "node_modules",
}
EXCLUDED_SUFFIXES = {".zip", ".patch", ".iso", ".log", ".qcow2", ".img", ".dmp", ".pyc", ".pyo"}


def git_output(*args: str) -> str:
    result = subprocess.run(
        ["git", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True,
    )
    return result.stdout.strip()


def tracked_paths() -> list[Path]:
    result = subprocess.run(
        ["git", "ls-files", "--cached", "-z"], cwd=ROOT, check=True,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    return [Path(os.fsdecode(raw)) for raw in result.stdout.split(b"\0") if raw]


def should_include(path: Path) -> bool:
    # The generated manifest describes the packaged files and cannot hash itself.
    # Exclude a tracked/stale working-tree copy; the packager writes exactly one
    # fresh manifest after all source entries have been collected.
    if path.as_posix() == "SOURCE_MANIFEST.json":
        return False
    if any(part in EXCLUDED_PARTS for part in path.parts):
        return False
    if path.suffix.lower() in EXCLUDED_SUFFIXES:
        return False
    if path.name.endswith("_APPLY_GUIDE.md"):
        return False
    return True


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--include-platform-lock", action="store_true",
        help="include platform/Cargo.lock even when it was generated and is not tracked yet",
    )
    args = parser.parse_args()

    paths = {path for path in tracked_paths() if should_include(path)}
    if args.include_platform_lock:
        lock = Path("platform/Cargo.lock")
        if not (ROOT / lock).is_file():
            raise SystemExit("platform/Cargo.lock is missing; generate it before packaging")
        paths.add(lock)

    output = args.output if args.output.is_absolute() else ROOT / args.output
    output.parent.mkdir(parents=True, exist_ok=True)
    commit = git_output("rev-parse", "HEAD")
    modified_result = subprocess.run(
        ["git", "diff", "HEAD", "--name-only", "--no-renames"],
        cwd=ROOT, check=True, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True,
    )
    modified_paths = sorted(
        line for line in modified_result.stdout.splitlines() if line
    )
    entries = []
    with zipfile.ZipFile(output, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for relative in sorted(paths, key=lambda item: item.as_posix()):
            source = ROOT / relative
            if not source.is_file():
                raise SystemExit(f"tracked source file is missing: {relative.as_posix()}")
            data = source.read_bytes()
            archive.writestr(f"ZyrOS/{relative.as_posix()}", data)
            entries.append({
                "path": relative.as_posix(),
                "size": len(data),
                "sha256": hashlib.sha256(data).hexdigest(),
            })
        manifest = {
            "project": "ZyrOS",
            "snapshot_commit": commit,
            "snapshot_kind": "tracked working-tree contents at packaging time",
            "working_tree_modified_paths": modified_paths,
            "includes_generated_platform_lock": bool(args.include_platform_lock),
            "file_count": len(entries),
            "files": entries,
        }
        archive.writestr(
            "ZyrOS/SOURCE_MANIFEST.json",
            json.dumps(manifest, indent=2, sort_keys=True) + "\n",
        )
    print(f"Created {output} with {len(entries)} source files from {commit}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
