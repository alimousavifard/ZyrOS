#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NW-04 deterministic UDP echo host peer (ADR-097).

The guest net service echoes exact datagrams addressed
to UDP port 7777 while the operator `udp` command
waits. QEMU user-net forwards loopback UDP
127.0.0.1:17777 to guest port 7777
(`hostfwd=udp:127.0.0.1:17777-:7777`), so this peer
only ever talks to the local QEMU process: no external
network is involved.

Synchronization is count-based, never sleep-based
proof: the peer waits until the guest serial log
carries the next `udp: waiting port=7777 echoes=4`
ready line (init writes it before requesting the echo
wait), then for each sequence 1..4 sends one malformed
datagram (corrupted magic, a classed drop in the
guest) followed by the exact valid datagram, and
requires the echo payload back byte-exact before
sending the next sequence. The guest's 512-tick
net_recv deadline bounds its wait; this peer's
timeouts only turn a hang into a harness failure.

Payload (32 bytes): `ZYROS-UDP-ECHO-` + sequence
digit + pattern bytes 16..31. The malformed twin
replaces the final magic byte with `!`.
"""

import argparse
from pathlib import Path
import socket
import sys
import time

READY_MARKER = "udp: waiting port=7777 echoes=4"
MAGIC = b"ZYROS-UDP-ECHO-"


def payload(seq, malformed=False):
    magic = MAGIC[:-1] + b"!" if malformed else MAGIC
    return magic + str(seq).encode() + bytes(range(16, 32))


def wait_ready(serial_log, session, deadline):
    """Wait for the session-th ready line in the log."""
    while time.monotonic() < deadline:
        try:
            text = Path(serial_log).read_text(
                encoding="utf-8", errors="replace")
        except OSError:
            text = ""
        if text.count(READY_MARKER) >= session:
            return True
        time.sleep(0.002)
    return False


def run_session(sock, port, session, deadline, burst=False):
    if burst:
        # NET-01 (ADR-112) multi-frame burst: all eight
        # datagrams back-to-back, then the four echoes
        # in sequence order. The kernel RX ring queues
        # the burst; netsvc drains it in FIFO order.
        for seq in range(1, 5):
            sock.send(payload(seq, malformed=True))
            sock.send(payload(seq))
    for seq in range(1, 5):
        if not burst:
            sock.send(payload(seq, malformed=True))
            sock.send(payload(seq))
        sock.settimeout(max(0.1, deadline - time.monotonic()))
        try:
            data, addr = sock.recvfrom(2048)
        except (TimeoutError, socket.timeout):
            print(f"[UDP-PEER] session={session} seq={seq} "
                  "echo timeout", file=sys.stderr)
            return False
        if data != payload(seq) or addr[1] != port:
            print(f"[UDP-PEER] session={session} seq={seq} "
                  f"echo mismatch data={data!r} addr={addr}",
                  file=sys.stderr)
            return False
    print(f"[UDP-PEER] session={session} echoes=4/4 "
          "malformed=4 byte_exact=1", flush=True)
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial-log", required=True)
    parser.add_argument("--port", type=int, default=17777)
    parser.add_argument("--sessions", type=int, default=2)
    parser.add_argument("--timeout", type=float, default=25.0)
    parser.add_argument("--burst", action="store_true",
                        help="send all datagrams back-to-back (NET-01)")
    args = parser.parse_args()
    deadline = time.monotonic() + args.timeout
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        # Connected UDP: replies can only come from the
        # QEMU hostfwd endpoint.
        sock.connect(("127.0.0.1", args.port))
        for session in range(1, args.sessions + 1):
            if not wait_ready(args.serial_log, session, deadline):
                print(f"[UDP-PEER] session={session} ready "
                      "line timeout", file=sys.stderr)
                return 1
            if not run_session(sock, args.port, session,
                               deadline, burst=args.burst):
                return 1
    print(f"[UDP-PEER] sessions={args.sessions} "
          "echoes=4/4 byte_exact=1")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
