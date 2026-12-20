# SPDX-License-Identifier: MIT OR Apache-2.0
"""Keep the batch compiler and the ISO/boot matrix in sync."""

import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import build_qemu_profiles as batch


class ProfileBuildTests(unittest.TestCase):
    def test_each_profile_has_one_consumer(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        cargo = (ROOT / "Cargo.toml").read_text()
        profiles = set(batch.PROFILES)
        self.assertEqual(len(profiles), len(batch.PROFILES))
        self.assertCountEqual(re.findall(r"build/qemu-kernels/([a-z0-9-]+)", workflow), profiles)
        self.assertCountEqual(re.findall(r"QEMU_TEST_LOG_PREFIX: qemu-([a-z0-9-]+)", workflow),
                              (profiles - {"apic-publication"}) | {"normal", "exception"})
        self.assertLess(workflow.index("Inventory QEMU-only Buddy validation workspaces"),
                        workflow.index("scripts/build_qemu_profiles.py"))
        self.assertLess(workflow.index("scripts/build_qemu_profiles.py"),
                        workflow.index("build/qemu-kernels/"))
        for profile in profiles:
            self.assertIn(f"qemu-{profile}-test =", cargo)

    def test_private_targets_and_maps(self):
        lanes = [batch.lane_env(i) for i in range(2)]
        self.assertNotEqual(lanes[0]["CARGO_TARGET_DIR"], lanes[1]["CARGO_TARGET_DIR"])
        for env in lanes:
            path = env["CARGO_TARGET_DIR"]
            flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
            self.assertIn(f"link-arg=--Map={path}/{batch.RELEASE}/zyros-kernel.map", flags)
            self.assertIn("link-arg=-Tlinker.ld", flags)
            self.assertIn("no-redzone=yes", flags)

    def test_parallel_failure_rejects_stale_outputs(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(batch, "OUTPUT", Path(temp)), \
                patch.object(batch, "PROFILES", ("left", "right")), \
                patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}):
            stale = Path(temp) / "right"
            stale.write_bytes(b"stale")

            def compiler(lane, profiles):
                if lane == 1:
                    raise subprocess.CalledProcessError(1, "cargo")

            with patch.object(batch, "build_lane", side_effect=compiler), \
                    self.assertRaises(subprocess.CalledProcessError):
                batch.build(2)
            self.assertFalse(stale.exists())
