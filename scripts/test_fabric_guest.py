#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""FAB-02/SEC-01 guest proof: fabric on the real node.

Operational QEMU node on a QEMU socket netdev in TCP
connect mode (raw Ethernet, length-prefixed). The
operator first proves `fabric` without a key is
refused, provisions a key (`fabric key <hex>`,
ADR-132; the key below exists only in this script),
then opens one bounded listen window. This host peer
runs the wire-v2 challenge-response handshake, an
Observe request and a policy-denied Power request,
then replay, tamper, reflection (the guest's own
announce looped back), wrong-recipient and
pre-proof-observe frames, which must be rejected.
Operator line: accepted=4 rejected=5 peer=1; clean
shutdown.
"""
import hashlib
import hmac
import os
from pathlib import Path
import select
import socket
import struct
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_runtime_gate import check_operational

KEY = bytes(range(1, 33))  # script-only test key
PEER_ID = 0xFAB00001
PEER_SESSION = 0x5EC01001
HOST_PORT = 17780
GUEST_MAC = bytes.fromhex("525400123456")
PEER_MAC = bytes.fromhex("525400aabbcc")
PEER_IP = bytes([10, 0, 2, 100])
GUEST_IP = bytes([10, 0, 2, 15])


def summary(node_id, boot=1, health=0):
    body = struct.pack("<QQQBBBBI", node_id, boot, 0, health, 1, 1, 0, 0)
    return body + bytes(8)


def frame(kind, sender, recipient, session, seq, payload):
    head = b"ZYF2" + bytes([2, kind, 0, 0])
    head += struct.pack("<QQQQHH", sender, recipient, session, seq,
                        len(payload), 0)
    signed = head + payload
    return signed + hmac.new(KEY, signed, hashlib.sha256).digest()


def verify(data):
    if len(data) < 77 or data[:4] != b"ZYF2":
        return None
    payload_len = struct.unpack("<H", data[40:42])[0]
    signed = data[:44 + payload_len]
    tag = hmac.new(KEY, signed, hashlib.sha256).digest()
    if not hmac.compare_digest(tag, data[44 + payload_len:]):
        return None
    sender, recipient, session, seq = struct.unpack("<QQQQ", data[8:40])
    return data[5], sender, recipient, session, seq, data[44:44 + payload_len]


def checksum(data):
    if len(data) % 2:
        data += b"\0"
    total = sum(struct.unpack(">%dH" % (len(data) // 2), data))
    while total >> 16:
        total = (total & 0xFFFF) + (total >> 16)
    return (~total) & 0xFFFF


def eth_udp(payload, src_port=40000, broadcast=False):
    udp_len = 8 + len(payload)
    ip = struct.pack(">BBHHHBBH", 0x45, 0, 20 + udp_len, 0x5A03, 0, 64, 17, 0)
    ip += PEER_IP + (bytes([255] * 4) if broadcast else GUEST_IP)
    ip = ip[:10] + struct.pack(">H", checksum(ip)) + ip[12:]
    udp = struct.pack(">HHHH", src_port, 7778, udp_len, 0)
    pseudo = PEER_IP + (bytes([255] * 4) if broadcast else GUEST_IP) + bytes([0, 17]) + struct.pack(">H", udp_len)
    value = checksum(pseudo + udp + payload) or 0xFFFF
    udp = struct.pack(">HHHH", src_port, 7778, udp_len, value)
    dst_mac = bytes([0xFF] * 6) if broadcast else GUEST_MAC
    return dst_mac + PEER_MAC + b"\x08\x00" + ip + udp + payload


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    problems = []
    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind(("127.0.0.1", HOST_PORT))
    listener.listen(1)
    listener.settimeout(30)
    conn = [None]
    rxbuf = bytearray()

    def send_frame(raw):
        conn[0].sendall(struct.pack(">I", len(raw)) + raw)

    def recv_frame(timeout=0.35):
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

    def recv_fabric(timeout=0.35):
        # Skip ARP and other non-fabric frames.
        while True:
            raw = recv_frame(timeout)
            if len(raw) > 42 and raw[42:46] == b"ZYF2":
                return raw[42:]

    def exchange(data, expect_kind, label, broadcast=False):
        send_frame(eth_udp(data, broadcast=broadcast))
        try:
            reply = recv_fabric()
        except socket.timeout:
            problems.append(f"{label}: no reply")
            return None
        parsed = verify(reply)
        if parsed is None:
            problems.append(f"{label}: reply failed authentication")
            return None
        kind, sender, recipient, _session, _seq, payload = parsed
        if kind != expect_kind:
            problems.append(f"{label}: reply kind {kind} != {expect_kind}")
        if sender == 0 or sender == PEER_ID:
            problems.append(f"{label}: reply sender {sender:#x} is not the node")
        if recipient != PEER_ID:
            problems.append(f"{label}: reply recipient {recipient:#x} is not the peer")
        return payload

    def expect_silence(data, label):
        send_frame(eth_udp(data))
        try:
            reply = recv_fabric(0.12)  # inside the 1024-tick window
            problems.append(f"{label}: unexpected reply {reply[:8]!r}")
        except socket.timeout:
            pass

    with tempfile.TemporaryDirectory(dir=build) as tmp:
        disk = Path(tmp) / "blank.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1", "-m", "256M",
            "-cdrom", str(build / "zyros.iso"), "-boot", "d", "-display", "none",
            "-monitor", "none", "-serial", "stdio", "-no-reboot",
            "-netdev", f"socket,id=fabnet,connect=127.0.0.1:{HOST_PORT}",
            "-device", "virtio-net-pci,netdev=fabnet,disable-modern=on,"
                       "mac=52:54:00:12:34:56",
            "-debugcon", f"file:{tmp}/debug", "-global", "isa-debugcon.iobase=0xe9",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
            "-drive", f"file={disk},format=raw,if=none,id=store,cache=writethrough",
            "-device", "virtio-blk-pci,drive=store,disable-modern=on",
        ]
        output = bytearray()
        stage = 0
        deadline = time.monotonic() + 60
        with subprocess.Popen(args, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as guest:
            fd = guest.stdout.fileno()
            conn[0], _ = listener.accept()
            # Drain the gratuitous ARP announcement.
            try:
                while True:
                    raw = recv_frame(0.2)
                    if raw[12:14] != b"\x08\x06":
                        rxbuf[:0] = struct.pack(">I", len(raw)) + raw
                        break
            except socket.timeout:
                pass
            while True:
                ready, _, _ = select.select([fd], [], [], 0.2)
                if ready:
                    chunk = os.read(fd, 65536)
                    if not chunk:
                        break
                    output.extend(chunk)
                if stage == 0 and b"[RT-SVC-START] svc=4 " in output:
                    # No key provisioned: refused, no window.
                    guest.stdin.write(b"fabric\r")
                    guest.stdin.flush()
                    stage = 10
                elif stage == 10 and b"fabric: no key provisioned" in output:
                    guest.stdin.write(
                        b"fabric key " + KEY.hex().encode() + b"\r")
                    guest.stdin.flush()
                    stage = 11
                elif stage == 11 and b"fabric: key provisioned" in output:
                    guest.stdin.write(b"fabric\r")
                    guest.stdin.flush()
                    stage = 1
                elif stage == 1 and b"fabric: waiting port=7778" in output:
                    # Guest broadcast Hello at window start.
                    announce = None
                    guest_id = 0
                    try:
                        announce = recv_fabric()
                        parsed = verify(announce)
                        if parsed is None or parsed[0] != 1 or parsed[2] != 0:
                            problems.append("announce: bad guest hello")
                        else:
                            guest_id = parsed[1]
                    except socket.timeout:
                        problems.append("announce: no guest hello")
                    # Hello -> Challenge (peer not learned yet).
                    challenge = exchange(
                        frame(1, PEER_ID, 0, PEER_SESSION, 1,
                              summary(PEER_ID)), 5, "hello", broadcast=True)
                    # Observe before proof: silence (rejected).
                    expect_silence(
                        frame(2, PEER_ID, guest_id, PEER_SESSION, 2,
                              bytes([0])), "pre-proof-observe")
                    # Proof echoing the challenge -> Hello confirm.
                    if challenge is not None and len(challenge) == 8:
                        payload = exchange(
                            frame(6, PEER_ID, guest_id, PEER_SESSION, 3,
                                  challenge + summary(PEER_ID)),
                            1, "proof")
                        if payload is not None and len(payload) != 40:
                            problems.append("proof: summary payload not 40 bytes")
                    # Observe -> ObserveResponse.
                    observe = frame(2, PEER_ID, guest_id, PEER_SESSION, 4,
                                    bytes([0]))
                    exchange(observe, 3, "observe")
                    # Power -> policy Denied.
                    exchange(frame(2, PEER_ID, guest_id, PEER_SESSION, 5,
                                   bytes([7])), 4, "power")
                    # Replay of the observe request: silence.
                    expect_silence(observe, "replay")
                    # Tampered hello: silence.
                    bad = bytearray(frame(1, PEER_ID, 0, PEER_SESSION, 6,
                                          summary(PEER_ID)))
                    bad[50] ^= 0xFF
                    expect_silence(bytes(bad), "tamper")
                    # Reflection: guest's own announce back.
                    if announce is not None:
                        expect_silence(announce, "reflection")
                    # Wrong recipient: sealed for another node.
                    expect_silence(
                        frame(2, PEER_ID, 0xDEAD, PEER_SESSION, 7,
                              bytes([0])), "wrong-recipient")
                    stage = 2
                elif stage == 2 and b"fabric: accepted=" in output:
                    guest.stdin.write(b"shutdown\r")
                    guest.stdin.flush()
                    stage = 3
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
        log = build / "fabric-guest.log"
        log.write_bytes(output)
        text = bytes(output).decode("utf-8", errors="replace")
        if code != 33:
            problems.append(f"exit code {code} != 33")
        for marker in ("terminal=clean", "power_shutdown=1",
                       "fabric: accepted=4 rejected=5 peer=1"):
            if marker not in text:
                problems.append(f"missing {marker}")
        try:
            check_operational(text, "production", "shutdown")
        except Exception as error:  # noqa: BLE001
            problems.append(f"check_operational: {error}")
    if problems:
        print("SEC-01 guest proof FAILED:")
        for problem in problems:
            print(f" - {problem}")
        return 1
    print("SEC-01 guest proof passed: provisioned key, "
          "challenge-response, observe/denied, replay/tamper/"
          "reflection/wrong-recipient/pre-proof rejected, "
          "clean shutdown")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
