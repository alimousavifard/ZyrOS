#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NET-02 guest proof: bounded TCP on the real node.

Operational QEMU node on a QEMU socket netdev (raw
Ethernet, length-prefixed, like the fabric proof).
This host peer plays both TCP roles against the
ring-3 netsvc:

1. server window (`tcp`, port 7779): SYN, withhold
   the handshake ACK to force a SYN-ACK retransmit,
   then 64 bytes echoed exact and a clean FIN close;
   the operator line must report result=0 bytes=0064
   with rtx>=1.
2. client exchange (`tcp 10.0.2.100:40001`): answer
   ARP, accept the SYN, echo the fixed 32-byte
   pattern, close; line mode=client result=0
   bytes=0032.
3. server window with no peer: the bounded deadline
   expires, line result=1 timeout=1.

Shutdown stays clean (terminal=clean, exit 33).
"""
import os
from pathlib import Path
import re
import select
import socket
import struct
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_runtime_gate import check_operational

GUEST_MAC = bytes.fromhex("525400123456")
PEER_MAC = bytes.fromhex("525400aabbcc")
PEER_IP = bytes([10, 0, 2, 100])
GUEST_IP = bytes([10, 0, 2, 15])
FIN, SYN, RST, PSH, ACK = 0x01, 0x02, 0x04, 0x08, 0x10
CLIENT_PATTERN = b"ZYROS-TCP-ECHO-0123456789abcdef!"
SERVER_DATA = bytes(range(64))


def checksum(data):
    if len(data) % 2:
        data += b"\0"
    total = sum(struct.unpack(">%dH" % (len(data) // 2), data))
    while total >> 16:
        total = (total & 0xFFFF) + (total >> 16)
    return (~total) & 0xFFFF


def eth_tcp(src_ip, dst_ip, src_port, dst_port, seq, ack, flags,
            payload=b""):
    header_len = 24 if flags & SYN else 20
    segment = struct.pack(">HHIIBBHHH", src_port, dst_port, seq, ack,
                          (header_len // 4) << 4, flags, 1024, 0, 0)
    if flags & SYN:
        segment += struct.pack(">BBH", 2, 4, 512)
    segment += payload
    pseudo = src_ip + dst_ip + struct.pack(">BBH", 0, 6, len(segment))
    value = checksum(pseudo + segment) or 0xFFFF
    segment = segment[:16] + struct.pack(">H", value) + segment[18:]
    ip = struct.pack(">BBHHHBBH", 0x45, 0, 20 + len(segment),
                     0x5A05, 0x4000, 64, 6, 0) + src_ip + dst_ip
    ip = ip[:10] + struct.pack(">H", checksum(ip)) + ip[12:]
    return GUEST_MAC + PEER_MAC + b"\x08\x00" + ip + segment


def parse_tcp(raw):
    if len(raw) < 54 or raw[12:14] != b"\x08\x00" or raw[23] != 6:
        return None
    ip_total = struct.unpack_from(">H", raw, 16)[0]
    seg = raw[34:14 + ip_total]
    if len(seg) < 20:
        return None
    header_len = (seg[12] >> 4) * 4
    src_port, dst_port, seq, ack = struct.unpack_from(">HHII", seg, 0)
    return {
        "src_ip": raw[26:30], "dst_ip": raw[30:34],
        "src_port": src_port, "dst_port": dst_port,
        "seq": seq, "ack": ack, "flags": seg[13],
        "payload": seg[header_len:],
    }


def arp_reply():
    body = struct.pack(">HHBBH", 1, 0x0800, 6, 4, 2)
    body += PEER_MAC + PEER_IP + GUEST_MAC + GUEST_IP
    return GUEST_MAC + PEER_MAC + b"\x08\x06" + body + bytes(18)


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    problems = []
    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind(("127.0.0.1", 0))
    host_port = listener.getsockname()[1]
    listener.listen(1)
    listener.settimeout(30)
    conn = [None]
    rxbuf = bytearray()
    queued = []

    def send_frame(raw):
        conn[0].sendall(struct.pack(">I", len(raw)) + raw)

    def recv_frame(timeout=2.0):
        if queued:
            return queued.pop(0)
        conn[0].settimeout(timeout)
        while True:
            if len(rxbuf) >= 4:
                size = struct.unpack(">I", rxbuf[:4])[0]
                if len(rxbuf) >= 4 + size:
                    raw = bytes(rxbuf[4:4 + size])
                    del rxbuf[:4 + size]
                    return raw
            chunk = conn[0].recv(4096)
            if not chunk:
                raise ConnectionError("qemu socket closed")
            rxbuf.extend(chunk)

    def recv_tcp(label, timeout=2.0):
        """Next guest TCP segment; ARP requests for the
        peer are answered, other frames skipped."""
        deadline = time.monotonic() + timeout
        while True:
            raw = recv_frame(max(0.05, deadline - time.monotonic()))
            if raw[12:14] == b"\x08\x06" and raw[38:42] == PEER_IP:
                send_frame(arp_reply())
                continue
            seg = parse_tcp(raw)
            if seg is not None:
                return seg
            if time.monotonic() > deadline:
                raise socket.timeout(label)

    def expect(label, condition):
        if not condition:
            problems.append(label)

    def server_exchange():
        peer_isn = 1000
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40000, 7779,
                           peer_isn, 0, SYN))
        synack = recv_tcp("server synack")
        expect("server: no SYN-ACK",
               synack["flags"] & (SYN | ACK) == SYN | ACK
               and synack["ack"] == peer_isn + 1)
        guest_isn = synack["seq"]
        # Withhold the handshake ACK: netsvc must
        # retransmit the SYN-ACK on schedule.
        rtx = recv_tcp("server synack retransmit", timeout=3.0)
        expect("server: no SYN-ACK retransmit",
               rtx["flags"] & (SYN | ACK) == SYN | ACK
               and rtx["seq"] == guest_isn)
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40000, 7779,
                           peer_isn + 1, guest_isn + 1, ACK))
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40000, 7779,
                           peer_isn + 1, guest_isn + 1, ACK | PSH,
                           SERVER_DATA))
        echo = recv_tcp("server echo")
        expect("server: echo mismatch",
               echo["payload"] == SERVER_DATA
               and echo["ack"] == peer_isn + 1 + len(SERVER_DATA)
               and echo["seq"] == guest_isn + 1)
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40000, 7779,
                           peer_isn + 1 + len(SERVER_DATA),
                           guest_isn + 1 + len(SERVER_DATA), ACK))
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40000, 7779,
                           peer_isn + 1 + len(SERVER_DATA),
                           guest_isn + 1 + len(SERVER_DATA),
                           ACK | FIN))
        fin = recv_tcp("server fin")
        expect("server: no FIN",
               fin["flags"] & FIN != 0
               and fin["ack"] == peer_isn + 2 + len(SERVER_DATA))
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40000, 7779,
                           peer_isn + 2 + len(SERVER_DATA),
                           fin["seq"] + 1, ACK))

    def client_exchange():
        peer_isn = 5000
        syn = recv_tcp("client syn", timeout=3.0)
        expect("client: no SYN to peer port",
               syn["flags"] & SYN != 0 and syn["dst_port"] == 40001
               and syn["dst_ip"] == PEER_IP)
        guest_isn = syn["seq"]
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40001, syn["src_port"],
                           peer_isn, guest_isn + 1, SYN | ACK))
        # Guest ACKs, then sends the pattern (maybe in
        # the same segment stream; read until data).
        data = b""
        while len(data) < len(CLIENT_PATTERN):
            seg = recv_tcp("client data")
            if seg["payload"]:
                data += seg["payload"]
        expect("client: pattern mismatch", data == CLIENT_PATTERN)
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40001, syn["src_port"],
                           peer_isn + 1,
                           guest_isn + 1 + len(CLIENT_PATTERN),
                           ACK | PSH, CLIENT_PATTERN))
        fin = recv_tcp("client fin")
        expect("client: no FIN after echo", fin["flags"] & FIN != 0)
        send_frame(eth_tcp(PEER_IP, GUEST_IP, 40001, syn["src_port"],
                           peer_isn + 1 + len(CLIENT_PATTERN),
                           fin["seq"] + 1, ACK | FIN))
        final = recv_tcp("client final ack")
        expect("client: no final ACK",
               final["flags"] & ACK != 0
               and final["ack"] == peer_isn + 2 + len(CLIENT_PATTERN))

    with tempfile.TemporaryDirectory(dir=build) as tmp:
        disk = Path(tmp) / "blank.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1",
            "-m", "256M", "-cdrom", str(build / "zyros.iso"),
            "-boot", "d", "-display", "none", "-monitor", "none",
            "-serial", "stdio", "-no-reboot",
            "-netdev", f"socket,id=tcpnet,connect=127.0.0.1:{host_port}",
            "-device", "virtio-net-pci,netdev=tcpnet,disable-modern=on,"
                       "mac=52:54:00:12:34:56",
            "-debugcon", f"file:{tmp}/debug",
            "-global", "isa-debugcon.iobase=0xe9",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
            "-drive",
            f"file={disk},format=raw,if=none,id=store,cache=writethrough",
            "-device", "virtio-blk-pci,drive=store,disable-modern=on",
        ]
        output = bytearray()
        stage = 0
        deadline = time.monotonic() + 90
        with subprocess.Popen(args, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as guest:
            fd = guest.stdout.fileno()
            conn[0], _ = listener.accept()

            def send_line(line):
                guest.stdin.write(line + b"\r")
                guest.stdin.flush()

            while True:
                ready, _, _ = select.select([fd], [], [], 0.2)
                if ready:
                    chunk = os.read(fd, 65536)
                    if not chunk:
                        break
                    output.extend(chunk)
                text = bytes(output)
                if stage == 0 and b"[RT-SVC-START] svc=4 " in text:
                    send_line(b"tcp")
                    stage = 1
                elif stage == 1 and b"tcp: waiting port=7779" in text:
                    try:
                        server_exchange()
                    except (socket.timeout, ConnectionError) as error:
                        problems.append(f"server exchange: {error}")
                    stage = 2
                elif stage == 2 and b"tcp: mode=server" in text:
                    send_line(b"tcp 10.0.2.100:40001")
                    stage = 3
                elif stage == 3:
                    try:
                        client_exchange()
                    except (socket.timeout, ConnectionError) as error:
                        problems.append(f"client exchange: {error}")
                    stage = 4
                elif stage == 4 and b"tcp: mode=client" in text:
                    send_line(b"tcp")
                    stage = 5
                elif stage == 5 and text.count(b"tcp: mode=server") >= 2:
                    send_line(b"shutdown")
                    stage = 6
                if guest.poll() is not None:
                    while True:
                        chunk = os.read(fd, 65536)
                        if not chunk:
                            break
                        output.extend(chunk)
                    break
                if time.monotonic() > deadline:
                    guest.kill()
                    problems.append("deadline exceeded")
                    break
            code = guest.wait()
        log = build / "tcp-guest.log"
        log.write_bytes(output)
        text = bytes(output).decode("utf-8", errors="replace")
        if code != 33:
            problems.append(f"exit code {code} != 33")
        for marker in ("terminal=clean", "power_shutdown=1",
                       "tcp: waiting port=7779"):
            if marker not in text:
                problems.append(f"missing {marker}")
        server = re.search(
            r"tcp: mode=server result=0 bytes=0064 rtx=(\d) "
            r"drops=\d timeout=0", text)
        if server is None or int(server.group(1)) < 1:
            problems.append("server line result/bytes/rtx mismatch")
        if not re.search(
                r"tcp: mode=client result=0 bytes=0032 rtx=\d "
                r"drops=\d timeout=0", text):
            problems.append("client line mismatch")
        if not re.search(
                r"tcp: mode=server result=1 bytes=0000 rtx=0 "
                r"drops=\d timeout=1", text):
            problems.append("timeout line mismatch")
        try:
            check_operational(text, "production", "shutdown")
        except Exception as error:  # noqa: BLE001
            problems.append(f"check_operational: {error}")
    if problems:
        print("NET-02 guest proof FAILED:")
        for problem in problems:
            print(f" - {problem}")
        return 1
    print("NET-02 guest proof passed: server echo with "
          "SYN-ACK retransmit, client verified echo, "
          "bounded timeout, clean shutdown")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
