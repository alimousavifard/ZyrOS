#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Enumerate repository source files without traversing Git metadata."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

GENERATED_DIRECTORIES = frozenset(
    {
        ".git",
        "target",
        "build",
        "__pycache__",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
        ".venv",
        "venv",
        "node_modules",
    }
)


def _git_tracked_files(root: Path) -> tuple[Path, ...] | None:
    """Return the Git index file list, or None when root is not a Git root."""
    try:
        probe = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            cwd=root,
            check=False,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    except OSError:
        return None

    if probe.returncode != 0:
        return None

    try:
        git_root = Path(os.fsdecode(probe.stdout.strip())).resolve()
    except (OSError, RuntimeError):
        return None

    if git_root != root:
        return None

    listing = subprocess.run(
        ["git", "ls-files", "--cached", "-z"],
        cwd=root,
        check=False,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if listing.returncode != 0:
        detail = os.fsdecode(listing.stderr).strip()
        raise RuntimeError(detail or "git ls-files failed")

    return tuple(
        sorted(
            Path(os.fsdecode(raw_path))
            for raw_path in listing.stdout.split(b"\0")
            if raw_path
        )
    )


def _filesystem_files(root: Path) -> tuple[Path, ...]:
    """Safe fallback for source ZIPs that do not contain a Git working tree."""
    discovered: list[Path] = []
    for current, directories, filenames in os.walk(root):
        directories[:] = sorted(
            directory
            for directory in directories
            if directory not in GENERATED_DIRECTORIES
        )
        current_path = Path(current)
        for filename in filenames:
            discovered.append((current_path / filename).relative_to(root))
    return tuple(sorted(discovered))


def tracked_repository_files(root: Path) -> tuple[Path, ...]:
    """List files that belong to the repository, excluding Git's own metadata.

    In a Git checkout, the index is authoritative: only cached/tracked paths are
    returned, so the internal ``.git`` directory and untracked local artifacts
    are never mistaken for committed project content. In a source-only ZIP,
    use a pruned filesystem walk that skips known generated/local directories.
    """
    resolved_root = Path(root).resolve()
    git_files = _git_tracked_files(resolved_root)
    if git_files is not None:
        return git_files
    return _filesystem_files(resolved_root)
