#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Node v0.1 end-to-end demo gate (NW-04, ADR-097).

Replays the two-boot demo over the normal-profile logs
the existing harness already produces and requires the
networking proof on top of the Node v0 gate: with the
harness NIC present, each boot runs identity/health ->
status -> spawn -> kill/restart -> net status ->
ping 4/4 -> udp 4/4 (4 malformed datagrams classed as
drops) -> kill net -> supervised restart -> ping 4/4
again -> udp 4/4 again -> note persistence across the
reboot -> clean shutdown. The absent-NIC class remains
the Node v0 regression gate, not this gate.

Wired into CI through check_runtime_gate.py's existing
replay step (no workflow change); also runnable
standalone against a build directory holding
qemu-normal-boot1.log and qemu-normal-serial.log.
"""

import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).parent))
import check_network
import check_node_v0


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def _ordered(serial, needles, label):
    positions = []
    start = 0
    for needle in needles:
        index = serial.find(needle, start)
        require(index >= 0,
                f"node-v0.1 step missing: {label} ({needle!r})")
        positions.append(index)
        start = index + len(needle)
    return positions


def check_boot(serial):
    """Replay one boot's networking demo sequence."""
    try:
        present = check_network.check_network(serial)
    except check_network.CheckError as error:
        raise CheckError(f"network replay: {error}")
    require(present == 1,
            "node-v0.1 gate requires the harness NIC present")
    _ordered(serial, [
        "[RT-OP-CMD] seq=7 cmd=net-status",
        "net: mac=52:54:00:12:34:56 ip=10.0.2.15 "
        "gw=10.0.2.2 present=1 link=1",
        "[RT-OP-CMD] seq=8 cmd=ping",
        "ping: replies=4/4 arp=ok drops=0 timeout=0",
        "[RT-OP-CMD] seq=9 cmd=udp",
        "udp: waiting port=7777 echoes=4",
        "udp: echoes=4/4 drops=4 timeout=0",
        "[RT-OP-CMD] seq=10 cmd=kill-net",
        "kill net: status=265 restarted=1",
        "[RT-OP-CMD] seq=11 cmd=ping",
        "ping: replies=4/4 arp=ok drops=0 timeout=0",
        "[RT-OP-CMD] seq=12 cmd=udp",
        "udp: waiting port=7777 echoes=4",
        "udp: echoes=4/4 drops=4 timeout=0",
        "[RT-OP-CMD] seq=16 cmd=shutdown",
        "[RT-POWER] request=shutdown",
        "[RT-RESULT] terminal=clean",
    ], "net status/ping/udp/kill-restart/ping/udp")
    require(serial.count("[RT-NET-FRAME]") == 46,
            "node-v0.1 frame record count wrong")
    require("net_present=1 net_tx=21 net_rx=27 net_drops=0 "
            "net_eperm=2 net_status=4 net_mac=2" in serial,
            "node-v0.1 result net counters wrong")


def check_demo(boot1, boot2):
    try:
        node_id = check_node_v0.check_demo(boot1, boot2)
    except check_node_v0.CheckError as error:
        raise CheckError(f"node-v0 base: {error}")
    check_boot(boot1)
    check_boot(boot2)
    return node_id


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    args = parser.parse_args()
    directory = Path(args.replay_dir)
    try:
        boot1 = (directory / "qemu-normal-boot1.log").read_text(
            encoding="utf-8", errors="replace")
        boot2 = (directory / "qemu-normal-serial.log").read_text(
            encoding="utf-8", errors="replace")
        node_id = check_demo(boot1, boot2)
    except (CheckError, OSError) as error:
        print(f"node-v0.1 demo check failed: {error}",
              file=sys.stderr)
        return 1
    print(f"node-v0.1 demo OK: id={node_id} net status -> "
          "ping 4/4 -> udp 4/4 drops=4 -> kill/restart -> "
          "ping 4/4 -> udp 4/4, both boots, terminal=clean")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
