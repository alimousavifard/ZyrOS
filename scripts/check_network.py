#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NW-02 virtio-net device + frame-pipe replay (ADR-095).

Replays the three net records of one normal boot and
cross-checks them against the [RT-RESULT] net counters
and the exact Buddy delta:

- present: [RT-NET-BASE] with the harness-fixed MAC,
  8+8 buffers, 16 retained DMA frames and an exact
  before/after Buddy audit; [RT-NET-SELFTEST] result=ok
  with exactly one ARP request TX and one ARP reply RX
  from the slirp gateway; Buddy delta 116.
- absent (or modern-only): classed [RT-NET-BASE]
  present=0, no frames claimed, self-test absent, and
  the Node v0 demo still clean; Buddy delta 100.

Either way init's ABI v0.8 probes are exact: one
net_status query packing present|tx<<8|rx<<16|drops<<24
and net_send/net_recv without GRANT_NET refused -EPERM
([RT-NET-PROBE]).

Wired into CI through check_runtime_gate.py's existing
replay step (no workflow change); also runnable
standalone against a serial log file.
"""

import argparse
from pathlib import Path
import re
import sys

MAC = r"([0-9a-f]{2}(?::[0-9a-f]{2}){5})"
NET_BASE_PRESENT = re.compile(
    r"\[RT-NET-BASE\] present=1 pci_device=(\d+) "
    r"io_base=(0x[0-9a-f]{16}) mac=" + MAC + r" "
    r"rx_queue_size=(\d+) tx_queue_size=(\d+) "
    r"rx_buffers=8 tx_buffers=8 dma_frames=16 "
    r"buddy_free_before=(\d+) buddy_free_after=(\d+) "
    r"features=mac retained=1")
NET_BASE_ABSENT = re.compile(
    r"\[RT-NET-BASE\] present=0 class=(absent|modern-only) "
    r"detail=(\d+) dma_frames=0 "
    r"buddy_free_before=(\d+) buddy_free_after=(\d+) retained=0")
NET_SELFTEST_OK = re.compile(
    r"\[RT-NET-SELFTEST\] result=ok tx=1 rx=1 arp_reply=1 "
    r"gateway=10\.0\.2\.2 gateway_mac=" + MAC + r" "
    r"tx_len=60 rx_len=(\d+) drops=0")
NET_SELFTEST_ABSENT = (
    "[RT-NET-SELFTEST] result=absent tx=0 rx=0 arp_reply=0 drops=0")
NET_PROBE = re.compile(
    r"\[RT-NET-PROBE\] status_word=(0x[0-9a-f]{16}) "
    r"net_send_eperm=1 net_recv_eperm=1 grant=none")
RESULT_NET = re.compile(
    r"\[RT-RESULT\] terminal=clean .* buddy_delta=(\d+) .* "
    r"net_present=(\d+) net_tx=(\d+) net_rx=(\d+) "
    r"net_drops=(\d+) net_eperm=(\d+) net_status=(\d+) "
    r"net_dma_frames=(\d+) node_id=")
HARNESS_MAC = "52:54:00:12:34:56"
DMA_FRAMES = 16
BUDDY_DELTA_PRESENT = 116
BUDDY_DELTA_ABSENT = 100


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def _unicast(mac):
    return mac != "00:00:00:00:00:00" and int(mac[:2], 16) & 1 == 0


def check_network(serial, buddy_free_before=None):
    """Replay one boot's net records; return present (0/1).

    buddy_free_before is the [RT-BASE] Buddy free count
    before runtime construction, when the caller has it;
    the net DMA audit is then tied to the exact retained
    geometry (store claim ends at -100, net at -116).
    """
    for prefix in ("[RT-NET-BASE]", "[RT-NET-SELFTEST]",
                   "[RT-NET-PROBE]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    result = RESULT_NET.search(serial)
    require(result is not None, "missing [RT-RESULT] net fields")
    (buddy_delta, present, tx, rx, drops, eperm, status,
     dma_frames) = (int(v) for v in result.groups())
    require(eperm == 2 and status == 1 and drops == 0,
            "net probe/status/drop counters wrong")
    probe = NET_PROBE.search(serial)
    require(probe is not None, "malformed [RT-NET-PROBE] record")
    status_word = int(probe.group(1), 16)
    expected_word = present | (tx << 8) | (rx << 16) | (drops << 24)
    require(status_word == expected_word,
            "net_status word differs from result counters")
    # Order: base + self-test before first dispatch records,
    # probe during init's early script, all before RESULT.
    require(serial.index("[RT-NET-BASE]")
            < serial.index("[RT-NET-SELFTEST]")
            < serial.index("[RT-NET-PROBE]")
            < serial.index("[RT-RESULT]"),
            "net records out of order")

    if present == 1:
        base = NET_BASE_PRESENT.search(serial)
        require(base is not None, "malformed present [RT-NET-BASE]")
        require(int(base.group(2), 16) != 0
                and int(base.group(2), 16) % 4 == 0,
                "net io_base invalid")
        require(base.group(3) == HARNESS_MAC,
                "net MAC is not the harness-fixed address")
        require(int(base.group(4)) in (8, 16, 32, 64, 128, 256)
                and int(base.group(5)) in (8, 16, 32, 64, 128, 256),
                "net queue sizes implausible")
        free_before, free_after = int(base.group(6)), int(base.group(7))
        require(free_before - free_after == DMA_FRAMES,
                "net DMA Buddy audit is not exactly 16 frames")
        if buddy_free_before is not None:
            require(free_before == buddy_free_before - BUDDY_DELTA_ABSENT
                    and free_after
                    == buddy_free_before - BUDDY_DELTA_PRESENT,
                    "net DMA claim not at the exact retained offset")
        selftest = NET_SELFTEST_OK.search(serial)
        require(selftest is not None,
                "malformed ok [RT-NET-SELFTEST] record")
        require(_unicast(selftest.group(1)),
                "gateway MAC is not unicast")
        # ARP reply is 42 B; Ethernet padding to 60 and
        # QEMU's 64-byte presentation both occur across
        # versions, so the exact class is bounded, not pinned.
        require(42 <= int(selftest.group(2)) <= 64,
                "ARP reply length outside the padded class")
        require(tx == 1 and rx == 1 and dma_frames == DMA_FRAMES
                and buddy_delta == BUDDY_DELTA_PRESENT,
                "present-NIC result counters/delta wrong")
    elif present == 0:
        base = NET_BASE_ABSENT.search(serial)
        require(base is not None, "malformed absent [RT-NET-BASE]")
        detail = int(base.group(2))
        require((base.group(1) == "absent") == (detail == 0)
                and detail in (0, 0x1041),
                "absent net class/detail mismatch")
        require(base.group(3) == base.group(4),
                "absent NIC claimed Buddy frames")
        if buddy_free_before is not None:
            require(int(base.group(3))
                    == buddy_free_before - BUDDY_DELTA_ABSENT,
                    "absent net audit not at the exact offset")
        require(NET_SELFTEST_ABSENT in serial,
                "absent self-test record wrong")
        require(tx == 0 and rx == 0 and dma_frames == 0
                and buddy_delta == BUDDY_DELTA_ABSENT,
                "absent-NIC result counters/delta wrong")
    else:
        require(False, "net_present is not boolean")
    return present


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("serial_log")
    args = parser.parse_args()
    serial = Path(args.serial_log).read_text(
        encoding="utf-8", errors="replace")
    try:
        present = check_network(serial)
    except CheckError as error:
        print(f"network check failed: {error}", file=sys.stderr)
        return 1
    print(f"network replay OK: present={present}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
