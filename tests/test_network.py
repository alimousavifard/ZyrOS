#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NW-02/NW-03/NW-04 network checker tests (ADR-095/096/097).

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

from check_network import CheckError, check_network, queue_frames
from check_runtime_gate import check_runtime, fnv1a64, msg
from test_runtime_gate import GOOD


def absent_variant(serial):
    serial = re.sub(
        r"\[RT-NET-BASE\] present=1[^\n]*",
        "[RT-NET-BASE] present=0 class=absent detail=0 "
        "dma_frames=0 buddy_free_before=64784 "
        "buddy_free_after=64784 retained=0",
        serial)
    serial = re.sub(
        r"\[RT-NET-SELFTEST\] result=ok[^\n]*",
        "[RT-NET-SELFTEST] result=absent tx=0 rx=0 "
        "arp_reply=0 drops=0",
        serial)
    serial = serial.replace(
        "[RT-NET-LINK] state=up source=config-status "
        "transitions=0 tick=0",
        "[RT-NET-LINK] state=down source=absent "
        "transitions=0 tick=0")
    serial = serial.replace("net_link_up=1", "net_link_up=0")
    serial = serial.replace(
        "status_word=0x0200000000000001 version=2 tx=1 rx=1",
        "status_word=0x0200000000000000 version=2 tx=0 rx=0")
    # PERF-05 absent class: no first-rx milestone, no
    # net wait, and the store segment absorbs the net
    # segment (400 - 100 = 300, over its 160 budget,
    # recorded only).
    serial = re.sub(
        r"\[RT-PHASE\][^\n]*",
        "[RT-PHASE] mode=validation console_tick=100 "
        "net_first_rx_tick=0 store_write_tick=400 "
        "shutdown_tick=675 console_ticks=100 net_ticks=0 "
        "store_ticks=300 shutdown_ticks=275 "
        "console_over_budget=0 net_over_budget=0 "
        "store_over_budget=1 shutdown_over_budget=1 "
        "net_present=0 net_wait_ticks=0 ticks=805 "
        "kernel_ticks=805",
        serial)
    # PERF-09 absent class: batch-RX counters stay zero
    # without a NIC.
    for field in ("net_rx_polls", "net_rx_harvested",
                  "net_rx_batches", "net_rx_held_max",
                  "net_rx_isr_reads", "net_rx_notifies",
                  "tx_reap_skips"):
        serial = re.sub(field + r"=\d+", field + "=0", serial)
    serial = serial.replace(
        "buddy_free_after=64766 buddy_delta=133",
        "buddy_free_after=64782 buddy_delta=117")
    serial = serial.replace(
        "net_present=1 net_tx=21 net_rx=27 net_drops=0 "
        "net_eperm=2 net_status=4 net_mac=2 net_dma_frames=16",
        "net_present=0 net_tx=0 net_rx=0 net_drops=0 "
        "net_eperm=2 net_status=4 net_mac=2 net_dma_frames=0")
    # NW-03/NW-04 absent class: no frame records, classed
    # 0/4 ping/udp and zero-MAC net status replies (same
    # lengths, checksums recomputed), health inventory
    # net0, and the exact absent transition totals
    # (net_blocks 0, resumes/dispatches/switches/trans_cc
    # reduced by the 26 frame waits and 20 fewer resumes).
    serial = "".join(
        line for line in serial.splitlines(True)
        if not line.startswith("[RT-NET-FRAME]"))
    payload_pairs = [
        (b"net: mac=52:54:00:12:34:56 ip=10.0.2.15 "
         b"gw=10.0.2.2 present=1 link=1\n",
         b"net: mac=00:00:00:00:00:00 ip=10.0.2.15 "
         b"gw=10.0.2.2 present=0 link=0\n"),
        (b"ping: replies=4/4 arp=ok drops=0 timeout=0\n",
         b"ping: replies=0/4 arp=no drops=0 timeout=0\n"),
        (b"udp: echoes=4/4 drops=4 timeout=0\n",
         b"udp: echoes=0/4 drops=0 timeout=0\n"),
        (msg(0xD0, 28, bytes([1])), msg(0xD0, 28, bytes([0]))),
        (msg(0xD0, 32, bytes([1])), msg(0xD0, 32, bytes([0]))),
        (bytes([0xE1, 3]) + bytes([0x52, 0x54, 0, 0x12, 0x34, 0x56]),
         bytes([0xE1, 0]) + bytes(6)),
        (msg(0xE2, 4, bytes([1, 0])), msg(0xE2, 0, bytes([0, 0]))),
        (msg(0xE3, 4, bytes([1, 4])), msg(0xE3, 0, bytes([0, 0]))),
    ]
    for present_payload, absent_payload in payload_pairs:
        serial = serial.replace(fnv1a64(present_payload),
                                fnv1a64(absent_payload))
        if present_payload.isascii():
            serial = serial.replace(present_payload.decode(),
                                    absent_payload.decode())
    health = re.search(r"health: id=[^\n]*net1", serial)
    absent_health = health.group(0)[:-1] + "0"
    serial = serial.replace(fnv1a64((health.group(0) + "\n").encode()),
                            fnv1a64((absent_health + "\n").encode()))
    serial = serial.replace(health.group(0), absent_health)
    serial = serial.replace("dev=blk,com1,lapic,net1",
                            "dev=blk,com1,lapic,net0")
    for old_total, new_total in [
            ("net_blocks=26", "net_blocks=0"),
            ("resumes=389", "resumes=318"),
            ("wait_blocks=19", "wait_blocks=20"),
            ("ipc_blocks=94", "ipc_blocks=113"),
            ("dispatches=667", "dispatches=590"),
            ("switches=1334", "switches=1180"),
            ("trans_cc=280", "trans_cc=203"),
            ("syscalls=560", "syscalls=483")]:
        assert old_total in serial, old_total
        serial = serial.replace(old_total, new_total)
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
    def test_queue_geometry_independent_of_guest_totals(self):
        for size in (8, 16, 32, 64, 128, 256, 512, 1024):
            self.assertEqual(queue_frames(size), 4 if size <= 256 else 8)
        for size in (0, 7, 255, 257, 1023, 2048):
            with self.assertRaises(CheckError):
                queue_frames(size)
        for field in ("rx_queue_size", "tx_queue_size", " queue_size"):
            # Increasing just one ring without adjusting its DMA claim must fail.
            changed = GOOD.replace(field + "=256", field + "=1024", 1)
            self.assertNotEqual(GOOD, changed)
            with self.assertRaises(CheckError):
                check_network(changed, 64899)

    def test_larger_network_rings_recompute_every_buddy_offset(self):
        for tx_size, extra in ((256, 4), (1024, 8)):
            frames = str(16 + extra)
            serial = GOOD.replace("rx_queue_size=256", "rx_queue_size=1024")
            serial = serial.replace("tx_queue_size=256", f"tx_queue_size={tx_size}")
            serial = serial.replace("dma_frames=16", "dma_frames=" + frames)
            serial = serial.replace("buddy_delta=133", f"buddy_delta={133 + extra}")
            serial = re.sub(
                r"(buddy_free_(?:before|after)=)(\d+)",
                lambda m: m.group(1) + str(int(m.group(2)) - extra)
                if int(m.group(2)) <= 64769 else m.group(0), serial)
            self.assertEqual(check_runtime(serial)["buddy_delta"], 133 + extra)

    def test_present_nic_passes(self):
        self.assertEqual(check_network(GOOD, 64899), 1)
        evidence = check_runtime(GOOD)
        self.assertEqual(evidence["net_present"], 1)
        self.assertEqual(evidence["buddy_delta"], 133)

    def test_absent_nic_demo_still_passes(self):
        absent = absent_variant(GOOD)
        self.assertEqual(check_network(absent, 64899), 0)
        evidence = check_runtime(absent)
        self.assertEqual(evidence["net_present"], 0)
        self.assertEqual(evidence["buddy_delta"], 117)

    def test_mutations_rejected(self):
        mutations = [
            ("mac=52:54:00:12:34:56", "mac=52:54:00:12:34:57"),
            ("dma_frames=16", "dma_frames=10"),
            ("buddy_free_after=64768 features=mac",
             "buddy_free_after=64775 features=mac"),
            ("arp_reply=1", "arp_reply=0"),
            ("gateway=10.0.2.2", "gateway=10.0.2.3"),
            ("rx_len=64", "rx_len=65"),
            ("status_word=0x0200000000000001",
             "status_word=0x0200000000000000"),
            ("version=2 tx=1 rx=1", "version=2 tx=2 rx=1"),
            ("net_send_eperm=1", "net_send_eperm=0"),
            ("net_tx=21", "net_tx=20"),
            ("net_dma_frames=16", "net_dma_frames=0"),
            ("buddy_delta=133", "buddy_delta=117"),
            ("net_mac=2", "net_mac=1"),
            ("[RT-NET-FRAME] pid=32 dir=rx len=74",
             "[RT-NET-FRAME] pid=32 dir=rx len=73"),
            ("ping: replies=4/4", "ping: replies=3/4"),
            ("udp: echoes=4/4 drops=4", "udp: echoes=4/4 drops=3"),
            ("udp: waiting port=7777", "udp: waiting port=7778"),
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
            ("buddy_delta=117", "buddy_delta=133"),
        ]:
            with self.subTest(old=old):
                self.assertIn(old, absent)
                with self.assertRaises(CheckError):
                    check_network(absent.replace(old, new, 1), 64899)


if __name__ == "__main__":
    unittest.main()
