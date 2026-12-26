#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NW-02 network checker tests (ADR-095).

GOOD is the present-NIC runtime fixture; the absent
variant rewrites exactly the net records, result net
counters, Buddy delta and spawn/reap Buddy baselines,
proving the Node v0 demo record set still replays clean
with no NIC.
"""

import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_network import CheckError, check_network
from check_runtime_gate import check_runtime
from test_runtime_gate import GOOD


def absent_variant(serial):
    serial = re.sub(
        r"\[RT-NET-BASE\] present=1[^\n]*",
        "[RT-NET-BASE] present=0 class=absent detail=0 "
        "dma_frames=0 buddy_free_before=64799 "
        "buddy_free_after=64799 retained=0",
        serial)
    serial = re.sub(
        r"\[RT-NET-SELFTEST\] result=ok[^\n]*",
        "[RT-NET-SELFTEST] result=absent tx=0 rx=0 "
        "arp_reply=0 drops=0",
        serial)
    serial = serial.replace(
        "status_word=0x0000000000010101",
        "status_word=0x0000000000000000")
    serial = serial.replace(
        "buddy_free_after=64783 buddy_delta=116",
        "buddy_free_after=64799 buddy_delta=100")
    serial = serial.replace(
        "net_present=1 net_tx=1 net_rx=1 net_drops=0 "
        "net_eperm=2 net_status=1 net_dma_frames=16",
        "net_present=0 net_tx=0 net_rx=0 net_drops=0 "
        "net_eperm=2 net_status=1 net_dma_frames=0")
    lines = []
    for line in serial.splitlines(True):
        if line.startswith("[RT-SPAWN]") or line.startswith("[RT-REAP]"):
            line = re.sub(
                r"(buddy_free_(?:before|after)=)(\d+)",
                lambda m: m.group(1) + str(int(m.group(2)) + 16),
                line)
        lines.append(line)
    return "".join(lines)


class NetworkCheckerTests(unittest.TestCase):
    def test_present_nic_passes(self):
        self.assertEqual(check_network(GOOD, 64899), 1)
        evidence = check_runtime(GOOD)
        self.assertEqual(evidence["net_present"], 1)
        self.assertEqual(evidence["buddy_delta"], 116)

    def test_absent_nic_demo_still_passes(self):
        absent = absent_variant(GOOD)
        self.assertEqual(check_network(absent, 64899), 0)
        evidence = check_runtime(absent)
        self.assertEqual(evidence["net_present"], 0)
        self.assertEqual(evidence["buddy_delta"], 100)

    def test_mutations_rejected(self):
        mutations = [
            ("mac=52:54:00:12:34:56", "mac=52:54:00:12:34:57"),
            ("dma_frames=16", "dma_frames=10"),
            ("buddy_free_after=64783 features=mac",
             "buddy_free_after=64789 features=mac"),
            ("arp_reply=1", "arp_reply=0"),
            ("gateway=10.0.2.2", "gateway=10.0.2.3"),
            ("rx_len=64", "rx_len=65"),
            ("status_word=0x0000000000010101",
             "status_word=0x0000000000010100"),
            ("net_send_eperm=1", "net_send_eperm=0"),
            ("net_tx=1", "net_tx=2"),
            ("net_dma_frames=16", "net_dma_frames=0"),
            ("buddy_delta=116", "buddy_delta=110"),
        ]
        for old, new in mutations:
            with self.subTest(old=old):
                self.assertIn(old, GOOD)
                with self.assertRaises(CheckError):
                    check_network(GOOD.replace(old, new, 1), 64899)

    def test_absent_mutations_rejected(self):
        absent = absent_variant(GOOD)
        for old, new in [
            ("class=absent detail=0", "class=absent detail=4161"),
            ("result=absent tx=0", "result=absent tx=1"),
            ("buddy_delta=100", "buddy_delta=116"),
        ]:
            with self.subTest(old=old):
                self.assertIn(old, absent)
                with self.assertRaises(CheckError):
                    check_network(absent.replace(old, new, 1), 64899)


if __name__ == "__main__":
    unittest.main()
