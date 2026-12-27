#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Node v0 end-to-end demo gate (NV-08, ADR-093).

Replays the two-boot demo over the normal-profile logs the
existing harness already produces (boot 1 on a fresh disk,
boot 2 on the same disk): boot identity/health -> status ->
spawn compute exit status -> kill a supervised service and
watch the supervisor restart it -> write note -> reboot ->
read the same note with the same node identity and
boot_count incremented -> shutdown terminal=clean.

Wired into CI through check_runtime_gate.py's existing
replay step (no workflow change); also runnable standalone
against a build directory holding qemu-normal-boot1.log
and qemu-normal-serial.log.
"""

import argparse
from pathlib import Path
import re
import sys

NODE_ID = re.compile(
    r"\[RT-NODE-ID\] id=(0x[0-9a-f]{16}) boot_count=(\d+) "
    r"generated=([01]) persisted=1")
HEALTH = re.compile(
    r"\[RT-HEALTH\] id=(0x[0-9a-f]{16}) boot_count=(\d+) "
    r"uptime_ticks=(\d+) sampled_tick=(\d+) age_ticks=0 "
    r"svc=failed/2,running/0,stopped/0,running/0,idle/0 cpu=1 "
    r"ram_frames=(\d+) dev=blk,com1,lapic,net([01])")
RESULT_NODE = re.compile(
    r"\[RT-RESULT\] terminal=clean .* node_health=1 "
    r"net_present=[01] net_tx=\d+ net_rx=\d+ net_drops=0 "
    r"net_eperm=2 net_status=4 net_mac=2 net_dma_frames=\d+ "
    r"mode=validation watchdog=bounded "
    r"node_id=(0x[0-9a-f]{16}) init_root=")


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def pos(serial, needle, label):
    index = serial.find(needle)
    require(index >= 0, f"demo step missing: {label} ({needle!r})")
    return index


def check_boot(serial, boot_count, generated, first_read):
    """Replay one demo boot; return the node identity."""
    node = NODE_ID.search(serial)
    health = HEALTH.search(serial)
    result = RESULT_NODE.search(serial)
    require(node is not None, "missing [RT-NODE-ID] record")
    require(health is not None, "missing/malformed [RT-HEALTH] record")
    require(result is not None, "missing clean [RT-RESULT] node fields")
    node_id = node.group(1)
    require(int(node_id, 16) != 0, "node identity is zero")
    require(int(node.group(2)) == boot_count
            and int(node.group(3)) == generated,
            "node identity boot/generated mismatch")
    require(health.group(1) == node_id == result.group(1),
            "health/result identity differs from boot identity")
    require(int(health.group(2)) == boot_count,
            "health boot_count mismatch")
    require(health.group(3) == health.group(4)
            and int(health.group(3)) > 0,
            "health uptime/sampled tick not fresh")
    require(int(health.group(5)) > 0, "health inventory ram_frames empty")
    net_present = health.group(6)
    # Identity on the console at boot, health line through
    # the console service for the `health` command.
    require(f"node: id={node_id} boot_count={boot_count}" in serial,
            "boot console identity line missing")
    health_line = (
        f"health: id={node_id[2:]} boot={boot_count:04d} "
        f"up={int(health.group(3)):06d} "
        "svc=fail/2,run/0,stop/0,run/0,idle/0 cpu=1 "
        f"ram={int(health.group(5)):06d} "
        f"dev=blk,com1,lapic,net{net_present}")
    require(health_line in serial, "console health line mismatch")

    require("rust-ok\n" in serial
            and "[RT-ELF-REJECT] image=12 class=quota errno=12 "
            "frames=0" in serial,
            "AD-07 hello/quota proof missing from demo boot")
    steps = [
        (node.start(), "boot identity"),
        (pos(serial, "[RT-ELF-LOAD] pid=22 image=11",
             "hello workload"), "hello workload"),
        (pos(serial, "[RT-REAP] pid=22 parent=1 status=43",
             "hello exit"), "hello exit status"),
        (pos(serial, "[RT-OP-CMD] seq=3 cmd=health", "health cmd"),
         "health command"),
        (health.start(), "health record"),
        (pos(serial, "[RT-OP-CMD] seq=4 cmd=status", "status cmd"),
         "status"),
        (pos(serial, "status: fault=failed/2/killed "
                     "ok=running/0/none once=stopped/0/nonzero-exit "
                     "net=running/0/none kill=idle/0/none",
                     "status reply"),
         "status reply"),
        (pos(serial, "[RT-OP-CMD] seq=5 cmd=spawn", "spawn cmd"),
         "spawn"),
        (pos(serial, "[RT-ELF-LOAD] pid=29", "spawn workload"),
         "spawn workload"),
        (pos(serial, "[RT-REAP] pid=29 parent=1 status=42",
             "spawn exit"), "spawn exit status"),
        (pos(serial, "spawn: exit=42", "spawn reply"), "spawn reply"),
        (pos(serial, "[RT-OP-CMD] seq=6 cmd=kill", "kill cmd"),
         "kill"),
        (pos(serial, "[RT-SVC-START] svc=5 name=killsvc", "killsvc start"),
         "killsvc start"),
        (pos(serial, "[RT-KILL] pid=30", "kill killsvc"), "kill killsvc"),
        (pos(serial, "[RT-SVC-EXIT] svc=5 name=killsvc pid=30 "
                     "status=265 class=failure action=restart",
             "killsvc restart decision"), "restart decision"),
        (pos(serial, "[RT-SVC-START] svc=5 name=killsvc image=9 "
                     "pid=31 start=2 restart=1", "killsvc restarted"),
         "supervisor restart"),
        (pos(serial, "[RT-KILL] pid=31", "kill restarted"), "kill restarted"),
        (pos(serial, "[RT-SVC-FAILED] svc=5 name=killsvc starts=2 "
                     "restarts=1 class=budget-exhausted node=up",
             "killsvc failed node up"), "node stays up"),
        (pos(serial, "kill: status=265 restarted=1", "kill reply"),
         "kill reply"),
        (pos(serial, "[RT-OP-CMD] seq=7 cmd=net-status",
             "net status cmd"), "net status command"),
        (pos(serial, "[RT-OP-CMD] seq=8 cmd=ping", "ping cmd"),
         "ping command"),
        (pos(serial, "[RT-OP-CMD] seq=9 cmd=udp", "udp cmd"),
         "udp command"),
        (pos(serial, "[RT-OP-CMD] seq=10 cmd=kill-net",
             "kill net cmd"), "kill net command"),
        (pos(serial, "kill net: status=265 restarted=1",
             "kill net reply"), "kill net reply"),
        (pos(serial, "[RT-OP-CMD] seq=11 cmd=ping", "ping again"),
         "ping after restart"),
        (pos(serial, "[RT-OP-CMD] seq=12 cmd=udp", "udp again"),
         "udp after restart"),
        (pos(serial, first_read, "first note read"), "first note read"),
        (pos(serial, "[RT-STORE-WRITE]", "write note"), "write note"),
        (serial.rfind("note: hello-zyros"), "read note after write"),
        (pos(serial, "[RT-OP-CMD] seq=16 cmd=shutdown", "shutdown cmd"),
         "shutdown"),
        (pos(serial, "[RT-POWER] request=shutdown", "power"), "power"),
        (result.start(), "terminal clean"),
    ]
    positions = [index for index, _label in steps]
    inverted = [(steps[i][1], steps[i + 1][1])
                for i in range(len(steps) - 1)
                if positions[i] > positions[i + 1]]
    require(positions == sorted(positions),
            "demo steps out of order: "
            + "; ".join(f"{later} before {earlier}"
                        for earlier, later in inverted))
    require("terminal=watchdog" not in serial
            and "[RT-FAIL]" not in serial,
            "demo boot carries a failure terminal")
    return node_id


def check_demo(boot1, boot2):
    id1 = check_boot(boot1, boot_count=1, generated=1,
                     first_read="note: empty")
    id2 = check_boot(boot2, boot_count=2, generated=0,
                     first_read="note: hello-zyros")
    require(id1 == id2,
            f"node identity changed across reboot: {id1} -> {id2}")
    return id1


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
        print(f"node-v0 demo check failed: {error}", file=sys.stderr)
        return 1
    print(f"node-v0 demo OK: id={node_id} boot1 health/status/spawn/"
          "kill-restart/write -> boot2 same id, boot_count=2, "
          "note persisted, terminal=clean")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
