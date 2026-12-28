#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NET-03 guest proof: DHCP lease + DNS resolve.

Operational QEMU node on a QEMU socket netdev (raw
Ethernet, length-prefixed, like the TCP proof).
This host peer is the DHCP server and the DNS
server the lease names:

1. `dhcp`: Discover (0.0.0.0 -> broadcast, 68->67)
   is answered with an Offer of 10.0.2.20/24,
   gateway 10.0.2.2, DNS 10.0.2.53, lease 3600;
   the Request must name the offered address and
   server; the Ack applies the lease and the
   operator line reports it. `net status` then
   shows the leased address, not the static one.
2. `dns example.test`: the query must come from
   the leased address to the leased DNS server
   (ARP for 10.0.2.53 first); the A answer
   93.184.216.34 is reported.
3. `dns missing.test`: NXDOMAIN is the classed
   result=2 negative, not a hang or a fault.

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
SERVER_IP = bytes([10, 0, 2, 2])
DNS_IP = bytes([10, 0, 2, 53])
LEASED_IP = bytes([10, 0, 2, 20])
ANSWER_IP = bytes([93, 184, 216, 34])


def checksum(data):
    if len(data) % 2:
        data += b"\0"
    total = sum(struct.unpack(">%dH" % (len(data) // 2), data))
    while total >> 16:
        total = (total & 0xFFFF) + (total >> 16)
    return (~total) & 0xFFFF


def eth_udp(src_ip, dst_ip, src_port, dst_port, payload,
            dst_mac=GUEST_MAC):
    datagram = struct.pack(">HHHH", src_port, dst_port,
                           8 + len(payload), 0) + payload
    pseudo = src_ip + dst_ip + struct.pack(">BBH", 0, 17,
                                           len(datagram))
    value = checksum(pseudo + datagram) or 0xFFFF
    datagram = datagram[:6] + struct.pack(">H", value) + datagram[8:]
    ip = struct.pack(">BBHHHBBH", 0x45, 0, 20 + len(datagram),
                     0x5A03, 0x4000, 64, 17, 0) + src_ip + dst_ip
    ip = ip[:10] + struct.pack(">H", checksum(ip)) + ip[12:]
    return dst_mac + PEER_MAC + b"\x08\x00" + ip + datagram


def parse_udp(raw):
    if len(raw) < 42 or raw[12:14] != b"\x08\x00" or raw[23] != 17:
        return None
    ip_total = struct.unpack_from(">H", raw, 16)[0]
    seg = raw[34:14 + ip_total]
    if len(seg) < 8:
        return None
    src_port, dst_port = struct.unpack_from(">HH", seg, 0)
    return {
        "src_ip": raw[26:30], "dst_ip": raw[30:34],
        "src_port": src_port, "dst_port": dst_port,
        "payload": seg[8:],
    }


def dhcp_options(payload):
    options = {}
    at = 240
    while at < len(payload):
        code = payload[at]
        if code == 0:
            at += 1
            continue
        if code == 255 or at + 1 >= len(payload):
            break
        size = payload[at + 1]
        options[code] = payload[at + 2:at + 2 + size]
        at += 2 + size
    return options


def dhcp_reply(message_type, xid):
    body = bytearray(300)
    body[0] = 2
    body[1] = 1
    body[2] = 6
    body[4:8] = struct.pack(">I", xid)
    body[16:20] = LEASED_IP
    body[28:34] = GUEST_MAC
    body[236:240] = bytes([99, 130, 83, 99])
    at = 240
    for code, value in (
            (53, bytes([message_type])),
            (1, bytes([255, 255, 255, 0])),
            (3, SERVER_IP),
            (6, DNS_IP),
            (51, struct.pack(">I", 3600)),
            (54, SERVER_IP)):
        body[at] = code
        body[at + 1] = len(value)
        body[at + 2:at + 2 + len(value)] = value
        at += 2 + len(value)
    body[at] = 255
    return eth_udp(SERVER_IP, b"\xff\xff\xff\xff", 67, 68, bytes(body))


def arp_reply(sender_ip, target_ip):
    body = struct.pack(">HHBBH", 1, 0x0800, 6, 4, 2)
    body += PEER_MAC + sender_ip + GUEST_MAC + target_ip
    return GUEST_MAC + PEER_MAC + b"\x08\x06" + body + bytes(18)


def dns_response(query, rcode=0):
    # Echo header+question, set QR/RA/rcode, one A
    # answer with a compression pointer when rcode=0.
    flags = 0x8180 | rcode
    header = query[:2] + struct.pack(">HHHHH", flags, 1,
                                     1 if rcode == 0 else 0, 0, 0)
    response = header + query[12:]
    if rcode == 0:
        response += b"\xc0\x0c" + struct.pack(
            ">HHIH", 1, 1, 300, 4) + ANSWER_IP
    return response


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

    def recv_udp(label, dst_port, timeout=3.0):
        """Next guest UDP datagram to dst_port; ARP
        requests are answered for the leased DNS
        server / gateway, other frames skipped."""
        deadline = time.monotonic() + timeout
        while True:
            raw = recv_frame(max(0.05, deadline - time.monotonic()))
            if raw[12:14] == b"\x08\x06" and raw[20:22] == b"\x00\x01":
                target = raw[38:42]
                sender = raw[28:32]
                if target in (DNS_IP, SERVER_IP):
                    send_frame(arp_reply(target, sender))
                continue
            datagram = parse_udp(raw)
            if datagram is not None and datagram["dst_port"] == dst_port:
                return datagram
            if time.monotonic() > deadline:
                raise socket.timeout(label)

    def expect(label, condition):
        if not condition:
            problems.append(label)

    def dhcp_exchange():
        discover = recv_udp("dhcp discover", 67)
        payload = discover["payload"]
        xid = struct.unpack_from(">I", payload, 4)[0]
        options = dhcp_options(payload)
        expect("dhcp: discover shape",
               discover["src_ip"] == b"\x00\x00\x00\x00"
               and discover["dst_ip"] == b"\xff\xff\xff\xff"
               and discover["src_port"] == 68
               and payload[0] == 1
               and payload[28:34] == GUEST_MAC
               and options.get(53) == b"\x01")
        send_frame(dhcp_reply(2, xid))
        request = recv_udp("dhcp request", 67)
        options = dhcp_options(request["payload"])
        expect("dhcp: request names offer",
               options.get(53) == b"\x03"
               and options.get(50) == LEASED_IP
               and options.get(54) == SERVER_IP)
        send_frame(dhcp_reply(5, xid))

    def dns_exchange(name, rcode):
        query = recv_udp(f"dns {name}", 53)
        payload = query["payload"]
        expect(f"dns {name}: from leased ip to leased server",
               query["src_ip"] == LEASED_IP
               and query["dst_ip"] == DNS_IP
               and query["src_port"] != 0)
        labels = b"".join(bytes([len(part)]) + part
                           for part in name.split(b".")) + b"\x00"
        expect(f"dns {name}: question shape",
               payload[12:12 + len(labels)] == labels
               and payload[12 + len(labels):16 + len(labels)]
               == struct.pack(">HH", 1, 1))
        send_frame(eth_udp(DNS_IP, LEASED_IP, 53,
                           query["src_port"],
                           dns_response(payload, rcode)))

    with tempfile.TemporaryDirectory(dir=build) as tmp:
        disk = Path(tmp) / "blank.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1",
            "-m", "256M", "-cdrom", str(build / "zyros.iso"),
            "-boot", "d", "-display", "none", "-monitor", "none",
            "-serial", "stdio", "-no-reboot",
            "-netdev", f"socket,id=dhcpnet,connect=127.0.0.1:{host_port}",
            "-device", "virtio-net-pci,netdev=dhcpnet,disable-modern=on,"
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
                    send_line(b"dhcp")
                    stage = 1
                elif stage == 1:
                    try:
                        dhcp_exchange()
                    except (socket.timeout, ConnectionError) as error:
                        problems.append(f"dhcp exchange: {error}")
                    stage = 2
                elif stage == 2 and b"dhcp: result=" in text:
                    send_line(b"net status")
                    stage = 3
                elif stage == 3 and b"net: mac=" in text:
                    send_line(b"dns example.test")
                    stage = 4
                elif stage == 4:
                    try:
                        dns_exchange(b"example.test", 0)
                    except (socket.timeout, ConnectionError) as error:
                        problems.append(f"dns exchange: {error}")
                    stage = 5
                elif stage == 5 and text.count(b"dns: result=") >= 1:
                    send_line(b"dns missing.test")
                    stage = 6
                elif stage == 6:
                    try:
                        dns_exchange(b"missing.test", 3)
                    except (socket.timeout, ConnectionError) as error:
                        problems.append(f"dns nxdomain: {error}")
                    stage = 7
                elif stage == 7 and text.count(b"dns: result=") >= 2:
                    send_line(b"shutdown")
                    stage = 8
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
        log = build / "dhcp-dns-guest.log"
        log.write_bytes(output)
        text = bytes(output).decode("utf-8", errors="replace")
        if code != 33:
            problems.append(f"exit code {code} != 33")
        for marker in ("terminal=clean", "power_shutdown=1"):
            if marker not in text:
                problems.append(f"missing {marker}")
        if not re.search(
                r"dhcp: result=0 ip=10\.0\.2\.20 gw=10\.0\.2\.2 "
                r"dns=10\.0\.2\.53 lease=3600 drops=\d timeout=0",
                text):
            problems.append("dhcp line mismatch")
        if "ip=10.0.2.20 gw=10.0.2.2 present=1" not in text:
            problems.append("net status does not show lease")
        if not re.search(
                r"dns: result=0 ip=93\.184\.216\.34 drops=\d "
                r"timeout=0", text):
            problems.append("dns line mismatch")
        if not re.search(
                r"dns: result=2 ip=0\.0\.0\.0 drops=\d timeout=0",
                text):
            problems.append("dns nxdomain line mismatch")
        try:
            check_operational(text, "production", "shutdown")
        except Exception as error:  # noqa: BLE001
            problems.append(f"check_operational: {error}")
    if problems:
        print("NET-03 guest proof FAILED:")
        for problem in problems:
            print(f" - {problem}")
        return 1
    print("NET-03 guest proof passed: DHCP lease applied, "
          "DNS A resolved via leased server, NXDOMAIN "
          "classed, clean shutdown")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
