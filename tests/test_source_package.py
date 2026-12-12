#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression tests for source ZIP exclusion and generated lock inclusion."""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "package_source_zip.py"


class SourcePackageTests(unittest.TestCase):
    def test_packager_uses_git_index_and_includes_generated_lock_only_when_requested(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "scripts").mkdir()
            (root / "scripts" / "package_source_zip.py").write_bytes(SCRIPT.read_bytes())
            (root / "README.md").write_text("ZyrOS\n", encoding="utf-8")
            # A stale tracked manifest must never be copied into the generated
            # archive or listed as one of the files that the new manifest hashes.
            (root / "SOURCE_MANIFEST.json").write_text('{"stale": true}\n', encoding="utf-8")
            (root / "platform").mkdir()
            (root / "platform" / "Cargo.lock").write_text("version = 4\n", encoding="utf-8")
            (root / "build").mkdir()
            (root / "build" / "output.iso").write_bytes(b"local")
            subprocess.run(["git", "init", "--quiet"], cwd=root, check=True)
            subprocess.run(["git", "config", "user.email", "test@example.invalid"], cwd=root, check=True)
            subprocess.run(["git", "config", "user.name", "ZyrOS Test"], cwd=root, check=True)
            subprocess.run([
                "git", "add", "README.md", "SOURCE_MANIFEST.json",
                "scripts/package_source_zip.py",
            ], cwd=root, check=True)
            subprocess.run(["git", "commit", "--quiet", "-m", "fixture"], cwd=root, check=True)

            # Run the script from the fixture root by copying it to the expected project path.
            script = root / "scripts" / "package_source_zip.py"
            no_lock_zip = root / "without-lock.zip"
            subprocess.run([sys.executable, str(script), "--output", str(no_lock_zip)], cwd=root, check=True)
            with zipfile.ZipFile(no_lock_zip) as archive:
                names = archive.namelist()
                self.assertIn("ZyrOS/README.md", names)
                self.assertNotIn("ZyrOS/.git/config", names)
                self.assertNotIn("ZyrOS/build/output.iso", names)
                self.assertNotIn("ZyrOS/platform/Cargo.lock", names)
                self.assertEqual(names.count("ZyrOS/SOURCE_MANIFEST.json"), 1)
                manifest = json.loads(archive.read("ZyrOS/SOURCE_MANIFEST.json"))
                self.assertNotIn("SOURCE_MANIFEST.json", {
                    entry["path"] for entry in manifest["files"]
                })
                for entry in manifest["files"]:
                    data = archive.read(f"ZyrOS/{entry['path']}")
                    self.assertEqual(len(data), entry["size"])
                    self.assertEqual(hashlib.sha256(data).hexdigest(), entry["sha256"])

            # A staged tracked source file must be captured and disclosed.
            (root / "README.md").write_text("ZyrOS staged snapshot\n", encoding="utf-8")
            subprocess.run(["git", "add", "README.md"], cwd=root, check=True)
            with_lock_zip = root / "with-lock.zip"
            subprocess.run([
                sys.executable, str(script), "--output", str(with_lock_zip),
                "--include-platform-lock",
            ], cwd=root, check=True)
            with zipfile.ZipFile(with_lock_zip) as archive:
                names = archive.namelist()
                self.assertIn("ZyrOS/platform/Cargo.lock", names)
                self.assertEqual(names.count("ZyrOS/SOURCE_MANIFEST.json"), 1)
                self.assertEqual(
                    archive.read("ZyrOS/README.md"),
                    b"ZyrOS staged snapshot\n",
                )
                manifest = json.loads(archive.read("ZyrOS/SOURCE_MANIFEST.json"))
                self.assertTrue(manifest["includes_generated_platform_lock"])
                self.assertEqual(manifest["snapshot_commit"], subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=root, text=True
                ).strip())
                self.assertEqual(
                    manifest["snapshot_kind"],
                    "tracked working-tree contents at packaging time",
                )
                self.assertNotIn("SOURCE_MANIFEST.json", {
                    entry["path"] for entry in manifest["files"]
                })
                for entry in manifest["files"]:
                    data = archive.read(f"ZyrOS/{entry['path']}")
                    self.assertEqual(len(data), entry["size"])
                    self.assertEqual(hashlib.sha256(data).hexdigest(), entry["sha256"])
                self.assertIn("README.md", manifest["working_tree_modified_paths"])


if __name__ == "__main__":
    unittest.main()
