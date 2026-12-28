#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NW-01 net protocol model mutation suite (ADR-094).

Independent Python implementation of the documented
Ethernet II / ARP / IPv4 / ICMP echo / UDP / TCP validation
classes in src/net.rs, in the same fixed check order.
Well-formed frames are built here from scratch, then
mutated one field at a time: every class the Rust
parser rejects must reject here with the same class
name. Constants and class names are extracted from
src/net.rs so the model and this suite cannot drift
apart silently (NV-04 ELF-loader precedent).
"""

import re
import struct
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = (ROOT / "src/net.rs").read_text()

OUR_MAC = bytes([0x52, 0x54, 0x00, 0x12, 0x34, 0x56])
PEER_MAC = bytes([0x52, 0x55, 0x0A, 0x00, 0x02, 0x02])
BROADCAST_MAC = b"\xff" * 6
OUR_IP = bytes([10, 0, 2, 15])
GATEWAY_IP = bytes([10, 0, 2, 2])


def rust_const(name):
    match = re.search(rf"pub const {name}: [^=]+ = ([0-9a-fx_]+);", SOURCE)
    assert match, f"{name} not found in src/net.rs"
    return int(match.group(1).replace("_", ""), 0)


ETH_HEADER = rust_const("ETH_HEADER_BYTES")
MAX_FRAME = ETH_HEADER + rust_const("MTU_BYTES")
assert "MAX_FRAME_BYTES: usize = ETH_HEADER_BYTES + MTU_BYTES" in SOURCE
ETHERTYPE_IPV4 = rust_const("ETHERTYPE_IPV4")
ETHERTYPE_ARP = rust_const("ETHERTYPE_ARP")
ARP_PACKET = rust_const("ARP_PACKET_BYTES")
UDP_ECHO_PORT = rust_const("UDP_ECHO_PORT")
TCP_ECHO_PORT = rust_const("TCP_ECHO_PORT")
DHCP_CLIENT_PORT = rust_const("DHCP_CLIENT_PORT")
DHCP_SERVER_PORT = rust_const("DHCP_SERVER_PORT")
DNS_PORT = rust_const("DNS_PORT")


def checksum(data):
    if len(data) % 2:
        data += b"\x00"
    total = sum(struct.unpack(f">{len(data) // 2}H", data))
    while total >> 16:
        total = (total & 0xFFFF) + (total >> 16)
    return ~total & 0xFFFF


def ethernet(dst, src, ethertype, payload):
    return dst + src + struct.pack(">H", ethertype) + payload


def arp_packet(opcode=1, sender_mac=PEER_MAC, sender_ip=GATEWAY_IP,
               target_mac=b"\x00" * 6, target_ip=OUR_IP):
    return struct.pack(">HHBBH", 1, ETHERTYPE_IPV4, 6, 4, opcode) \
        + sender_mac + sender_ip + target_mac + target_ip


def ipv4_packet(protocol, payload, src=GATEWAY_IP, dst=OUR_IP,
                ttl=64, identification=1):
    header = struct.pack(">BBHHHBBH", 0x45, 0, 20 + len(payload),
                         identification, 0x4000, ttl, protocol, 0) \
        + src + dst
    header = header[:10] + struct.pack(">H", checksum(header)) + header[12:]
    return header + payload


def icmp_echo(kind=8, identifier=0x1234, sequence=7, payload=b"zyros-ping"):
    message = struct.pack(">BBHHH", kind, 0, 0, identifier, sequence) + payload
    return message[:2] + struct.pack(">H", checksum(message)) + message[4:]


def udp_datagram(payload=b"echo-me", src=GATEWAY_IP, dst=OUR_IP,
                 src_port=40000, dst_port=UDP_ECHO_PORT, zero=False):
    datagram = struct.pack(">HHHH", src_port, dst_port,
                           8 + len(payload), 0) + payload
    if zero:
        return datagram
    pseudo = src + dst + struct.pack(">BBH", 0, 17, len(datagram))
    value = checksum(pseudo + datagram) or 0xFFFF
    return datagram[:6] + struct.pack(">H", value) + datagram[8:]


def arp_frame(**kwargs):
    return ethernet(BROADCAST_MAC, PEER_MAC, ETHERTYPE_ARP, arp_packet(**kwargs))


def icmp_frame(**kwargs):
    return ethernet(OUR_MAC, PEER_MAC, ETHERTYPE_IPV4,
                    ipv4_packet(1, icmp_echo(**kwargs)))


def udp_frame(**kwargs):
    return ethernet(OUR_MAC, PEER_MAC, ETHERTYPE_IPV4,
                    ipv4_packet(17, udp_datagram(**kwargs)))


def tcp_segment(payload=b"", src=GATEWAY_IP, dst=OUR_IP,
                src_port=40001, dst_port=TCP_ECHO_PORT,
                seq=1000, ack=0, flags=0x02):
    header_len = 24 if flags & 0x02 else 20
    segment = struct.pack(">HHIIBBHHH", src_port, dst_port, seq, ack,
                          (header_len // 4) << 4, flags, 1024, 0, 0)
    if flags & 0x02:
        segment += struct.pack(">BBH", 2, 4, 512)
    segment += payload
    pseudo = src + dst + struct.pack(">BBH", 0, 6, len(segment))
    value = checksum(pseudo + segment) or 0xFFFF
    return segment[:16] + struct.pack(">H", value) + segment[18:]


def tcp_frame(**kwargs):
    return ethernet(OUR_MAC, PEER_MAC, ETHERTYPE_IPV4,
                    ipv4_packet(6, tcp_segment(**kwargs)))


def classify(frame):
    """Mirror of parse_frame + layer parsers.

    Returns ("arp", packet) / ("icmp", echo) /
    ("udp", datagram) or raises ValueError(class_name).
    """
    def reject(cls):
        raise ValueError(cls)

    if len(frame) < ETH_HEADER:
        reject("truncated")
    if len(frame) > MAX_FRAME:
        reject("oversize")
    dst_mac, src_mac = frame[0:6], frame[6:12]
    ethertype = struct.unpack_from(">H", frame, 12)[0]
    if ethertype not in (ETHERTYPE_ARP, ETHERTYPE_IPV4):
        reject("ethertype")
    if src_mac[0] & 0x01:
        reject("bad-source")
    if dst_mac != OUR_MAC and not (dst_mac[0] & 0x01
                                   and ethertype == ETHERTYPE_ARP):
        reject("not-for-us")
    payload = frame[ETH_HEADER:]
    if ethertype == ETHERTYPE_ARP:
        return ("arp", classify_arp(payload))
    packet = classify_ipv4(payload)
    if packet["protocol"] == 1:
        return ("icmp", classify_icmp(packet["payload"]))
    if packet["protocol"] == 6:
        return ("tcp", classify_tcp(packet))
    return ("udp", classify_udp(packet))


def classify_arp(payload):
    def reject(cls):
        raise ValueError(cls)

    if len(payload) < ARP_PACKET:
        reject("truncated")
    htype, ptype, hlen, plen, opcode = struct.unpack_from(">HHBBH", payload, 0)
    sender_mac, sender_ip = payload[8:14], payload[14:18]
    target_mac, target_ip = payload[18:24], payload[24:28]
    if htype != 1 or ptype != ETHERTYPE_IPV4 or hlen != 6 or plen != 4 \
            or sender_mac[0] & 0x01 or sender_ip == b"\x00" * 4:
        reject("arp-fields")
    if opcode not in (1, 2):
        reject("arp-opcode")
    if sender_ip == OUR_IP and sender_mac != OUR_MAC:
        reject("arp-conflict")
    if target_ip != OUR_IP and sender_ip != target_ip:
        reject("not-for-us")
    return {"opcode": opcode, "sender_mac": sender_mac,
            "sender_ip": sender_ip, "target_mac": target_mac,
            "target_ip": target_ip}


def classify_ipv4(payload):
    def reject(cls):
        raise ValueError(cls)

    if len(payload) < 20:
        reject("truncated")
    if payload[0] >> 4 != 4:
        reject("ipv4-version")
    ihl = payload[0] & 0x0F
    if ihl < 5:
        reject("ipv4-ihl")
    if ihl > 5:
        reject("ipv4-options")
    flags_fragment = struct.unpack_from(">H", payload, 6)[0]
    if flags_fragment & 0x2000 or flags_fragment & 0x1FFF:
        reject("ipv4-fragment")
    if checksum(payload[:20]) != 0:
        reject("ipv4-checksum")
    total_length = struct.unpack_from(">H", payload, 2)[0]
    if total_length < 20 or total_length > len(payload):
        reject("ipv4-length")
    if payload[8] == 0:
        reject("ipv4-ttl")
    if payload[9] not in (1, 6, 17):
        reject("ipv4-protocol")
    src, dst = payload[12:16], payload[16:20]
    if dst != OUR_IP:
        reject("not-for-us")
    if src == b"\x00" * 4 or src[0] >= 224 or src == b"\xff" * 4:
        reject("bad-source")
    return {"src": src, "dst": dst, "protocol": payload[9],
            "ttl": payload[8], "payload": payload[20:total_length]}


def classify_icmp(payload):
    def reject(cls):
        raise ValueError(cls)

    if len(payload) < 8:
        reject("truncated")
    if payload[0] not in (0, 8):
        reject("icmp-type")
    if payload[1] != 0:
        reject("icmp-code")
    if checksum(payload) != 0:
        reject("icmp-checksum")
    identifier, sequence = struct.unpack_from(">HH", payload, 4)
    return {"kind": payload[0], "identifier": identifier,
            "sequence": sequence, "payload": payload[8:]}


def classify_udp(packet):
    def reject(cls):
        raise ValueError(cls)

    payload = packet["payload"]
    if len(payload) < 8:
        reject("truncated")
    length = struct.unpack_from(">H", payload, 4)[0]
    if length < 8 or length > len(payload):
        reject("udp-length")
    datagram = payload[:length]
    stored = struct.unpack_from(">H", datagram, 6)[0]
    if stored != 0:
        pseudo = packet["src"] + packet["dst"] \
            + struct.pack(">BBH", 0, 17, length)
        expected = checksum(pseudo + datagram[:6] + b"\x00\x00"
                            + datagram[8:]) or 0xFFFF
        if stored != expected:
            reject("udp-checksum")
    src_port, dst_port = struct.unpack_from(">HH", datagram, 0)
    if src_port == 0 or dst_port == 0:
        reject("udp-port")
    return {"src_port": src_port, "dst_port": dst_port,
            "zero_checksum": stored == 0, "payload": datagram[8:]}


def classify_tcp(packet):
    def reject(cls):
        raise ValueError(cls)

    payload = packet["payload"]
    if len(payload) < 20:
        reject("truncated")
    header_len = (payload[12] >> 4) * 4
    if header_len < 20 or header_len > len(payload):
        reject("tcp-offset")
    flags = payload[13]
    if payload[12] & 0x0E or flags & 0xE0 \
            or (flags & 0x02 and flags & 0x01):
        reject("tcp-flags")
    stored = struct.unpack_from(">H", payload, 16)[0]
    pseudo = packet["src"] + packet["dst"] \
        + struct.pack(">BBH", 0, 6, len(payload))
    expected = checksum(pseudo + payload[:16] + b"\x00\x00"
                        + payload[18:]) or 0xFFFF
    if stored == 0 or stored != expected:
        reject("tcp-checksum")
    src_port, dst_port = struct.unpack_from(">HH", payload, 0)
    if src_port == 0 or dst_port == 0:
        reject("tcp-port")
    seq, ack = struct.unpack_from(">II", payload, 4)
    return {"src_port": src_port, "dst_port": dst_port,
            "seq": seq, "ack": ack, "flags": flags,
            "payload": payload[header_len:]}


def mutate(frame, offset, data):
    mutated = bytearray(frame)
    mutated[offset:offset + len(data)] = data
    return bytes(mutated)


def repair_ipv4_checksum(frame):
    header_at = ETH_HEADER
    frame = mutate(frame, header_at + 10, b"\x00\x00")
    value = checksum(frame[header_at:header_at + 20])
    return mutate(frame, header_at + 10, struct.pack(">H", value))


class NetModelTests(unittest.TestCase):
    def assert_class(self, frame, expected):
        with self.assertRaises(ValueError) as caught:
            classify(frame)
        self.assertEqual(str(caught.exception), expected)

    def test_constants_match_design(self):
        self.assertEqual((ETH_HEADER, MAX_FRAME), (14, 1514))
        self.assertEqual((ETHERTYPE_IPV4, ETHERTYPE_ARP), (0x0800, 0x0806))
        self.assertEqual(ARP_PACKET, 28)
        self.assertEqual(UDP_ECHO_PORT, 7777)
        self.assertEqual(TCP_ECHO_PORT, 7779)
        self.assertEqual((DHCP_CLIENT_PORT, DHCP_SERVER_PORT, DNS_PORT), (68, 67, 53))
        self.assertEqual(rust_const("ARP_CACHE_ENTRIES"), 4)
        self.assertEqual(rust_const("RX_BUFFERS"), 8)
        self.assertEqual(rust_const("TX_BUFFERS"), 8)
        self.assertEqual(rust_const("BUFFER_BYTES"), 2048)
        self.assertEqual(rust_const("IPV4_TTL"), 64)

    def test_class_names_present_in_rust(self):
        names = re.findall(r'=> "([a-z0-9-]+)",', SOURCE)
        self.assertEqual(len(names), 32)
        self.assertEqual(len(set(names)), 32)
        for name in (
                "truncated", "oversize", "ethertype", "bad-source",
                "not-for-us", "arp-fields", "arp-opcode", "arp-conflict",
                "ipv4-version", "ipv4-ihl", "ipv4-options", "ipv4-fragment",
                "ipv4-checksum", "ipv4-length", "ipv4-ttl", "ipv4-protocol",
                "icmp-type", "icmp-code", "icmp-checksum",
                "icmp-id-seq-mismatch", "udp-length", "udp-checksum",
                "udp-port", "tcp-offset", "tcp-flags",
                "tcp-checksum", "tcp-port", "dhcp-fields",
                "dns-fields",
                "absent", "config-status",
                "assumed-up"):
            self.assertIn(name, names)

    def test_arp_request_and_gratuitous_accepted(self):
        kind, packet = classify(arp_frame())
        self.assertEqual(kind, "arp")
        self.assertEqual(packet["sender_ip"], GATEWAY_IP)
        # Ethernet minimum-frame padding is ignored.
        self.assertEqual(classify(arp_frame() + b"\x00" * 18)[0], "arp")
        gratuitous = arp_frame(target_ip=GATEWAY_IP)
        self.assertEqual(classify(gratuitous)[0], "arp")

    def test_icmp_echo_accepted_and_matched(self):
        kind, echo = classify(icmp_frame(kind=0))
        self.assertEqual(kind, "icmp")
        self.assertEqual((echo["identifier"], echo["sequence"]), (0x1234, 7))
        self.assertEqual(echo["payload"], b"zyros-ping")

    def test_udp_accepted_odd_even_and_zero_checksum(self):
        for payload in (b"", b"a", b"zyros-udp-echo", b"\xab" * 1472):
            kind, datagram = classify(udp_frame(payload=payload))
            self.assertEqual(kind, "udp")
            self.assertEqual(datagram["payload"], payload)
            self.assertFalse(datagram["zero_checksum"])
        kind, datagram = classify(udp_frame(zero=True))
        self.assertTrue(datagram["zero_checksum"])

    def test_ethernet_mutations(self):
        frame = arp_frame()
        self.assert_class(frame[:13], "truncated")
        self.assert_class(frame + b"\x00" * (MAX_FRAME + 1 - len(frame)),
                          "oversize")
        self.assert_class(mutate(frame, 12, b"\x86\xdd"), "ethertype")
        self.assert_class(mutate(frame, 6, bytes([PEER_MAC[0] | 1])),
                          "bad-source")
        self.assert_class(mutate(frame, 0, b"\x52\x54\x00\x99\x99\x99"),
                          "not-for-us")
        broadcast_ip = mutate(icmp_frame(), 0, BROADCAST_MAC)
        self.assert_class(broadcast_ip, "not-for-us")

    def test_arp_mutations(self):
        frame = arp_frame()
        at = ETH_HEADER
        self.assert_class(frame[:at + 27], "truncated")
        self.assert_class(mutate(frame, at + 1, b"\x02"), "arp-fields")
        self.assert_class(mutate(frame, at + 4, b"\x05"), "arp-fields")
        self.assert_class(mutate(frame, at + 14, b"\x00" * 4), "arp-fields")
        self.assert_class(mutate(frame, at + 7, b"\x03"), "arp-opcode")
        self.assert_class(mutate(frame, at + 14, OUR_IP), "arp-conflict")
        self.assert_class(arp_frame(target_ip=bytes([10, 0, 2, 99])),
                          "not-for-us")

    def test_ipv4_mutations(self):
        frame = icmp_frame()
        at = ETH_HEADER
        self.assert_class(frame[:at + 19], "truncated")
        self.assert_class(mutate(frame, at, b"\x65"), "ipv4-version")
        self.assert_class(mutate(frame, at, b"\x44"), "ipv4-ihl")
        self.assert_class(mutate(frame, at, b"\x46"), "ipv4-options")
        self.assert_class(mutate(frame, at + 6, b"\x60"), "ipv4-fragment")
        self.assert_class(mutate(frame, at + 7, b"\x01"), "ipv4-fragment")
        self.assert_class(mutate(frame, at + 10, b"\xff"), "ipv4-checksum")
        length = repair_ipv4_checksum(
            mutate(frame, at + 2, struct.pack(">H", 500)))
        self.assert_class(length, "ipv4-length")
        ttl = repair_ipv4_checksum(mutate(frame, at + 8, b"\x00"))
        self.assert_class(ttl, "ipv4-ttl")
        protocol = repair_ipv4_checksum(mutate(frame, at + 9, b"\x2f"))
        self.assert_class(protocol, "ipv4-protocol")
        dst = repair_ipv4_checksum(
            mutate(frame, at + 16, bytes([10, 0, 2, 99])))
        self.assert_class(dst, "not-for-us")
        src = repair_ipv4_checksum(mutate(frame, at + 12, b"\x00" * 4))
        self.assert_class(src, "bad-source")
        src = repair_ipv4_checksum(
            mutate(frame, at + 12, bytes([224, 0, 0, 1])))
        self.assert_class(src, "bad-source")

    def test_icmp_mutations(self):
        frame = icmp_frame()
        at = ETH_HEADER + 20
        # Shorten via IPv4 total length so ICMP sees 7 B.
        short = repair_ipv4_checksum(
            mutate(frame, ETH_HEADER + 2, struct.pack(">H", 27)))
        self.assert_class(short[:ETH_HEADER + 27], "truncated")
        self.assert_class(mutate(frame, at, b"\x03"), "icmp-type")
        self.assert_class(mutate(frame, at + 1, b"\x01"), "icmp-code")
        flipped = bytearray(frame)
        flipped[at + 10] ^= 0x01
        self.assert_class(bytes(flipped), "icmp-checksum")

    def test_udp_mutations(self):
        frame = udp_frame()
        at = ETH_HEADER + 20
        short = repair_ipv4_checksum(
            mutate(frame, ETH_HEADER + 2, struct.pack(">H", 27)))
        self.assert_class(short[:ETH_HEADER + 27], "truncated")
        self.assert_class(
            mutate(frame, at + 4, struct.pack(">H", 7)), "udp-length")
        self.assert_class(
            mutate(frame, at + 4, struct.pack(">H", 500)), "udp-length")
        flipped = bytearray(frame)
        flipped[at + 10] ^= 0x01
        self.assert_class(bytes(flipped), "udp-checksum")
        zero_port = udp_frame(src_port=0)
        self.assert_class(zero_port, "udp-port")

    def test_tcp_accepted_syn_and_data(self):
        kind, segment = classify(tcp_frame())
        self.assertEqual(kind, "tcp")
        self.assertEqual((segment["dst_port"], segment["flags"]),
                         (TCP_ECHO_PORT, 0x02))
        kind, segment = classify(tcp_frame(
            payload=b"zyros-tcp", flags=0x18, ack=7))
        self.assertEqual(segment["payload"], b"zyros-tcp")
        self.assertEqual(segment["ack"], 7)

    def test_tcp_mutations(self):
        frame = tcp_frame()
        at = ETH_HEADER + 20
        short = repair_ipv4_checksum(
            mutate(frame, ETH_HEADER + 2, struct.pack(">H", 39)))
        self.assert_class(short[:ETH_HEADER + 39], "truncated")
        self.assert_class(mutate(frame, at + 12, b"\x40"), "tcp-offset")
        self.assert_class(mutate(frame, at + 13, b"\x03"), "tcp-flags")
        flipped = bytearray(frame)
        flipped[at + 20] ^= 0x01
        self.assert_class(bytes(flipped), "tcp-checksum")
        self.assert_class(tcp_frame(src_port=0), "tcp-port")

    def test_every_byte_flip_is_classed_or_padding(self):
        # Fuzz-style sweep: flipping any single byte of a
        # valid UDP frame either rejects with a known
        # class or (identification/TTL/payload-with-zero-
        # checksum style fields) still parses; it must
        # never raise anything but ValueError(class).
        frame = udp_frame()
        known = set(re.findall(r'=> "([a-z0-9-]+)",', SOURCE))
        for offset in range(len(frame)):
            flipped = bytearray(frame)
            flipped[offset] ^= 0xFF
            try:
                classify(bytes(flipped))
            except ValueError as error:
                self.assertIn(str(error), known, f"offset {offset}")


if __name__ == "__main__":
    unittest.main()
