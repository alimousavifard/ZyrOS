#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""FAB-02 two-node proof: two real QEMU nodes.

Node A listens on a QEMU socket netdev (TCP,
length-prefixed raw Ethernet), node B connects.
Both provision the same script-only key
(`fabric key <hex>`, SEC-01 ADR-132) and open the
operator `fabric` window; each broadcasts an
authenticated Hello and learns the peer only after
the challenge-response proof. Both
operator lines must report peer=1 with at least one
accepted frame, and both nodes shut down clean.
"""
import os
from pathlib import Path
import select
import socket
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_runtime_gate import check_operational

def free_port():
    """REL-04: ephemeral port, no fixed-port collisions."""
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def node_args(build, tmp, name, mac, netdev):
    disk = Path(tmp) / f"{name}.img"
    with disk.open("wb") as stream:
        stream.truncate(16 * 1024 * 1024)
    return [
        "qemu-system-x86_64", "-machine", "q35", "-smp", "1", "-m", "256M",
        "-cdrom", str(build / "zyros.iso"), "-boot", "d", "-display", "none",
        "-monitor", "none", "-serial", "stdio", "-no-reboot",
        "-netdev", netdev,
        "-device", f"virtio-net-pci,netdev=fabnet,disable-modern=on,mac={mac}",
        "-debugcon", f"file:{tmp}/{name}-debug",
        "-global", "isa-debugcon.iobase=0xe9",
        "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
        "-drive", f"file={disk},format=raw,if=none,id=store,cache=writethrough",
        "-device", "virtio-blk-pci,drive=store,disable-modern=on",
    ]


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    problems = []
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        guests = []
        outputs = [bytearray(), bytearray()]
        stage = [0, 0]
        port = free_port()
        specs = [
            ("node-a", "52:54:00:12:34:56",
             f"socket,id=fabnet,listen=127.0.0.1:{port}"),
            ("node-b", "52:54:00:12:34:57",
             f"socket,id=fabnet,connect=127.0.0.1:{port}"),
        ]
        # REL-04: start listener, wait until its socket
        # accepts (readiness, deadline-bounded) instead of
        # a fixed sleep, then start the connecting node.
        # Listening state is read from /proc/net/tcp: a
        # probe connection would consume QEMU's single
        # accept and starve the real peer.
        guests.append(subprocess.Popen(
            node_args(build, tmp, *specs[0][0:1], specs[0][1], specs[0][2]),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE))
        ready_deadline = time.monotonic() + 30
        while time.monotonic() < ready_deadline:
            if guests[0].poll() is not None:
                break
            try:
                table = Path("/proc/net/tcp").read_text()
            except OSError:
                table = ""
            if any(line.split()[1].endswith(f":{port:04X}")
                   and line.split()[3] == "0A"
                   for line in table.splitlines()[1:] if len(line.split()) > 3):
                break
            time.sleep(0.05)
        guests.append(subprocess.Popen(
            node_args(build, tmp, specs[1][0], specs[1][1], specs[1][2]),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE))
        deadline = time.monotonic() + 90
        try:
            while time.monotonic() < deadline:
                fds = [g.stdout.fileno() for g in guests
                       if g.poll() is None]
                if not fds:
                    break
                ready, _, _ = select.select(fds, [], [], 0.2)
                for index, guest in enumerate(guests):
                    if guest.stdout.fileno() in ready:
                        chunk = os.read(guest.stdout.fileno(), 65536)
                        if chunk:
                            outputs[index].extend(chunk)
                    if stage[index] == 0 and \
                            b"[RT-SVC-START] svc=4 " in outputs[index]:
                        guest.stdin.write(
                            b"fabric key " +
                            bytes(range(1, 33)).hex().encode() + b"\r")
                        guest.stdin.flush()
                        stage[index] = 3
                    elif stage[index] == 3 and \
                            b"fabric: key provisioned" in outputs[index]:
                        guest.stdin.write(b"fabric\r")
                        guest.stdin.flush()
                        stage[index] = 1
                    elif stage[index] == 1 and \
                            b"fabric: accepted=" in outputs[index]:
                        guest.stdin.write(b"shutdown\r")
                        guest.stdin.flush()
                        stage[index] = 2
                if all(g.poll() is not None for g in guests):
                    break
        finally:
            for guest in guests:
                if guest.poll() is None:
                    guest.kill()
        for index, guest in enumerate(guests):
            code = guest.wait()
            text = bytes(outputs[index]).decode("utf-8", errors="replace")
            (build / f"fabric-node-{index}.log").write_bytes(outputs[index])
            label = specs[index][0]
            if code != 33:
                problems.append(f"{label}: exit code {code} != 33")
            for marker in ("terminal=clean", "power_shutdown=1", "peer=1"):
                if marker not in text:
                    problems.append(f"{label}: missing {marker}")
            accepted = None
            for line in text.splitlines():
                if line.startswith("fabric: accepted="):
                    accepted = int(line.split("accepted=")[1].split()[0])
            if not accepted:
                problems.append(f"{label}: accepted={accepted}")
            try:
                check_operational(text, "production", "shutdown")
            except Exception as error:  # noqa: BLE001
                problems.append(f"{label}: check_operational: {error}")
    if problems:
        print("SEC-01 two-node proof FAILED:")
        for problem in problems:
            print(f" - {problem}")
        return 1
    print("SEC-01 two-node proof passed: both nodes "
          "provisioned, proved the session challenge and "
          "accepted authenticated frames")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
