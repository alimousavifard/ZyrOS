#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NV-08 Node v0 demo-gate checker tests (ADR-093)."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_node_v0 import CheckError, check_demo
from test_runtime_gate import GOOD, GOOD_BOOT1


class NodeV0DemoTests(unittest.TestCase):
    def test_two_boot_demo_passes(self):
        self.assertEqual(check_demo(GOOD_BOOT1, GOOD),
                         "0x0123456789abcdef")

    def test_identity_change_across_reboot_rejected(self):
        mutated = GOOD.replace("0x0123456789abcdef",
                               "0x0123456789abcdee")
        with self.assertRaises(CheckError):
            check_demo(GOOD_BOOT1, mutated)

    def test_missing_restart_rejected(self):
        mutated = GOOD.replace(
            "[RT-SVC-START] svc=5 name=killsvc image=9 pid=31 "
            "start=2 restart=1",
            "[RT-SVC-START] svc=5 name=killsvc image=9 pid=31 "
            "start=2 restart=0")
        with self.assertRaises(CheckError):
            check_demo(GOOD_BOOT1, mutated)

    def test_note_not_persisted_rejected(self):
        mutated = GOOD.replace("note: hello-zyros", "note: hello-zyrox")
        with self.assertRaises(CheckError):
            check_demo(GOOD_BOOT1, mutated)


if __name__ == "__main__":
    unittest.main()
