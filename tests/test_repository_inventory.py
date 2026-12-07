#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for the metadata checker's repository file inventory."""

from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

from repository_inventory import GENERATED_DIRECTORIES, tracked_repository_files  # noqa: E402


class RepositoryInventoryTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary_directory.name)
        subprocess.run(["git", "init", "--quiet"], cwd=self.root, check=True)
        subprocess.run(
            ["git", "config", "user.email", "zyros-ci@example.invalid"],
            cwd=self.root,
            check=True,
        )
        subprocess.run(
            ["git", "config", "user.name", "ZyrOS CI Test"],
            cwd=self.root,
            check=True,
        )

    def tearDown(self) -> None:
        self.temporary_directory.cleanup()

    def _git_add(self, *paths: str, force: bool = False) -> None:
        command = ["git", "add"]
        if force:
            command.append("-f")
        command.extend(paths)
        subprocess.run(command, cwd=self.root, check=True)

    def test_git_metadata_is_not_in_repository_inventory(self) -> None:
        (self.root / "README.md").write_text("ZyrOS\n", encoding="utf-8")
        (self.root / "src").mkdir()
        (self.root / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
        self._git_add("README.md", "src/main.rs")

        paths = tracked_repository_files(self.root)

        self.assertIn(Path("README.md"), paths)
        self.assertIn(Path("src/main.rs"), paths)
        self.assertFalse(any(".git" in path.parts for path in paths))
        self.assertTrue((self.root / ".git" / "config").is_file())

    def test_committed_generated_directory_remains_visible(self) -> None:
        generated = self.root / "build" / "committed.iso"
        generated.parent.mkdir()
        generated.write_bytes(b"not-a-real-iso")
        self._git_add("build/committed.iso", force=True)

        paths = tracked_repository_files(self.root)

        self.assertIn(Path("build/committed.iso"), paths)
        self.assertIn("build", GENERATED_DIRECTORIES)

    def test_untracked_local_artifact_is_not_treated_as_committed(self) -> None:
        (self.root / "README.md").write_text("ZyrOS\n", encoding="utf-8")
        self._git_add("README.md")
        local_artifact = self.root / "target" / "kernel.elf"
        local_artifact.parent.mkdir()
        local_artifact.write_bytes(b"local build")

        paths = tracked_repository_files(self.root)

        self.assertIn(Path("README.md"), paths)
        self.assertNotIn(Path("target/kernel.elf"), paths)

    def test_source_archive_fallback_prunes_git_and_build_directories(self) -> None:
        # Use a nested non-Git root so Git cannot discover the test fixture's
        # parent repository, exercising the source-archive fallback explicitly.
        archive_root = self.root / "source-archive"
        archive_root.mkdir()
        (archive_root / "docs").mkdir()
        (archive_root / "docs" / "STATUS.md").write_text("status\n", encoding="utf-8")
        (archive_root / ".git").mkdir()
        (archive_root / ".git" / "config").write_text("metadata", encoding="utf-8")
        (archive_root / "target").mkdir()
        (archive_root / "target" / "kernel.elf").write_bytes(b"build")

        paths = tracked_repository_files(archive_root)

        self.assertEqual(paths, (Path("docs/STATUS.md"),))


if __name__ == "__main__":
    unittest.main()
