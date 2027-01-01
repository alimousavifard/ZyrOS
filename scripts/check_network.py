#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NW-02/NW-03/NW-04 virtio-net device, frame pipe
and ring-3 net service replay (ADR-095/096/097).

Replays the three net records of one normal boot and
cross-checks them against the [RT-RESULT] net counters
and the exact Buddy delta:

- present: [RT-NET-BASE] with the harness-fixed MAC,
  8+8 buffers, 16, 20 or 24 retained DMA frames and an exact
  before/after Buddy audit; [RT-NET-SELFTEST] result=ok
  with exactly one ARP request TX and one ARP reply RX
  from the slirp gateway; Buddy delta includes both queues.
- absent (or modern-only): classed [RT-NET-BASE]
  present=0, no frames claimed, self-test absent, and
  the Node v0 demo still clean; no additional DMA claim.

Either way init's ABI v0.10 probes are exact: the
versioned net_status form (version 2 header, then full
64-bit tx/rx/drops selectors, plus one unknown-version
-EINVAL probe; at probe time the counters are still the
self-test's) and net_send/net_recv without GRANT_NET
refused -EPERM ([RT-NET-PROBE]). Successful net_status
queries total 4.

NW-03/NW-04 add the supervised ring-3 netsvc proof:
exactly 46 mechanism-only [RT-NET-FRAME] records when
present (per run: gratuitous ARP, ARP resolve, 4 ICMP
echoes, 4 malformed + 4 valid UDP datagrams with 4
byte-exact echoes; kill/restart repeats the sequence),
zero when absent, net_mac=2 (one per netsvc run) and
final counters tx=21 rx=27 present / tx=0 rx=0 absent.
Kernel drops stay 0: malformed UDP is classed by the
service and reported as the udp drops delta. The
service itself validates ARP/ICMP/UDP semantics; the
kernel records frame mechanism only.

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
    r"rx_buffers=8 tx_buffers=8 dma_frames=(\d+) "
    r"buddy_free_before=(\d+) buddy_free_after=(\d+) "
    r"features=mac\+status retained=1")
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
    r"version=2 tx=(\d+) rx=(\d+) drops=(\d+) "
    r"net_send_eperm=1 net_recv_eperm=1 grant=none")
RESULT_NET = re.compile(
    r"\[RT-RESULT\] terminal=clean .* buddy_delta=(\d+) .* "
    r"net_present=(\d+) net_tx=(\d+) net_rx=(\d+) "
    r"net_drops=(\d+) net_eperm=(\d+) net_status=(\d+) "
    r"net_mac=(\d+) net_dma_frames=(\d+) mode=\w+ "
    r"watchdog=\w+ node_id=")
NET_FRAME = re.compile(
    r"\[RT-NET-FRAME\] pid=(\d+) dir=(tx|rx) len=(\d+)")
HARNESS_MAC = "52:54:00:12:34:56"
STORE_GEOMETRY = re.compile(
    r"\[RT-STORE-BASE\] [^\n]*? queue_size=(\d+) dma_frames=(\d+) ")
# VFS-01: Rust init claim 17 frames (rodata 2 pages).
PRE_DEVICE_FRAMES = 64 + 16 + 5 + 17
# STO-20: mapping the q35 AHCI ABAR into the HHDM claims
# two retained page-table frames after the net claim;
# they join store DMA accounting, so the final Buddy
# delta carries them on top of the device geometry.
MMIO_TABLE_FRAMES = 2


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def queue_frames(size):
    """Independently recompute the smallest allowed Buddy block for a ring."""
    require(8 <= size <= 1024 and size & (size - 1) == 0,
            "unsupported legacy ring size")
    used = ((18 * size + 6 + 4095) // 4096) * 4096
    end = used + 6 + 8 * size
    require(end <= 8 * 4096, "ring exceeds DMA allocation")
    return 4 if end <= 4 * 4096 else 8


def _unicast(mac):
    return mac != "00:00:00:00:00:00" and int(mac[:2], 16) & 1 == 0


def check_network(serial, buddy_free_before=None):
    """Replay one boot's net records; return present (0/1).

    buddy_free_before is the [RT-BASE] Buddy free count
    before runtime construction, when the caller has it;
    the net DMA audit is then tied to the exact retained
    geometry derived from the three device queue sizes.
    """
    for prefix in ("[RT-NET-BASE]", "[RT-NET-SELFTEST]",
                   "[RT-NET-PROBE]", "[RT-NET-LINK]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    result = RESULT_NET.search(serial)
    require(result is not None, "missing [RT-RESULT] net fields")
    (buddy_delta, present, tx, rx, drops, eperm, status,
     mac_queries, dma_frames) = (int(v) for v in result.groups())
    require(eperm == 2 and status == 4 and drops == 0
            and mac_queries == 2,
            "net probe/status/drop/mac counters wrong")
    # NET-01: exactly one initial link record, state and
    # source class matching presence, no transitions in
    # a clean harness boot.
    link = ("[RT-NET-LINK] state=up source=config-status "
            "transitions=0 tick=0" if present else
            "[RT-NET-LINK] state=down source=absent "
            "transitions=0 tick=0")
    require(link in serial, "initial link record wrong")
    frames = [(int(pid), direction, int(length))
              for pid, direction, length in NET_FRAME.findall(serial)]
    probe = NET_PROBE.search(serial)
    require(probe is not None, "malformed [RT-NET-PROBE] record")
    status_word = int(probe.group(1), 16)
    probe_tx, probe_rx, probe_drops = (
        int(v) for v in probe.groups()[1:])
    # Probe ran before netsvc: counters were the kernel
    # self-test's (present tx=1 rx=1, absent tx=0 rx=0).
    require(status_word == ((2 << 56) | present)
            and probe_tx == present and probe_rx == present
            and probe_drops == 0,
            "versioned net_status probe differs from counters")
    # Order: base + self-test before first dispatch records,
    # probe during init's early script, all before RESULT.
    require(serial.index("[RT-NET-BASE]")
            < serial.index("[RT-NET-SELFTEST]")
            < serial.index("[RT-NET-PROBE]")
            < serial.index("[RT-RESULT]"),
            "net records out of order")

    stores = STORE_GEOMETRY.findall(serial)
    require(len(stores) == 1, "missing or duplicate storage geometry")
    store_size, store_frames = map(int, stores[0])
    require(store_frames == queue_frames(store_size) + 1,
            "wrong block DMA geometry")
    disk_delta = PRE_DEVICE_FRAMES + store_frames
    if present == 1:
        base = NET_BASE_PRESENT.search(serial)
        require(base is not None, "malformed present [RT-NET-BASE]")
        require(int(base.group(2), 16) != 0
                and int(base.group(2), 16) % 4 == 0,
                "net io_base invalid")
        require(base.group(3) == HARNESS_MAC,
                "net MAC is not the harness-fixed address")
        expected_frames = (8 + queue_frames(int(base.group(4)))
                           + queue_frames(int(base.group(5))))
        free_before, free_after = int(base.group(7)), int(base.group(8))
        require(free_before - free_after == int(base.group(6)) == expected_frames,
                "net DMA count differs from RX/TX geometry")
        if buddy_free_before is not None:
            require(free_before == buddy_free_before - disk_delta
                    and free_after
                    == buddy_free_before - (disk_delta + expected_frames),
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
        require(tx == 21 and rx == 27 and dma_frames == expected_frames
                and buddy_delta == (disk_delta + MMIO_TABLE_FRAMES
                                + expected_frames),
                "present-NIC result counters/delta wrong")
        # Exact netsvc frame sequence per run (pid 28,
        # then pid 32 after kill/restart; SVC-01 oksvc
        # runs once, shifting later pids by one): gratuitous
        # ARP, ARP resolve, 4 ICMP echoes, then 4 UDP
        # sessions steps of malformed rx, valid rx,
        # echo tx (all 74 B). ARP replies are the
        # bounded padded class.
        expected = []
        for pid in (28, 32):
            expected += [(pid, "tx", 60), (pid, "tx", 60),
                         (pid, "rx", None)]
            expected += [(pid, "tx", 74), (pid, "rx", 74)] * 4
            expected += [(pid, "rx", 74), (pid, "rx", 74),
                         (pid, "tx", 74)] * 4
        require(len(frames) == len(expected) == 46,
                "present-NIC frame record count wrong")
        for frame, want in zip(frames, expected):
            require(frame[0] == want[0] and frame[1] == want[1]
                    and (frame[2] == want[2] if want[2] is not None
                         else 42 <= frame[2] <= 64),
                    f"net frame sequence wrong: {frame} != {want}")
        require(serial.count("ping: replies=4/4 arp=ok drops=0 timeout=0") == 2
                and serial.count("udp: waiting port=7777 echoes=4") == 2
                and serial.count("udp: echoes=4/4 drops=4 timeout=0") == 2
                and "net: mac=" + HARNESS_MAC
                + " ip=10.0.2.15 gw=10.0.2.2 present=1 link=1" in serial
                and "kill net: status=265 restarted=1" in serial,
                "present-NIC operator net output wrong")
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
                    == buddy_free_before - disk_delta,
                    "absent net audit not at the exact offset")
        require(NET_SELFTEST_ABSENT in serial,
                "absent self-test record wrong")
        require(tx == 0 and rx == 0 and dma_frames == 0
                and buddy_delta == disk_delta + MMIO_TABLE_FRAMES,
                "absent-NIC result counters/delta wrong")
        require(frames == [],
                "absent-NIC boot carries frame records")
        require(serial.count("ping: replies=0/4 arp=no drops=0 timeout=0") == 2
                and serial.count("udp: waiting port=7777 echoes=4") == 2
                and serial.count("udp: echoes=0/4 drops=0 timeout=0") == 2
                and "net: mac=00:00:00:00:00:00"
                " ip=10.0.2.15 gw=10.0.2.2 present=0 link=0" in serial
                and "kill net: status=265 restarted=1" in serial,
                "absent-NIC operator net output wrong")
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
