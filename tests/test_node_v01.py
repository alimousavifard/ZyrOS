#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NW-04 Node v0.1 demo-gate checker tests (ADR-097)."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_node_v01 import CheckError, check_demo
from test_runtime_gate import GOOD, GOOD_BOOT1


class NodeV01DemoTests(unittest.TestCase):
    def test_two_boot_demo_passes(self):
        self.assertEqual(check_demo(GOOD_BOOT1, GOOD),
                         "0x0123456789abcdef")

    def test_udp_short_echo_rejected(self):
        mutated = GOOD.replace("udp: echoes=4/4 drops=4",
                               "udp: echoes=3/4 drops=4", 1)
        with self.assertRaises(CheckError):
            check_demo(GOOD_BOOT1, mutated)

    def test_udp_after_restart_missing_rejected(self):
        mutated = GOOD.replace("[RT-OP-CMD] seq=12 cmd=udp",
                               "[RT-OP-CMD] seq=12 cmd=udx")
        with self.assertRaises(CheckError):
            check_demo(GOOD_BOOT1, mutated)

    def test_ping_after_restart_missing_rejected(self):
        head, sep, tail = GOOD.partition("kill net: status=265")
        mutated = head + sep + tail.replace(
            "ping: replies=4/4 arp=ok drops=0",
            "ping: replies=0/4 arp=no drops=0", 1)
        with self.assertRaises(CheckError):
            check_demo(GOOD_BOOT1, mutated)

    def test_absent_nic_rejected_by_v01_gate(self):
        mutated = GOOD.replace("net_present=1 net_tx=21",
                               "net_present=0 net_tx=21")
        with self.assertRaises(CheckError):
            check_demo(GOOD_BOOT1, mutated)


if __name__ == "__main__":
    unittest.main()
