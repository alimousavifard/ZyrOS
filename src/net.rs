// SPDX-License-Identifier: MIT OR Apache-2.0
//! NW-01 net protocol model (ADR-094): Ethernet II, ARP,
//! IPv4, ICMP echo, UDP and TCP segment parse/build,
//! checksums, a
//! 4-entry ARP cache and the packet-buffer ownership
//! state machine.
//!
//! Pure, allocation-free host model, standalone via
//! `rustc --test` (new `MODEL=` CI step; see the prepared
//! `nw01-ci.yml` marker in the package report). This file
//! was not declared in the guest crate in NW-01 (no
//! guest behaviour change, default ELF byte-identical).
//! NW-02 (ADR-095) declares it in the production guest:
//! the kernel virtio-net adapter builds/parses the raw
//! ARP self-test frame through this model and owns the
//! device + frame pipe; NW-03
//! runs this stack in the supervised ring-3 net service
//! (Mimo approved the v0.1 networking design 2026-12-26:
//! ring-3 service stack with kernel-owned device, ICMP +
//! UDP with no TCP, static addressing, polling, NW
//! naming, version 0.2.0 at the NW-04 demo gate).
//!
//! Wire input is untrusted, so every rejection is a
//! classed drop and the check order is fixed and
//! documented per layer; a frame that fails two checks
//! always reports the earlier class:
//!
//! - Ethernet: truncated (< 14 B), oversize (> 1514 B),
//!   ethertype (only ARP `0x0806` / IPv4 `0x0800`),
//!   bad-source (multicast/broadcast source MAC),
//!   not-for-us (unicast destination is not ours, or a
//!   broadcast/multicast destination carries IPv4;
//!   broadcast/multicast RX is accepted only for ARP).
//! - ARP: truncated (< 28 B), fields (htype/ptype/hlen/
//!   plen, multicast sender MAC, zero sender IP),
//!   opcode (only request 1 / reply 2), conflict
//!   (sender IP is ours but sender MAC is not: a spoof
//!   or duplicate-address claim, never learned),
//!   not-for-us (target IP is not ours and the packet
//!   is not gratuitous). Ethernet padding past 28 B is
//!   ignored. Last-reply-wins cache learning is not a
//!   security property; no trust is claimed from ARP.
//! - IPv4: truncated (< 20 B), version (!= 4), IHL
//!   (< 5), options (IHL > 5 rejected), fragment (MF
//!   set or offset != 0; DF is allowed), header
//!   checksum, length (total < 20 or past the frame),
//!   TTL (0), protocol (only ICMP 1 / TCP 6 / UDP 17),
//!   not-for-us (destination IP is not ours), bad-source
//!   (zero, multicast or broadcast source IP). Padding
//!   past the total length is ignored.
//! - ICMP: truncated (< 8 B), type (only echo reply 0 /
//!   echo request 8), code (!= 0), checksum, then the
//!   caller's id/seq match for replies.
//! - UDP: truncated (< 8 B), length (< 8 or past the
//!   datagram), checksum (pseudo-header included; a
//!   zero checksum field is accepted per RFC 768 and
//!   recorded on the parsed datagram), port (source or
//!   destination port 0). Padding past the UDP length
//!   is ignored.
//! - DHCP (NET-03, ADR-130): truncated (< 240 B),
//!   fields (op/htype/hlen, cookie, xid, chaddr,
//!   yiaddr, message type, option shape).
//! - DNS (NET-03, ADR-130): truncated (< 12 B),
//!   fields (id, QR/opcode/rcode, counts, question
//!   and answer shape, compression pointers).
//! - TCP (NET-02, ADR-129): truncated (< 20 B), data
//!   offset (< 5 words or past the segment), flags
//!   (reserved/URG/ECE/CWR bits, or SYN+FIN together),
//!   checksum (pseudo-header included, zero is never
//!   valid), port (source or destination port 0). The
//!   connection state machine itself lives in the
//!   ring-3 netsvc; this model is the segment codec
//!   both sides are pinned against.

/// Ethernet II header length.
pub const ETH_HEADER_BYTES: usize = 14;
/// Maximum Ethernet payload (MTU).
pub const MTU_BYTES: usize = 1500;
/// Maximum frame this model accepts or builds, header
/// included, FCS excluded.
pub const MAX_FRAME_BYTES: usize = ETH_HEADER_BYTES + MTU_BYTES;
/// Ethertype for IPv4.
pub const ETHERTYPE_IPV4: u16 = 0x0800;
/// Ethertype for ARP.
pub const ETHERTYPE_ARP: u16 = 0x0806;
/// ARP packet length for Ethernet/IPv4.
pub const ARP_PACKET_BYTES: usize = 28;
/// ARP opcode: request.
pub const ARP_OP_REQUEST: u16 = 1;
/// ARP opcode: reply.
pub const ARP_OP_REPLY: u16 = 2;
/// ARP cache capacity, entries.
pub const ARP_CACHE_ENTRIES: usize = 4;
/// ARP entry lifetime in ticks. The model counts ticks
/// only; NW-03 binds this to the production tick. An
/// entry is expired when its age exceeds this value.
pub const ARP_TIMEOUT_TICKS: u64 = 512;
/// IPv4 header length; options are rejected, so the
/// header is always exactly this size.
pub const IPV4_HEADER_BYTES: usize = 20;
/// Outgoing IPv4 TTL, fixed.
pub const IPV4_TTL: u8 = 64;
/// IPv4 protocol number for ICMP.
pub const IP_PROTO_ICMP: u8 = 1;
/// IPv4 protocol number for TCP (NET-02, ADR-129).
pub const IP_PROTO_TCP: u8 = 6;
/// IPv4 protocol number for UDP.
pub const IP_PROTO_UDP: u8 = 17;
/// ICMP echo reply type.
pub const ICMP_ECHO_REPLY: u8 = 0;
/// ICMP echo request type.
pub const ICMP_ECHO_REQUEST: u8 = 8;
/// ICMP echo header length.
pub const ICMP_HEADER_BYTES: usize = 8;
/// UDP header length.
pub const UDP_HEADER_BYTES: usize = 8;
/// Bound UDP echo port in the future net service.
pub const UDP_ECHO_PORT: u16 = 7777;
/// TCP header length without options.
pub const TCP_HEADER_BYTES: usize = 20;
/// NET-02 bounded TCP echo listen port (ADR-129).
pub const TCP_ECHO_PORT: u16 = 7779;
/// NET-02 advertised/accepted segment payload bound.
pub const TCP_MSS_BYTES: u16 = 512;
/// NET-02 advertised receive window.
pub const TCP_WINDOW_BYTES: u16 = 1024;
/// TCP flag bits (low byte of the flags field).
pub const TCP_FLAG_FIN: u8 = 0x01;
pub const TCP_FLAG_SYN: u8 = 0x02;
pub const TCP_FLAG_RST: u8 = 0x04;
pub const TCP_FLAG_PSH: u8 = 0x08;
pub const TCP_FLAG_ACK: u8 = 0x10;
/// NET-03 DHCP client/server UDP ports (ADR-130).
pub const DHCP_CLIENT_PORT: u16 = 68;
/// NET-03 DHCP server UDP port (ADR-130).
pub const DHCP_SERVER_PORT: u16 = 67;
/// NET-03 DNS UDP port (ADR-130).
pub const DNS_PORT: u16 = 53;
/// NET-03 default DNS server before any lease
/// (slirp resolver address).
pub const DEFAULT_DNS_IP: Ipv4 = [10, 0, 2, 3];
/// DHCP message types in option 53.
pub const DHCP_DISCOVER: u8 = 1;
pub const DHCP_OFFER: u8 = 2;
pub const DHCP_REQUEST: u8 = 3;
pub const DHCP_ACK: u8 = 5;
pub const DHCP_NAK: u8 = 6;
/// DHCP fixed BOOTP part plus magic cookie.
pub const DHCP_FIXED_BYTES: usize = 240;
/// DNS A-record type and IN class.
pub const DNS_TYPE_A: u16 = 1;
pub const DNS_CLASS_IN: u16 = 1;
/// Static node IPv4 address (slirp default subnet).
pub const DEFAULT_IP: Ipv4 = [10, 0, 2, 15];
/// Static gateway IPv4 address (slirp gateway).
pub const GATEWAY_IP: Ipv4 = [10, 0, 2, 2];
/// Broadcast MAC address.
pub const BROADCAST_MAC: Mac = [0xff; 6];
/// RX packet buffers in the fixed pool (NW-02 device).
pub const RX_BUFFERS: usize = 8;
/// TX packet buffers in the fixed pool (NW-02 device).
pub const TX_BUFFERS: usize = 8;
/// Bytes per packet buffer: covers a 1514 B frame plus
/// the 10 B virtio-net header, page-contained in pairs.
pub const BUFFER_BYTES: usize = 2048;
/// Virtio-net header bytes preceding every frame in a
/// packet buffer (legacy, no mergeable buffers / MRG_RXBUF
/// is never negotiated, so the header is exactly 10 B).
pub const VIRTIO_NET_HEADER_BYTES: usize = 10;
/// The only virtio-net feature NW-02 negotiates:
/// VIRTIO_NET_F_MAC (bit 5), so the config-space MAC is
/// authoritative. Offloads (checksum/TSO/GSO), mergeable
/// RX buffers and control queue are rejected by omission.
pub const VIRTIO_NET_F_MAC: u32 = 1 << 5;
/// Baseline Buddy frames per queue. Each larger 512- or
/// 1024-entry queue needs eight frames instead. The
/// legacy layout at the device-provided queue size (256
/// in QEMU) needs descriptor page + avail page + used
/// page, so each queue claims one order-2 block exactly
/// like the NV-07 virtio-blk queue. This is the measured
/// correction to the design estimate of one frame per
/// queue, which assumed a small queue size.
pub const QUEUE_FRAMES_PER_QUEUE: u64 = 4;
/// Buddy frames retained for packet buffers: RX 8 x
/// 2048 B and TX 8 x 2048 B, two buffers per frame.
pub const BUFFER_FRAMES: u64 = 8;
/// Baseline retained DMA frames for the net device when
/// present (2 queues + buffers), audited exact in the
/// `[RT-NET-BASE]` record. Absent NIC claims none.
pub const DMA_FRAMES: u64 = 2 * QUEUE_FRAMES_PER_QUEUE + BUFFER_FRAMES;

/// One Ethernet MAC address.
pub type Mac = [u8; 6];
/// One IPv4 address, network byte order.
pub type Ipv4 = [u8; 4];

/// Why a frame, packet or datagram was dropped. The
/// string form is the stable class name the Python
/// mutation suite mirrors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropClass {
    /// Shorter than the layer header requires.
    Truncated,
    /// Longer than `MAX_FRAME_BYTES`.
    Oversize,
    /// Ethertype is neither ARP nor IPv4.
    Ethertype,
    /// Multicast/broadcast source MAC, or zero,
    /// multicast or broadcast source IPv4 address.
    BadSource,
    /// Destination MAC or IP is not this node.
    NotForUs,
    /// ARP htype/ptype/hlen/plen, multicast sender MAC
    /// or zero sender IP.
    ArpFields,
    /// ARP opcode is neither request nor reply.
    ArpOpcode,
    /// ARP sender claims our IP from another MAC.
    ArpConflict,
    /// IPv4 version is not 4.
    Ipv4Version,
    /// IPv4 IHL below the 20-byte minimum.
    Ipv4Ihl,
    /// IPv4 options present (IHL > 5).
    Ipv4Options,
    /// IPv4 MF set or fragment offset nonzero.
    Ipv4Fragment,
    /// IPv4 header checksum mismatch.
    Ipv4Checksum,
    /// IPv4 total length below 20 or past the frame.
    Ipv4Length,
    /// IPv4 TTL is zero.
    Ipv4Ttl,
    /// IPv4 protocol is not ICMP, TCP or UDP.
    Ipv4Protocol,
    /// ICMP type is neither echo reply nor request.
    IcmpType,
    /// ICMP code is nonzero.
    IcmpCode,
    /// ICMP checksum mismatch.
    IcmpChecksum,
    /// ICMP echo reply id/seq does not match the
    /// outstanding request.
    IcmpIdSeqMismatch,
    /// UDP length below 8 or past the datagram.
    UdpLength,
    /// UDP checksum mismatch (pseudo-header included).
    UdpChecksum,
    /// UDP source or destination port is zero.
    UdpPort,
    /// TCP data offset below 5 words or past segment.
    TcpOffset,
    /// TCP reserved/unsupported flag bits, or SYN+FIN.
    TcpFlags,
    /// TCP checksum mismatch (pseudo-header included).
    TcpChecksum,
    /// TCP source or destination port is zero.
    TcpPort,
    /// DHCP fixed fields, cookie, xid, chaddr,
    /// yiaddr, message type or option shape invalid.
    DhcpFields,
    /// DNS header, question or answer shape invalid.
    DnsFields,
}

impl DropClass {
    /// Every class, in declaration order; index base for
    /// `DropCounters`.
    pub const ALL: [Self; 29] = [
        Self::Truncated,
        Self::Oversize,
        Self::Ethertype,
        Self::BadSource,
        Self::NotForUs,
        Self::ArpFields,
        Self::ArpOpcode,
        Self::ArpConflict,
        Self::Ipv4Version,
        Self::Ipv4Ihl,
        Self::Ipv4Options,
        Self::Ipv4Fragment,
        Self::Ipv4Checksum,
        Self::Ipv4Length,
        Self::Ipv4Ttl,
        Self::Ipv4Protocol,
        Self::IcmpType,
        Self::IcmpCode,
        Self::IcmpChecksum,
        Self::IcmpIdSeqMismatch,
        Self::UdpLength,
        Self::UdpChecksum,
        Self::UdpPort,
        Self::TcpOffset,
        Self::TcpFlags,
        Self::TcpChecksum,
        Self::TcpPort,
        Self::DhcpFields,
        Self::DnsFields,
    ];

    /// Stable class name for records and fixtures.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Truncated => "truncated",
            Self::Oversize => "oversize",
            Self::Ethertype => "ethertype",
            Self::BadSource => "bad-source",
            Self::NotForUs => "not-for-us",
            Self::ArpFields => "arp-fields",
            Self::ArpOpcode => "arp-opcode",
            Self::ArpConflict => "arp-conflict",
            Self::Ipv4Version => "ipv4-version",
            Self::Ipv4Ihl => "ipv4-ihl",
            Self::Ipv4Options => "ipv4-options",
            Self::Ipv4Fragment => "ipv4-fragment",
            Self::Ipv4Checksum => "ipv4-checksum",
            Self::Ipv4Length => "ipv4-length",
            Self::Ipv4Ttl => "ipv4-ttl",
            Self::Ipv4Protocol => "ipv4-protocol",
            Self::IcmpType => "icmp-type",
            Self::IcmpCode => "icmp-code",
            Self::IcmpChecksum => "icmp-checksum",
            Self::IcmpIdSeqMismatch => "icmp-id-seq-mismatch",
            Self::UdpLength => "udp-length",
            Self::UdpChecksum => "udp-checksum",
            Self::UdpPort => "udp-port",
            Self::TcpOffset => "tcp-offset",
            Self::TcpFlags => "tcp-flags",
            Self::TcpChecksum => "tcp-checksum",
            Self::TcpPort => "tcp-port",
            Self::DhcpFields => "dhcp-fields",
            Self::DnsFields => "dns-fields",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// Exact per-class drop accounting. A flood degrades to
/// counters, never to unbounded state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropCounters {
    counts: [u64; DropClass::ALL.len()],
}

impl Default for DropCounters {
    fn default() -> Self {
        Self::new()
    }
}

impl DropCounters {
    pub const fn new() -> Self {
        Self {
            counts: [0; DropClass::ALL.len()],
        }
    }

    /// Record one dropped frame of `class`.
    pub fn record(&mut self, class: DropClass) {
        self.counts[class.index()] += 1;
    }

    /// Drops recorded for one class.
    pub fn get(&self, class: DropClass) -> u64 {
        self.counts[class.index()]
    }

    /// Drops recorded across every class.
    pub fn total(&self) -> u64 {
        self.counts.iter().sum()
    }
}

/// Internet checksum (RFC 1071) over `bytes`, returned
/// in host order ready to store big-endian. Odd lengths
/// are padded with a zero byte, per the RFC.
pub fn internet_checksum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut chunks = bytes.chunks_exact(2);
    for pair in &mut chunks {
        sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
    }
    if let [last] = chunks.remainder() {
        sum += u32::from(*last) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// True when `bytes`, checksum field included, folds to
/// zero: the standard receive-side verification.
fn checksum_verifies(bytes: &[u8]) -> bool {
    internet_checksum(bytes) == 0
}

/// True for a broadcast or multicast MAC (group bit).
pub const fn mac_is_group(mac: &Mac) -> bool {
    mac[0] & 0x01 != 0
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
}

/// One parsed ARP packet (Ethernet/IPv4 only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArpPacket {
    pub opcode: u16,
    pub sender_mac: Mac,
    pub sender_ip: Ipv4,
    pub target_mac: Mac,
    pub target_ip: Ipv4,
}

impl ArpPacket {
    /// Gratuitous ARP: sender announces its own address.
    pub fn is_gratuitous(&self) -> bool {
        self.sender_ip == self.target_ip
    }
}

/// One parsed IPv4 packet; `payload` is bounded by the
/// total length, so Ethernet padding never leaks in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ipv4Packet<'a> {
    pub src: Ipv4,
    pub dst: Ipv4,
    pub protocol: u8,
    pub ttl: u8,
    pub identification: u16,
    pub payload: &'a [u8],
}

/// One parsed frame, dispatched by ethertype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParsedFrame<'a> {
    Arp {
        src_mac: Mac,
        packet: ArpPacket,
    },
    Ipv4 {
        src_mac: Mac,
        packet: Ipv4Packet<'a>,
    },
}

/// Parse and class-check one received Ethernet II frame
/// addressed to this node (`our_mac`, `our_ip`).
pub fn parse_frame<'a>(
    frame: &'a [u8],
    our_mac: &Mac,
    our_ip: &Ipv4,
) -> Result<ParsedFrame<'a>, DropClass> {
    if frame.len() < ETH_HEADER_BYTES {
        return Err(DropClass::Truncated);
    }
    if frame.len() > MAX_FRAME_BYTES {
        return Err(DropClass::Oversize);
    }
    let ethertype = read_u16(frame, 12);
    if ethertype != ETHERTYPE_ARP && ethertype != ETHERTYPE_IPV4 {
        return Err(DropClass::Ethertype);
    }
    let mut dst_mac = [0u8; 6];
    dst_mac.copy_from_slice(&frame[0..6]);
    let mut src_mac = [0u8; 6];
    src_mac.copy_from_slice(&frame[6..12]);
    if mac_is_group(&src_mac) {
        return Err(DropClass::BadSource);
    }
    if dst_mac != *our_mac && !(mac_is_group(&dst_mac) && ethertype == ETHERTYPE_ARP) {
        return Err(DropClass::NotForUs);
    }
    let payload = &frame[ETH_HEADER_BYTES..];
    if ethertype == ETHERTYPE_ARP {
        Ok(ParsedFrame::Arp {
            src_mac,
            packet: parse_arp(payload, our_mac, our_ip)?,
        })
    } else {
        Ok(ParsedFrame::Ipv4 {
            src_mac,
            packet: parse_ipv4(payload, our_ip)?,
        })
    }
}

/// Parse one ARP packet payload (see module docs for
/// the fixed check order).
pub fn parse_arp(payload: &[u8], our_mac: &Mac, our_ip: &Ipv4) -> Result<ArpPacket, DropClass> {
    if payload.len() < ARP_PACKET_BYTES {
        return Err(DropClass::Truncated);
    }
    let mut sender_mac = [0u8; 6];
    sender_mac.copy_from_slice(&payload[8..14]);
    let mut sender_ip = [0u8; 4];
    sender_ip.copy_from_slice(&payload[14..18]);
    if read_u16(payload, 0) != 1
        || read_u16(payload, 2) != ETHERTYPE_IPV4
        || payload[4] != 6
        || payload[5] != 4
        || mac_is_group(&sender_mac)
        || sender_ip == [0, 0, 0, 0]
    {
        return Err(DropClass::ArpFields);
    }
    let opcode = read_u16(payload, 6);
    if opcode != ARP_OP_REQUEST && opcode != ARP_OP_REPLY {
        return Err(DropClass::ArpOpcode);
    }
    let mut target_mac = [0u8; 6];
    target_mac.copy_from_slice(&payload[18..24]);
    let mut target_ip = [0u8; 4];
    target_ip.copy_from_slice(&payload[24..28]);
    if sender_ip == *our_ip && sender_mac != *our_mac {
        return Err(DropClass::ArpConflict);
    }
    let packet = ArpPacket {
        opcode,
        sender_mac,
        sender_ip,
        target_mac,
        target_ip,
    };
    if target_ip != *our_ip && !packet.is_gratuitous() {
        return Err(DropClass::NotForUs);
    }
    Ok(packet)
}

/// Parse one IPv4 packet payload (see module docs for
/// the fixed check order).
pub fn parse_ipv4<'a>(payload: &'a [u8], our_ip: &Ipv4) -> Result<Ipv4Packet<'a>, DropClass> {
    if payload.len() < IPV4_HEADER_BYTES {
        return Err(DropClass::Truncated);
    }
    if payload[0] >> 4 != 4 {
        return Err(DropClass::Ipv4Version);
    }
    let ihl = payload[0] & 0x0f;
    if ihl < 5 {
        return Err(DropClass::Ipv4Ihl);
    }
    if ihl > 5 {
        return Err(DropClass::Ipv4Options);
    }
    let flags_fragment = read_u16(payload, 6);
    if flags_fragment & 0x2000 != 0 || flags_fragment & 0x1fff != 0 {
        return Err(DropClass::Ipv4Fragment);
    }
    if !checksum_verifies(&payload[..IPV4_HEADER_BYTES]) {
        return Err(DropClass::Ipv4Checksum);
    }
    let total_length = usize::from(read_u16(payload, 2));
    if total_length < IPV4_HEADER_BYTES || total_length > payload.len() {
        return Err(DropClass::Ipv4Length);
    }
    let ttl = payload[8];
    if ttl == 0 {
        return Err(DropClass::Ipv4Ttl);
    }
    let protocol = payload[9];
    if protocol != IP_PROTO_ICMP && protocol != IP_PROTO_TCP && protocol != IP_PROTO_UDP {
        return Err(DropClass::Ipv4Protocol);
    }
    let mut src = [0u8; 4];
    src.copy_from_slice(&payload[12..16]);
    let mut dst = [0u8; 4];
    dst.copy_from_slice(&payload[16..20]);
    if dst != *our_ip {
        return Err(DropClass::NotForUs);
    }
    if src == [0, 0, 0, 0] || src[0] >= 224 || src == [255, 255, 255, 255] {
        return Err(DropClass::BadSource);
    }
    Ok(Ipv4Packet {
        src,
        dst,
        protocol,
        ttl,
        identification: read_u16(payload, 4),
        payload: &payload[IPV4_HEADER_BYTES..total_length],
    })
}

/// One parsed ICMP echo message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IcmpEcho<'a> {
    /// `ICMP_ECHO_REQUEST` or `ICMP_ECHO_REPLY`.
    pub kind: u8,
    pub identifier: u16,
    pub sequence: u16,
    pub payload: &'a [u8],
}

/// Parse one ICMP echo message (see module docs for the
/// fixed check order).
pub fn parse_icmp_echo(payload: &[u8]) -> Result<IcmpEcho<'_>, DropClass> {
    if payload.len() < ICMP_HEADER_BYTES {
        return Err(DropClass::Truncated);
    }
    let kind = payload[0];
    if kind != ICMP_ECHO_REPLY && kind != ICMP_ECHO_REQUEST {
        return Err(DropClass::IcmpType);
    }
    if payload[1] != 0 {
        return Err(DropClass::IcmpCode);
    }
    if !checksum_verifies(payload) {
        return Err(DropClass::IcmpChecksum);
    }
    Ok(IcmpEcho {
        kind,
        identifier: read_u16(payload, 4),
        sequence: read_u16(payload, 6),
        payload: &payload[ICMP_HEADER_BYTES..],
    })
}

/// Match an echo reply against the outstanding request:
/// kind, identifier and sequence must match exactly.
pub fn match_echo_reply(
    reply: &IcmpEcho<'_>,
    identifier: u16,
    sequence: u16,
) -> Result<(), DropClass> {
    if reply.kind != ICMP_ECHO_REPLY || reply.identifier != identifier || reply.sequence != sequence
    {
        return Err(DropClass::IcmpIdSeqMismatch);
    }
    Ok(())
}

/// One parsed UDP datagram.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UdpDatagram<'a> {
    pub src_port: u16,
    pub dst_port: u16,
    /// True when the sender used the RFC 768 zero
    /// checksum ("no checksum"); accepted, but recorded
    /// so the service can count it.
    pub zero_checksum: bool,
    pub payload: &'a [u8],
}

/// UDP checksum over pseudo-header, header and payload,
/// with the checksum field of `datagram` taken as zero.
/// A computed zero is returned as `0xffff`, per RFC 768,
/// so a built datagram never carries the zero sentinel.
pub fn udp_checksum(src: &Ipv4, dst: &Ipv4, datagram: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    for pair in src.chunks_exact(2).chain(dst.chunks_exact(2)) {
        sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
    }
    sum += u32::from(IP_PROTO_UDP);
    sum += datagram.len() as u32;
    let mut chunks = datagram.chunks_exact(2);
    for (index, pair) in (&mut chunks).enumerate() {
        // Bytes 6..8 are the checksum field itself.
        if index != 3 {
            sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
        }
    }
    if let [last] = chunks.remainder() {
        sum += u32::from(*last) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    let checksum = !(sum as u16);
    if checksum == 0 {
        0xffff
    } else {
        checksum
    }
}

/// Parse one UDP datagram inside an IPv4 packet from
/// `src` to `dst` (see module docs for the fixed check
/// order).
pub fn parse_udp<'a>(
    src: &Ipv4,
    dst: &Ipv4,
    payload: &'a [u8],
) -> Result<UdpDatagram<'a>, DropClass> {
    if payload.len() < UDP_HEADER_BYTES {
        return Err(DropClass::Truncated);
    }
    let length = usize::from(read_u16(payload, 4));
    if length < UDP_HEADER_BYTES || length > payload.len() {
        return Err(DropClass::UdpLength);
    }
    let datagram = &payload[..length];
    let stored = read_u16(datagram, 6);
    let zero_checksum = stored == 0;
    if !zero_checksum && stored != udp_checksum(src, dst, datagram) {
        return Err(DropClass::UdpChecksum);
    }
    let src_port = read_u16(datagram, 0);
    let dst_port = read_u16(datagram, 2);
    if src_port == 0 || dst_port == 0 {
        return Err(DropClass::UdpPort);
    }
    Ok(UdpDatagram {
        src_port,
        dst_port,
        zero_checksum,
        payload: &datagram[UDP_HEADER_BYTES..],
    })
}

/// One parsed TCP segment (NET-02, ADR-129).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcpSegment<'a> {
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    /// FIN/SYN/RST/PSH/ACK bits only (parse rejects
    /// every other flag bit).
    pub flags: u8,
    pub window: u16,
    /// MSS option value when present and well-formed.
    pub mss: Option<u16>,
    pub payload: &'a [u8],
}

/// TCP checksum over pseudo-header and segment, with
/// the checksum field of `segment` taken as zero. A
/// computed zero is returned as `0xffff` so a built
/// segment never carries the invalid zero value.
pub fn tcp_checksum(src: &Ipv4, dst: &Ipv4, segment: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    for pair in src.chunks_exact(2).chain(dst.chunks_exact(2)) {
        sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
    }
    sum += u32::from(IP_PROTO_TCP);
    sum += segment.len() as u32;
    let mut chunks = segment.chunks_exact(2);
    for (index, pair) in (&mut chunks).enumerate() {
        // Bytes 16..18 are the checksum field itself.
        if index != 8 {
            sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
        }
    }
    if let [last] = chunks.remainder() {
        sum += u32::from(*last) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    let checksum = !(sum as u16);
    if checksum == 0 {
        0xffff
    } else {
        checksum
    }
}

/// Parse one TCP segment inside an IPv4 packet from
/// `src` to `dst` (fixed check order: truncated,
/// offset, flags, checksum, port).
pub fn parse_tcp<'a>(
    src: &Ipv4,
    dst: &Ipv4,
    payload: &'a [u8],
) -> Result<TcpSegment<'a>, DropClass> {
    if payload.len() < TCP_HEADER_BYTES {
        return Err(DropClass::Truncated);
    }
    let header_len = usize::from(payload[12] >> 4) * 4;
    if header_len < TCP_HEADER_BYTES || header_len > payload.len() {
        return Err(DropClass::TcpOffset);
    }
    // Reserved bits and NS/ECE/CWR/URG are outside the
    // bounded NET-02 profile; SYN+FIN is contradictory.
    let flags = payload[13];
    if payload[12] & 0x0e != 0
        || flags & 0xe0 != 0
        || flags & TCP_FLAG_SYN != 0 && flags & TCP_FLAG_FIN != 0
    {
        return Err(DropClass::TcpFlags);
    }
    let stored = read_u16(payload, 16);
    if stored == 0 || stored != tcp_checksum(src, dst, payload) {
        return Err(DropClass::TcpChecksum);
    }
    let src_port = read_u16(payload, 0);
    let dst_port = read_u16(payload, 2);
    if src_port == 0 || dst_port == 0 {
        return Err(DropClass::TcpPort);
    }
    // MSS option scan: malformed options end the scan
    // (the segment itself already verified); only a
    // well-formed MSS is reported.
    let mut mss = None;
    let mut at = TCP_HEADER_BYTES;
    while at < header_len {
        match payload[at] {
            0 => break,
            1 => at += 1,
            kind => {
                if at + 1 >= header_len {
                    break;
                }
                let opt_len = usize::from(payload[at + 1]);
                if opt_len < 2 || at + opt_len > header_len {
                    break;
                }
                if kind == 2 && opt_len == 4 {
                    mss = Some(read_u16(payload, at + 2));
                }
                at += opt_len;
            }
        }
    }
    Ok(TcpSegment {
        src_port,
        dst_port,
        seq: u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]),
        ack: u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]]),
        flags,
        window: read_u16(payload, 14),
        mss,
        payload: &payload[header_len..],
    })
}

/// Wrapping TCP sequence comparison: `a` is strictly
/// before `b` in sequence space (RFC 1982 serial
/// arithmetic, valid within half the space).
pub const fn tcp_seq_lt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

/// Build one TCP frame into `out`; returns the frame
/// length. A SYN segment carries the MSS option.
#[allow(clippy::too_many_arguments)]
pub fn build_tcp_frame(
    dst_mac: &Mac,
    src_mac: &Mac,
    src: &Ipv4,
    dst: &Ipv4,
    segment: &TcpSegment<'_>,
    out: &mut [u8],
) -> Result<usize, BuildError> {
    if segment.src_port == 0 || segment.dst_port == 0 {
        return Err(BuildError::BadPort);
    }
    let syn = segment.flags & TCP_FLAG_SYN != 0;
    let header_len = if syn {
        TCP_HEADER_BYTES + 4
    } else {
        TCP_HEADER_BYTES
    };
    if segment.payload.len() > MTU_BYTES - IPV4_HEADER_BYTES - header_len {
        return Err(BuildError::PayloadTooLarge);
    }
    let mut bytes = [0u8; MTU_BYTES - IPV4_HEADER_BYTES];
    let segment_len = header_len + segment.payload.len();
    write_u16(&mut bytes, 0, segment.src_port);
    write_u16(&mut bytes, 2, segment.dst_port);
    bytes[4..8].copy_from_slice(&segment.seq.to_be_bytes());
    bytes[8..12].copy_from_slice(&segment.ack.to_be_bytes());
    bytes[12] = ((header_len / 4) as u8) << 4;
    bytes[13] = segment.flags;
    write_u16(&mut bytes, 14, segment.window);
    if syn {
        bytes[20] = 2;
        bytes[21] = 4;
        write_u16(&mut bytes, 22, TCP_MSS_BYTES);
    }
    bytes[header_len..segment_len].copy_from_slice(segment.payload);
    let checksum = tcp_checksum(src, dst, &bytes[..segment_len]);
    write_u16(&mut bytes, 16, checksum);
    build_ipv4_frame(
        dst_mac,
        src_mac,
        src,
        dst,
        IP_PROTO_TCP,
        0,
        &bytes[..segment_len],
        out,
    )
}

/// One DHCP lease as offered/acked to this node
/// (NET-03, ADR-130). Zero fields mean the server
/// did not supply that option; the caller keeps its
/// previous/default value for those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DhcpLease {
    pub message_type: u8,
    pub address: Ipv4,
    pub mask: Ipv4,
    pub gateway: Ipv4,
    pub dns: Ipv4,
    pub server: Ipv4,
    pub lease_secs: u32,
}

/// Parse one DHCP server message (Offer/Ack/Nak)
/// addressed to `mac` under transaction `xid`.
/// Fixed check order: truncated, then fields. The
/// option walk is bounded by the payload; pad/end
/// options and unknown options are skipped, a
/// malformed option length is a fields drop.
pub fn parse_dhcp_reply(payload: &[u8], xid: u32, mac: &Mac) -> Result<DhcpLease, DropClass> {
    if payload.len() < DHCP_FIXED_BYTES {
        return Err(DropClass::Truncated);
    }
    if payload[0] != 2
        || payload[1] != 1
        || payload[2] != 6
        || payload[4..8] != xid.to_be_bytes()
        || payload[28..34] != *mac
        || payload[236..240] != [99, 130, 83, 99]
    {
        return Err(DropClass::DhcpFields);
    }
    let address: Ipv4 = payload[16..20].try_into().unwrap();
    let mut lease = DhcpLease {
        message_type: 0,
        address,
        mask: [0; 4],
        gateway: [0; 4],
        dns: [0; 4],
        server: [0; 4],
        lease_secs: 0,
    };
    let mut at = DHCP_FIXED_BYTES;
    while at < payload.len() {
        let code = payload[at];
        if code == 0 {
            at += 1;
            continue;
        }
        if code == 255 {
            break;
        }
        if at + 1 >= payload.len() {
            return Err(DropClass::DhcpFields);
        }
        let len = usize::from(payload[at + 1]);
        if at + 2 + len > payload.len() {
            return Err(DropClass::DhcpFields);
        }
        let value = &payload[at + 2..at + 2 + len];
        match code {
            53 if len == 1 => lease.message_type = value[0],
            1 if len >= 4 => lease.mask = value[..4].try_into().unwrap(),
            3 if len >= 4 => lease.gateway = value[..4].try_into().unwrap(),
            6 if len >= 4 => lease.dns = value[..4].try_into().unwrap(),
            51 if len == 4 => {
                lease.lease_secs = u32::from_be_bytes(value.try_into().unwrap());
            }
            54 if len >= 4 => lease.server = value[..4].try_into().unwrap(),
            _ => {}
        }
        at += 2 + len;
    }
    if !matches!(lease.message_type, DHCP_OFFER | DHCP_ACK | DHCP_NAK)
        || (lease.message_type != DHCP_NAK
            && (address == [0; 4] || address[0] == 0 || address[0] >= 224))
    {
        return Err(DropClass::DhcpFields);
    }
    Ok(lease)
}

/// Build one DHCP client message (Discover when
/// `requested` is zero, Request otherwise) into
/// `out`; returns the message length (300 bytes,
/// the BOOTP minimum many servers expect). The
/// broadcast flag is set: before a lease the node
/// has no unicast address a server can rely on.
pub fn build_dhcp_message(
    message_type: u8,
    xid: u32,
    mac: &Mac,
    requested: &Ipv4,
    server: &Ipv4,
    out: &mut [u8],
) -> Result<usize, BuildError> {
    const LEN: usize = 300;
    if out.len() < LEN {
        return Err(BuildError::BufferTooSmall);
    }
    out[..LEN].fill(0);
    out[0] = 1; // BOOTREQUEST
    out[1] = 1; // Ethernet
    out[2] = 6;
    out[4..8].copy_from_slice(&xid.to_be_bytes());
    out[10] = 0x80; // broadcast flag
    out[28..34].copy_from_slice(mac);
    out[236..240].copy_from_slice(&[99, 130, 83, 99]);
    let mut at = DHCP_FIXED_BYTES;
    let mut option = |out: &mut [u8], code: u8, value: &[u8]| {
        out[at] = code;
        out[at + 1] = value.len() as u8;
        out[at + 2..at + 2 + value.len()].copy_from_slice(value);
        at += 2 + value.len();
    };
    option(out, 53, &[message_type]);
    if *requested != [0; 4] {
        option(out, 50, requested);
    }
    if *server != [0; 4] {
        option(out, 54, server);
    }
    // Parameter request list: mask, router, DNS,
    // lease time.
    option(out, 55, &[1, 3, 6, 51]);
    out[at] = 255;
    Ok(LEN)
}

/// Validate a DNS hostname for the resolver: the
/// operator shape (lowercase labels, see
/// `dns_name` in the operator model), duplicated
/// here so the net model stays standalone.
pub fn dns_name_is_valid(name: &[u8]) -> bool {
    if name.is_empty() || name.len() > 63 {
        return false;
    }
    name.split(|&byte| byte == b'.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.first() != Some(&b'-')
            && label.last() != Some(&b'-')
            && label
                .iter()
                .all(|&byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

/// Build one DNS A-record query for `name` under
/// transaction `id` (recursion desired, one
/// question) into `out`; returns the length.
pub fn build_dns_query(id: u16, name: &[u8], out: &mut [u8]) -> Result<usize, BuildError> {
    if !dns_name_is_valid(name) {
        return Err(BuildError::BadPort);
    }
    let len = 12 + name.len() + 2 + 4;
    if out.len() < len {
        return Err(BuildError::BufferTooSmall);
    }
    out[..len].fill(0);
    write_u16(out, 0, id);
    write_u16(out, 2, 0x0100); // RD
    write_u16(out, 4, 1); // QDCOUNT
    let mut at = 12;
    for label in name.split(|&byte| byte == b'.') {
        out[at] = label.len() as u8;
        out[at + 1..at + 1 + label.len()].copy_from_slice(label);
        at += 1 + label.len();
    }
    out[at] = 0;
    write_u16(out, at + 1, DNS_TYPE_A);
    write_u16(out, at + 3, DNS_CLASS_IN);
    Ok(len)
}

/// Skip one DNS name at `at` (labels or one
/// compression pointer; pointers are not followed,
/// they only need their two bytes skipped).
/// Returns the offset just past the name.
fn skip_dns_name(payload: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = *payload.get(at)?;
        if len == 0 {
            return Some(at + 1);
        }
        if len & 0xc0 == 0xc0 {
            // Pointer: second byte must exist and the
            // target must stay inside the message.
            let target = (usize::from(len & 0x3f) << 8) | usize::from(*payload.get(at + 1)?);
            if target >= payload.len() {
                return None;
            }
            return Some(at + 2);
        }
        if len & 0xc0 != 0 || at + 1 + usize::from(len) > payload.len() {
            return None;
        }
        at += 1 + usize::from(len);
    }
}

/// Parse one DNS response for transaction `id` and
/// return the first A record. `Ok(None)` is a
/// well-formed response with no A answer (NXDOMAIN
/// or empty answer section): a classed negative,
/// not a drop. Malformed shapes are `DnsFields`.
pub fn parse_dns_a_response(payload: &[u8], id: u16) -> Result<Option<Ipv4>, DropClass> {
    if payload.len() < 12 {
        return Err(DropClass::Truncated);
    }
    let flags = read_u16(payload, 2);
    if read_u16(payload, 0) != id || flags & 0x8000 == 0 || flags & 0x7800 != 0 {
        return Err(DropClass::DnsFields);
    }
    let rcode = flags & 0x000f;
    let questions = usize::from(read_u16(payload, 4));
    let answers = usize::from(read_u16(payload, 6));
    if questions > 1 || answers > 16 {
        return Err(DropClass::DnsFields);
    }
    let mut at = 12;
    for _ in 0..questions {
        at = skip_dns_name(payload, at).ok_or(DropClass::DnsFields)?;
        if at + 4 > payload.len() {
            return Err(DropClass::DnsFields);
        }
        at += 4;
    }
    if rcode != 0 {
        return Ok(None);
    }
    for _ in 0..answers {
        at = skip_dns_name(payload, at).ok_or(DropClass::DnsFields)?;
        if at + 10 > payload.len() {
            return Err(DropClass::DnsFields);
        }
        let kind = read_u16(payload, at);
        let class = read_u16(payload, at + 2);
        let rdlen = usize::from(read_u16(payload, at + 8));
        if at + 10 + rdlen > payload.len() {
            return Err(DropClass::DnsFields);
        }
        if kind == DNS_TYPE_A && class == DNS_CLASS_IN && rdlen == 4 {
            return Ok(Some(payload[at + 10..at + 14].try_into().unwrap()));
        }
        at += 10 + rdlen;
    }
    Ok(None)
}

/// Why a frame could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// Output buffer is smaller than the frame.
    BufferTooSmall,
    /// Payload exceeds the MTU for its layer.
    PayloadTooLarge,
    /// UDP source or destination port is zero.
    BadPort,
}

/// Build one Ethernet II frame into `out`; returns the
/// frame length.
pub fn build_ethernet(
    dst_mac: &Mac,
    src_mac: &Mac,
    ethertype: u16,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, BuildError> {
    if payload.len() > MTU_BYTES {
        return Err(BuildError::PayloadTooLarge);
    }
    let total = ETH_HEADER_BYTES + payload.len();
    if out.len() < total {
        return Err(BuildError::BufferTooSmall);
    }
    out[0..6].copy_from_slice(dst_mac);
    out[6..12].copy_from_slice(src_mac);
    write_u16(out, 12, ethertype);
    out[ETH_HEADER_BYTES..total].copy_from_slice(payload);
    Ok(total)
}

/// Build one ARP frame (request, reply or gratuitous,
/// per the fields) into `out`; returns the frame length.
pub fn build_arp_frame(
    dst_mac: &Mac,
    packet: &ArpPacket,
    out: &mut [u8],
) -> Result<usize, BuildError> {
    let mut payload = [0u8; ARP_PACKET_BYTES];
    write_u16(&mut payload, 0, 1);
    write_u16(&mut payload, 2, ETHERTYPE_IPV4);
    payload[4] = 6;
    payload[5] = 4;
    write_u16(&mut payload, 6, packet.opcode);
    payload[8..14].copy_from_slice(&packet.sender_mac);
    payload[14..18].copy_from_slice(&packet.sender_ip);
    payload[18..24].copy_from_slice(&packet.target_mac);
    payload[24..28].copy_from_slice(&packet.target_ip);
    build_ethernet(dst_mac, &packet.sender_mac, ETHERTYPE_ARP, &payload, out)
}

/// Build the ARP reply answering `request` from this
/// node, into `out`; returns the frame length.
pub fn build_arp_reply(
    request: &ArpPacket,
    our_mac: &Mac,
    our_ip: &Ipv4,
    out: &mut [u8],
) -> Result<usize, BuildError> {
    let reply = ArpPacket {
        opcode: ARP_OP_REPLY,
        sender_mac: *our_mac,
        sender_ip: *our_ip,
        target_mac: request.sender_mac,
        target_ip: request.sender_ip,
    };
    build_arp_frame(&request.sender_mac, &reply, out)
}

/// Build one IPv4 frame into `out`: version 4, IHL 5,
/// DF set, no fragmentation, TTL `IPV4_TTL`, header
/// checksum computed. Returns the frame length.
#[allow(clippy::too_many_arguments)]
pub fn build_ipv4_frame(
    dst_mac: &Mac,
    src_mac: &Mac,
    src: &Ipv4,
    dst: &Ipv4,
    protocol: u8,
    identification: u16,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, BuildError> {
    if payload.len() > MTU_BYTES - IPV4_HEADER_BYTES {
        return Err(BuildError::PayloadTooLarge);
    }
    let total = ETH_HEADER_BYTES + IPV4_HEADER_BYTES + payload.len();
    if out.len() < total {
        return Err(BuildError::BufferTooSmall);
    }
    let header = ETH_HEADER_BYTES;
    out[header] = 0x45;
    out[header + 1] = 0;
    write_u16(out, header + 2, (IPV4_HEADER_BYTES + payload.len()) as u16);
    write_u16(out, header + 4, identification);
    write_u16(out, header + 6, 0x4000); // DF, offset 0.
    out[header + 8] = IPV4_TTL;
    out[header + 9] = protocol;
    write_u16(out, header + 10, 0);
    out[header + 12..header + 16].copy_from_slice(src);
    out[header + 16..header + 20].copy_from_slice(dst);
    let checksum = internet_checksum(&out[header..header + IPV4_HEADER_BYTES]);
    write_u16(out, header + 10, checksum);
    out[header + IPV4_HEADER_BYTES..total].copy_from_slice(payload);
    // Ethernet header last: build_ethernet would need a
    // second copy of the packet, so write it in place.
    out[0..6].copy_from_slice(dst_mac);
    out[6..12].copy_from_slice(src_mac);
    write_u16(out, 12, ETHERTYPE_IPV4);
    Ok(total)
}

/// Build one ICMP echo frame (request or reply) into
/// `out`; returns the frame length.
#[allow(clippy::too_many_arguments)]
pub fn build_icmp_echo_frame(
    dst_mac: &Mac,
    src_mac: &Mac,
    src: &Ipv4,
    dst: &Ipv4,
    kind: u8,
    identifier: u16,
    sequence: u16,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, BuildError> {
    if payload.len() > MTU_BYTES - IPV4_HEADER_BYTES - ICMP_HEADER_BYTES {
        return Err(BuildError::PayloadTooLarge);
    }
    let mut message = [0u8; MTU_BYTES - IPV4_HEADER_BYTES];
    let message_len = ICMP_HEADER_BYTES + payload.len();
    message[0] = kind;
    message[1] = 0;
    write_u16(&mut message, 4, identifier);
    write_u16(&mut message, 6, sequence);
    message[ICMP_HEADER_BYTES..message_len].copy_from_slice(payload);
    let checksum = internet_checksum(&message[..message_len]);
    write_u16(&mut message, 2, checksum);
    build_ipv4_frame(
        dst_mac,
        src_mac,
        src,
        dst,
        IP_PROTO_ICMP,
        sequence,
        &message[..message_len],
        out,
    )
}

/// Build one UDP frame into `out` with the pseudo-header
/// checksum computed (never the zero sentinel); returns
/// the frame length.
#[allow(clippy::too_many_arguments)]
pub fn build_udp_frame(
    dst_mac: &Mac,
    src_mac: &Mac,
    src: &Ipv4,
    dst: &Ipv4,
    src_port: u16,
    dst_port: u16,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, BuildError> {
    if src_port == 0 || dst_port == 0 {
        return Err(BuildError::BadPort);
    }
    if payload.len() > MTU_BYTES - IPV4_HEADER_BYTES - UDP_HEADER_BYTES {
        return Err(BuildError::PayloadTooLarge);
    }
    let mut datagram = [0u8; MTU_BYTES - IPV4_HEADER_BYTES];
    let datagram_len = UDP_HEADER_BYTES + payload.len();
    write_u16(&mut datagram, 0, src_port);
    write_u16(&mut datagram, 2, dst_port);
    write_u16(&mut datagram, 4, datagram_len as u16);
    datagram[UDP_HEADER_BYTES..datagram_len].copy_from_slice(payload);
    let checksum = udp_checksum(src, dst, &datagram[..datagram_len]);
    write_u16(&mut datagram, 6, checksum);
    build_ipv4_frame(
        dst_mac,
        src_mac,
        src,
        dst,
        IP_PROTO_UDP,
        0,
        &datagram[..datagram_len],
        out,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ArpEntry {
    ip: Ipv4,
    mac: Mac,
    inserted_tick: u64,
}

/// Bounded ARP cache: 4 entries, tick timeout, exact
/// accounting. Learning is last-reply-wins and is not a
/// security property (see module docs); the conflict
/// class in `parse_arp` only protects our own address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArpCache {
    entries: [Option<ArpEntry>; ARP_CACHE_ENTRIES],
    inserts: u64,
    updates: u64,
    evictions: u64,
    expirations: u64,
    hits: u64,
    misses: u64,
}

impl Default for ArpCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ArpCache {
    pub const fn new() -> Self {
        Self {
            entries: [None; ARP_CACHE_ENTRIES],
            inserts: 0,
            updates: 0,
            evictions: 0,
            expirations: 0,
            hits: 0,
            misses: 0,
        }
    }

    fn expired(entry: &ArpEntry, now_tick: u64) -> bool {
        now_tick.wrapping_sub(entry.inserted_tick) > ARP_TIMEOUT_TICKS
    }

    /// Learn `ip -> mac` at `now_tick`: refresh an
    /// existing entry, take a free (or expired) slot, or
    /// evict the oldest entry (ties: lowest index).
    pub fn learn(&mut self, ip: Ipv4, mac: Mac, now_tick: u64) {
        for slot in &mut self.entries {
            if let Some(entry) = slot {
                if entry.ip == ip {
                    entry.mac = mac;
                    entry.inserted_tick = now_tick;
                    self.updates += 1;
                    return;
                }
            }
        }
        let mut victim: Option<usize> = None;
        let mut oldest_age = 0u64;
        for (index, slot) in self.entries.iter().enumerate() {
            match slot {
                None => {
                    victim = Some(index);
                    break;
                }
                Some(entry) if Self::expired(entry, now_tick) => {
                    victim = Some(index);
                    self.expirations += 1;
                    break;
                }
                Some(entry) => {
                    let age = now_tick.wrapping_sub(entry.inserted_tick);
                    if victim.is_none() || age > oldest_age {
                        victim = Some(index);
                        oldest_age = age;
                    }
                }
            }
        }
        let index = victim.expect("cache has entries");
        if self.entries[index].is_some() && !Self::expired(&self.entries[index].unwrap(), now_tick)
        {
            self.evictions += 1;
        }
        self.entries[index] = Some(ArpEntry {
            ip,
            mac,
            inserted_tick: now_tick,
        });
        self.inserts += 1;
    }

    /// Resolve `ip` at `now_tick`; an expired entry is
    /// cleared and counted, then reported as a miss.
    pub fn lookup(&mut self, ip: &Ipv4, now_tick: u64) -> Option<Mac> {
        for slot in &mut self.entries {
            if let Some(entry) = *slot {
                if entry.ip == *ip {
                    if Self::expired(&entry, now_tick) {
                        *slot = None;
                        self.expirations += 1;
                        self.misses += 1;
                        return None;
                    }
                    self.hits += 1;
                    return Some(entry.mac);
                }
            }
        }
        self.misses += 1;
        None
    }

    /// Live entries at `now_tick` (expired ones excluded
    /// but not cleared; clearing is `lookup`/`learn`).
    pub fn live_entries(&self, now_tick: u64) -> usize {
        self.entries
            .iter()
            .filter(|slot| matches!(slot, Some(entry) if !Self::expired(entry, now_tick)))
            .count()
    }

    pub fn inserts(&self) -> u64 {
        self.inserts
    }

    pub fn updates(&self) -> u64 {
        self.updates
    }

    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    pub fn expirations(&self) -> u64 {
        self.expirations
    }

    pub fn hits(&self) -> u64 {
        self.hits
    }

    pub fn misses(&self) -> u64 {
        self.misses
    }
}

/// Packet-buffer ownership states. RX cycle:
/// `Free -> DeviceOwned` (posted) `-> Filled` (device
/// wrote a frame) `-> CopiedOut` (service copied it)
/// `-> Free` (released for reposting); a classed drop
/// goes `Filled -> Free` directly. TX mirror:
/// `Free -> CopiedIn` (service filled it) `->`
/// `DeviceOwned` (submitted) `-> Free` (completion).
/// No other transition is legal: no double-post, no
/// use-after-complete, no release of a device-owned
/// buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferState {
    Free,
    DeviceOwned,
    Filled,
    CopiedOut,
    CopiedIn,
}

/// One rejected ownership transition; the buffer state
/// is unchanged when this is returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionError {
    pub from: BufferState,
    /// Name of the attempted operation.
    pub attempted: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BufferSlot {
    state: BufferState,
    /// Frame length while `Filled`/`CopiedIn`/
    /// `DeviceOwned` (TX); 0 otherwise.
    len: usize,
    /// Completed cycles of this buffer; increments on
    /// every return to `Free` from a finished cycle, so
    /// wrap/reuse is exact and auditable.
    generation: u64,
}

impl BufferSlot {
    const EMPTY: Self = Self {
        state: BufferState::Free,
        len: 0,
        generation: 0,
    };
}

/// Fixed RX/TX packet-buffer pool ownership model. The
/// kernel device adapter (NW-02) owns the DMA frames;
/// this core decides which transitions are legal and
/// keeps exact counters. Buffers are never reclaimed
/// while device-owned, and service death does not free
/// them: restart re-posts from the state recorded here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferPool {
    rx: [BufferSlot; RX_BUFFERS],
    tx: [BufferSlot; TX_BUFFERS],
    rx_posts: u64,
    rx_completions: u64,
    rx_copy_outs: u64,
    rx_drops: u64,
    tx_claims: u64,
    tx_submits: u64,
    tx_completions: u64,
    illegal_attempts: u64,
}

impl Default for BufferPool {
    fn default() -> Self {
        Self::new()
    }
}

impl BufferPool {
    pub const fn new() -> Self {
        Self {
            rx: [BufferSlot::EMPTY; RX_BUFFERS],
            tx: [BufferSlot::EMPTY; TX_BUFFERS],
            rx_posts: 0,
            rx_completions: 0,
            rx_copy_outs: 0,
            rx_drops: 0,
            tx_claims: 0,
            tx_submits: 0,
            tx_completions: 0,
            illegal_attempts: 0,
        }
    }

    fn reject(
        &mut self,
        from: BufferState,
        attempted: &'static str,
    ) -> Result<(), TransitionError> {
        self.illegal_attempts += 1;
        Err(TransitionError { from, attempted })
    }

    /// Lowest-index free RX buffer, if any.
    pub fn next_free_rx(&self) -> Option<usize> {
        self.rx
            .iter()
            .position(|slot| slot.state == BufferState::Free)
    }

    /// Lowest-index free TX buffer, if any. A full TX
    /// ring is the caller's `-EAGAIN`, never a spin.
    pub fn next_free_tx(&self) -> Option<usize> {
        self.tx
            .iter()
            .position(|slot| slot.state == BufferState::Free)
    }

    pub fn rx_state(&self, index: usize) -> BufferState {
        self.rx[index].state
    }

    pub fn tx_state(&self, index: usize) -> BufferState {
        self.tx[index].state
    }

    /// Frame length recorded for an RX buffer.
    pub fn rx_len(&self, index: usize) -> usize {
        self.rx[index].len
    }

    pub fn rx_generation(&self, index: usize) -> u64 {
        self.rx[index].generation
    }

    pub fn tx_generation(&self, index: usize) -> u64 {
        self.tx[index].generation
    }

    /// Buffers currently in `state`, both directions.
    pub fn count_state(&self, state: BufferState) -> usize {
        self.rx
            .iter()
            .chain(self.tx.iter())
            .filter(|slot| slot.state == state)
            .count()
    }

    /// Post RX buffer `index` to the device:
    /// `Free -> DeviceOwned`.
    pub fn post_rx(&mut self, index: usize) -> Result<(), TransitionError> {
        let slot = &mut self.rx[index];
        if slot.state != BufferState::Free {
            let from = slot.state;
            return self.reject(from, "post_rx");
        }
        slot.state = BufferState::DeviceOwned;
        slot.len = 0;
        self.rx_posts += 1;
        Ok(())
    }

    /// Device completed RX buffer `index` with a frame
    /// of `len` bytes: `DeviceOwned -> Filled`. An
    /// oversize or runt completion is a classed drop:
    /// the buffer returns to `Free`, counted, and the
    /// drop class is returned as the error payload via
    /// `Err` only for illegal state; oversize returns
    /// `Ok` after dropping, so the caller reposts.
    pub fn complete_rx(
        &mut self,
        index: usize,
        len: usize,
    ) -> Result<Option<DropClass>, TransitionError> {
        let slot = &mut self.rx[index];
        if slot.state != BufferState::DeviceOwned {
            let from = slot.state;
            return match self.reject(from, "complete_rx") {
                Ok(()) => unreachable!(),
                Err(error) => Err(error),
            };
        }
        self.rx_completions += 1;
        if len < ETH_HEADER_BYTES || len > MAX_FRAME_BYTES {
            slot.state = BufferState::Free;
            slot.len = 0;
            slot.generation += 1;
            self.rx_drops += 1;
            let class = if len < ETH_HEADER_BYTES {
                DropClass::Truncated
            } else {
                DropClass::Oversize
            };
            return Ok(Some(class));
        }
        slot.state = BufferState::Filled;
        slot.len = len;
        Ok(None)
    }

    /// Service copied the frame out of RX buffer
    /// `index`: `Filled -> CopiedOut`.
    pub fn copy_out_rx(&mut self, index: usize) -> Result<(), TransitionError> {
        let slot = &mut self.rx[index];
        if slot.state != BufferState::Filled {
            let from = slot.state;
            return self.reject(from, "copy_out_rx");
        }
        slot.state = BufferState::CopiedOut;
        self.rx_copy_outs += 1;
        Ok(())
    }

    /// Release RX buffer `index` for reposting:
    /// `CopiedOut -> Free`.
    pub fn release_rx(&mut self, index: usize) -> Result<(), TransitionError> {
        let slot = &mut self.rx[index];
        if slot.state != BufferState::CopiedOut {
            let from = slot.state;
            return self.reject(from, "release_rx");
        }
        slot.state = BufferState::Free;
        slot.len = 0;
        slot.generation += 1;
        Ok(())
    }

    /// Drop the frame in RX buffer `index` without
    /// copying it out (classed protocol drop):
    /// `Filled -> Free`.
    pub fn drop_rx(&mut self, index: usize) -> Result<(), TransitionError> {
        let slot = &mut self.rx[index];
        if slot.state != BufferState::Filled {
            let from = slot.state;
            return self.reject(from, "drop_rx");
        }
        slot.state = BufferState::Free;
        slot.len = 0;
        slot.generation += 1;
        self.rx_drops += 1;
        Ok(())
    }

    /// Claim TX buffer `index` to fill:
    /// `Free -> CopiedIn`.
    pub fn claim_tx(&mut self, index: usize) -> Result<(), TransitionError> {
        let slot = &mut self.tx[index];
        if slot.state != BufferState::Free {
            let from = slot.state;
            return self.reject(from, "claim_tx");
        }
        slot.state = BufferState::CopiedIn;
        slot.len = 0;
        self.tx_claims += 1;
        Ok(())
    }

    /// Submit the filled TX buffer `index` (frame of
    /// `len` bytes) to the device:
    /// `CopiedIn -> DeviceOwned`. An out-of-range length
    /// is refused and the buffer stays `CopiedIn` so
    /// the caller can fix or abandon it via
    /// `abandon_tx`.
    pub fn submit_tx(
        &mut self,
        index: usize,
        len: usize,
    ) -> Result<Option<DropClass>, TransitionError> {
        let slot = &mut self.tx[index];
        if slot.state != BufferState::CopiedIn {
            let from = slot.state;
            return match self.reject(from, "submit_tx") {
                Ok(()) => unreachable!(),
                Err(error) => Err(error),
            };
        }
        if len < ETH_HEADER_BYTES || len > MAX_FRAME_BYTES {
            let class = if len < ETH_HEADER_BYTES {
                DropClass::Truncated
            } else {
                DropClass::Oversize
            };
            return Ok(Some(class));
        }
        slot.state = BufferState::DeviceOwned;
        slot.len = len;
        self.tx_submits += 1;
        Ok(None)
    }

    /// Abandon a claimed but unsubmitted TX buffer:
    /// `CopiedIn -> Free`.
    pub fn abandon_tx(&mut self, index: usize) -> Result<(), TransitionError> {
        let slot = &mut self.tx[index];
        if slot.state != BufferState::CopiedIn {
            let from = slot.state;
            return self.reject(from, "abandon_tx");
        }
        slot.state = BufferState::Free;
        slot.len = 0;
        slot.generation += 1;
        Ok(())
    }

    /// Device finished transmitting TX buffer `index`:
    /// `DeviceOwned -> Free`.
    pub fn complete_tx(&mut self, index: usize) -> Result<(), TransitionError> {
        let slot = &mut self.tx[index];
        if slot.state != BufferState::DeviceOwned {
            let from = slot.state;
            return self.reject(from, "complete_tx");
        }
        slot.state = BufferState::Free;
        slot.len = 0;
        slot.generation += 1;
        self.tx_completions += 1;
        Ok(())
    }

    pub fn rx_posts(&self) -> u64 {
        self.rx_posts
    }

    pub fn rx_completions(&self) -> u64 {
        self.rx_completions
    }

    pub fn rx_copy_outs(&self) -> u64 {
        self.rx_copy_outs
    }

    pub fn rx_drops(&self) -> u64 {
        self.rx_drops
    }

    pub fn tx_claims(&self) -> u64 {
        self.tx_claims
    }

    pub fn tx_submits(&self) -> u64 {
        self.tx_submits
    }

    pub fn tx_completions(&self) -> u64 {
        self.tx_completions
    }

    pub fn illegal_attempts(&self) -> u64 {
        self.illegal_attempts
    }
}

/// NET-01 (ADR-112) kernel RX ring capacity, in frames.
/// The dispatcher harvests device completions into this
/// ring on every pass whether or not the net service is
/// parked in `net_recv`, so inbound frames are never
/// stranded in DMA buffers waiting for a waiter and a
/// burst larger than the 8 DMA buffers is absorbed up
/// to this bound. Beyond it, frames are dropped
/// classed (`rx-ring-full`) and counted; the DMA buffer
/// is still reposted, so backpressure is explicit and
/// the device queue never silently wedges.
pub const RX_RING_FRAMES: usize = 16;
/// NET-01 overall operator-command deadlines, in ticks
/// (1 tick = 1 ms). A ping (ARP resolve plus four echo
/// attempts) and a UDP echo session each carry one
/// total bound across every frame wait, junk frame and
/// retransmit; expiry is the classed ETIMEDOUT reply,
/// never an indefinite wait. Per-wait caps stay the
/// NW-03/NW-04 values (64 ping, 512 UDP).
pub const PING_TOTAL_DEADLINE_TICKS: u64 = 512;
pub const UDP_TOTAL_DEADLINE_TICKS: u64 = 1024;
pub const PING_WAIT_CAP_TICKS: u64 = 64;
pub const UDP_WAIT_CAP_TICKS: u64 = 512;
/// Virtio-net feature bit for the config-space link
/// status field (NET-01 negotiates it when offered;
/// only MAC was negotiated before).
pub const VIRTIO_NET_F_STATUS: u32 = 1 << 16;
/// Config-space status bit: link up.
pub const VIRTIO_NET_S_LINK_UP: u16 = 1;

/// NET-01 bounded kernel RX ring: fixed slots, FIFO,
/// exact enqueue/dequeue/drop accounting. `push`
/// copies the frame out of its DMA buffer so the
/// buffer can be reposted immediately; a full ring
/// refuses with the drop counted, never overwriting
/// the oldest frame (the service sees frames in wire
/// order or a counted gap, never silent reordering).
pub struct RxRing {
    frames: [[u8; MAX_FRAME_BYTES]; RX_RING_FRAMES],
    lens: [u16; RX_RING_FRAMES],
    head: usize,
    count: usize,
    enqueued: u64,
    dequeued: u64,
    dropped_full: u64,
    max_depth: u64,
}

impl Default for RxRing {
    fn default() -> Self {
        Self::new()
    }
}

impl RxRing {
    pub const fn new() -> Self {
        Self {
            frames: [[0; MAX_FRAME_BYTES]; RX_RING_FRAMES],
            lens: [0; RX_RING_FRAMES],
            head: 0,
            count: 0,
            enqueued: 0,
            dequeued: 0,
            dropped_full: 0,
            max_depth: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn is_full(&self) -> bool {
        self.count >= RX_RING_FRAMES
    }

    /// Queue one harvested frame. `Err(())` is the
    /// classed ring-full drop (counted here); an
    /// oversize frame is likewise refused and counted,
    /// never truncated into the ring.
    pub fn push(&mut self, frame: &[u8]) -> Result<(), ()> {
        if frame.len() > MAX_FRAME_BYTES || self.is_full() {
            self.dropped_full += 1;
            return Err(());
        }
        let tail = (self.head + self.count) % RX_RING_FRAMES;
        self.frames[tail][..frame.len()].copy_from_slice(frame);
        self.lens[tail] = frame.len() as u16;
        self.count += 1;
        self.enqueued += 1;
        if self.count as u64 > self.max_depth {
            self.max_depth = self.count as u64;
        }
        Ok(())
    }

    /// Oldest queued frame without consuming it.
    pub fn peek(&self) -> Option<&[u8]> {
        if self.count == 0 {
            return None;
        }
        Some(&self.frames[self.head][..self.lens[self.head] as usize])
    }

    /// Consume the oldest frame after delivery (or a
    /// classed quota drop at delivery). Returns its
    /// length.
    pub fn pop(&mut self) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let len = self.lens[self.head] as usize;
        self.lens[self.head] = 0;
        self.head = (self.head + 1) % RX_RING_FRAMES;
        self.count -= 1;
        self.dequeued += 1;
        Some(len)
    }

    pub fn enqueued(&self) -> u64 {
        self.enqueued
    }

    pub fn dequeued(&self) -> u64 {
        self.dequeued
    }

    pub fn dropped_full(&self) -> u64 {
        self.dropped_full
    }

    pub fn max_depth(&self) -> u64 {
        self.max_depth
    }
}

/// NET-01 overall operation deadline: one total bound
/// for an operator net command, shared by every frame
/// wait inside it. `wait_cap` is what a single
/// `net_recv` may block for: the per-wait cap, shrunk
/// to the remaining total, and zero once the total has
/// expired (the caller then replies ETIMEDOUT instead
/// of waiting again). Junk frames and retransmits
/// consume the same budget; nothing resets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpDeadline {
    start_tick: u64,
    total_ticks: u64,
}

impl OpDeadline {
    pub const fn new(start_tick: u64, total_ticks: u64) -> Self {
        Self {
            start_tick,
            total_ticks,
        }
    }

    pub fn deadline_tick(&self) -> u64 {
        self.start_tick.saturating_add(self.total_ticks)
    }

    pub fn remaining(&self, now: u64) -> u64 {
        self.deadline_tick().saturating_sub(now)
    }

    pub fn expired(&self, now: u64) -> bool {
        self.remaining(now) == 0
    }

    /// Ticks one frame wait may block at `now`: at most
    /// `per_wait_cap`, at most the remaining total, and
    /// never above the ABI net_recv bound.
    pub fn wait_cap(&self, now: u64, per_wait_cap: u64) -> u64 {
        per_wait_cap
            .min(self.remaining(now))
            .min(UDP_WAIT_CAP_TICKS)
    }
}

/// NET-01 link state: tracked from the virtio config
/// status field when F_STATUS was negotiated, else
/// assumed up while the device is present (the honest
/// class is recorded with the state). Transitions are
/// counted exactly once each; re-reading the same
/// state is not a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSource {
    /// No NIC: link is down by construction.
    Absent,
    /// Config-space status field (F_STATUS negotiated).
    ConfigStatus,
    /// Device present but F_STATUS not offered:
    /// assumed up, never observed down.
    AssumedUp,
}

impl LinkSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::ConfigStatus => "config-status",
            Self::AssumedUp => "assumed-up",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkState {
    up: bool,
    source: LinkSource,
    transitions: u64,
}

impl LinkState {
    pub const fn absent() -> Self {
        Self {
            up: false,
            source: LinkSource::Absent,
            transitions: 0,
        }
    }

    pub const fn present(source: LinkSource, up: bool) -> Self {
        Self {
            up,
            source,
            transitions: 0,
        }
    }

    pub fn up(&self) -> bool {
        self.up
    }

    pub fn source(&self) -> LinkSource {
        self.source
    }

    pub fn transitions(&self) -> u64 {
        self.transitions
    }

    /// Observe a freshly read link state. Returns true
    /// exactly when this observation is a transition
    /// (the caller records it once).
    pub fn observe(&mut self, up: bool) -> bool {
        if up == self.up {
            return false;
        }
        self.up = up;
        self.transitions += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUR_MAC: Mac = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
    const PEER_MAC: Mac = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];

    fn arp_request_frame() -> ([u8; MAX_FRAME_BYTES], usize) {
        let mut out = [0u8; MAX_FRAME_BYTES];
        let request = ArpPacket {
            opcode: ARP_OP_REQUEST,
            sender_mac: PEER_MAC,
            sender_ip: GATEWAY_IP,
            target_mac: [0; 6],
            target_ip: DEFAULT_IP,
        };
        let len = build_arp_frame(&BROADCAST_MAC, &request, &mut out).unwrap();
        (out, len)
    }

    fn icmp_frame(kind: u8, id: u16, seq: u16, payload: &[u8]) -> ([u8; MAX_FRAME_BYTES], usize) {
        let mut out = [0u8; MAX_FRAME_BYTES];
        let len = build_icmp_echo_frame(
            &OUR_MAC,
            &PEER_MAC,
            &GATEWAY_IP,
            &DEFAULT_IP,
            kind,
            id,
            seq,
            payload,
            &mut out,
        )
        .unwrap();
        (out, len)
    }

    fn udp_frame(payload: &[u8]) -> ([u8; MAX_FRAME_BYTES], usize) {
        let mut out = [0u8; MAX_FRAME_BYTES];
        let len = build_udp_frame(
            &OUR_MAC,
            &PEER_MAC,
            &GATEWAY_IP,
            &DEFAULT_IP,
            40000,
            UDP_ECHO_PORT,
            payload,
            &mut out,
        )
        .unwrap();
        (out, len)
    }

    #[test]
    fn checksum_rfc1071_example() {
        // RFC 1071 worked example.
        let data = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(internet_checksum(&data), 0x220d);
        assert_eq!(internet_checksum(&[]), 0xffff);
        assert_eq!(internet_checksum(&[0xff]), 0x00ff);
    }

    #[test]
    fn arp_request_round_trip_and_reply() {
        let (frame, len) = arp_request_frame();
        assert_eq!(len, ETH_HEADER_BYTES + ARP_PACKET_BYTES);
        let parsed = parse_frame(&frame[..len], &OUR_MAC, &DEFAULT_IP).unwrap();
        let ParsedFrame::Arp { src_mac, packet } = parsed else {
            panic!("expected ARP");
        };
        assert_eq!(src_mac, PEER_MAC);
        assert_eq!(packet.opcode, ARP_OP_REQUEST);
        assert_eq!(packet.sender_ip, GATEWAY_IP);
        // Padding to the 60-byte Ethernet minimum is fine.
        assert!(parse_frame(&frame[..60], &OUR_MAC, &DEFAULT_IP).is_ok());
        let mut reply = [0u8; MAX_FRAME_BYTES];
        let reply_len = build_arp_reply(&packet, &OUR_MAC, &DEFAULT_IP, &mut reply).unwrap();
        // The reply is addressed to the gateway, so parse
        // it as the gateway would.
        let parsed = parse_frame(&reply[..reply_len], &PEER_MAC, &GATEWAY_IP).unwrap();
        let ParsedFrame::Arp { packet, .. } = parsed else {
            panic!("expected ARP reply");
        };
        assert_eq!(packet.opcode, ARP_OP_REPLY);
        assert_eq!(packet.sender_mac, OUR_MAC);
        assert_eq!(packet.sender_ip, DEFAULT_IP);
        assert_eq!(packet.target_ip, GATEWAY_IP);
    }

    #[test]
    fn gratuitous_arp_accepted_other_target_dropped() {
        let mut out = [0u8; MAX_FRAME_BYTES];
        let gratuitous = ArpPacket {
            opcode: ARP_OP_REQUEST,
            sender_mac: PEER_MAC,
            sender_ip: GATEWAY_IP,
            target_mac: [0; 6],
            target_ip: GATEWAY_IP,
        };
        let len = build_arp_frame(&BROADCAST_MAC, &gratuitous, &mut out).unwrap();
        assert!(parse_frame(&out[..len], &OUR_MAC, &DEFAULT_IP).is_ok());
        let other = ArpPacket {
            target_ip: [10, 0, 2, 99],
            ..gratuitous
        };
        let len = build_arp_frame(&BROADCAST_MAC, &other, &mut out).unwrap();
        assert_eq!(
            parse_frame(&out[..len], &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::NotForUs)
        );
    }

    #[test]
    fn ethernet_drop_classes_in_order() {
        let (frame, len) = arp_request_frame();
        assert_eq!(
            parse_frame(&frame[..13], &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::Truncated)
        );
        let mut big = [0u8; MAX_FRAME_BYTES + 1];
        big[..len].copy_from_slice(&frame[..len]);
        assert_eq!(
            parse_frame(&big, &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::Oversize)
        );
        let mut mutated = frame;
        mutated[12] = 0x86;
        mutated[13] = 0xdd; // IPv6 ethertype: not in v0.1.
        assert_eq!(
            parse_frame(&mutated[..len], &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::Ethertype)
        );
        let mut mutated = frame;
        mutated[6] |= 0x01; // multicast source MAC
        assert_eq!(
            parse_frame(&mutated[..len], &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::BadSource)
        );
        let mut mutated = frame;
        mutated[0..6].copy_from_slice(&[0x52, 0x54, 0x00, 0x99, 0x99, 0x99]);
        assert_eq!(
            parse_frame(&mutated[..len], &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::NotForUs)
        );
        // Broadcast destination carrying IPv4 is dropped.
        let (mut ip_frame, ip_len) = icmp_frame(ICMP_ECHO_REQUEST, 1, 1, b"ping");
        ip_frame[0..6].copy_from_slice(&BROADCAST_MAC);
        assert_eq!(
            parse_frame(&ip_frame[..ip_len], &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::NotForUs)
        );
    }

    #[test]
    fn arp_drop_classes() {
        let (frame, len) = arp_request_frame();
        let payload = &frame[ETH_HEADER_BYTES..len];
        assert_eq!(
            parse_arp(&payload[..27], &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::Truncated)
        );
        for (offset, value) in [(1, 2u8), (3, 0x06), (4, 5), (5, 16)] {
            let mut mutated = [0u8; ARP_PACKET_BYTES];
            mutated.copy_from_slice(payload);
            mutated[offset] = value;
            assert_eq!(
                parse_arp(&mutated, &OUR_MAC, &DEFAULT_IP),
                Err(DropClass::ArpFields),
                "offset {offset}"
            );
        }
        let mut mutated = [0u8; ARP_PACKET_BYTES];
        mutated.copy_from_slice(payload);
        mutated[7] = 3; // RARP opcode
        assert_eq!(
            parse_arp(&mutated, &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::ArpOpcode)
        );
        // Sender claims our IP from the peer MAC: conflict.
        let mut mutated = [0u8; ARP_PACKET_BYTES];
        mutated.copy_from_slice(payload);
        mutated[14..18].copy_from_slice(&DEFAULT_IP);
        assert_eq!(
            parse_arp(&mutated, &OUR_MAC, &DEFAULT_IP),
            Err(DropClass::ArpConflict)
        );
    }

    #[test]
    fn icmp_echo_round_trip_and_match() {
        let (frame, len) = icmp_frame(ICMP_ECHO_REPLY, 0x1234, 7, b"zyros-ping");
        let parsed = parse_frame(&frame[..len], &OUR_MAC, &DEFAULT_IP).unwrap();
        let ParsedFrame::Ipv4 { packet, .. } = parsed else {
            panic!("expected IPv4");
        };
        assert_eq!(packet.protocol, IP_PROTO_ICMP);
        assert_eq!(packet.ttl, IPV4_TTL);
        assert_eq!(packet.src, GATEWAY_IP);
        let echo = parse_icmp_echo(packet.payload).unwrap();
        assert_eq!(echo.kind, ICMP_ECHO_REPLY);
        assert_eq!(echo.payload, b"zyros-ping");
        assert_eq!(match_echo_reply(&echo, 0x1234, 7), Ok(()));
        assert_eq!(
            match_echo_reply(&echo, 0x1234, 8),
            Err(DropClass::IcmpIdSeqMismatch)
        );
        assert_eq!(
            match_echo_reply(&echo, 0x9999, 7),
            Err(DropClass::IcmpIdSeqMismatch)
        );
    }

    #[test]
    fn ipv4_drop_classes_in_order() {
        let (frame, len) = icmp_frame(ICMP_ECHO_REQUEST, 1, 1, b"ping");
        let payload = &frame[ETH_HEADER_BYTES..len];
        assert_eq!(
            parse_ipv4(&payload[..19], &DEFAULT_IP),
            Err(DropClass::Truncated)
        );
        // Mutations that break the header checksum still
        // report their own earlier class.
        let cases: [(usize, u8, DropClass); 6] = [
            (0, 0x65, DropClass::Ipv4Version),
            (0, 0x44, DropClass::Ipv4Ihl),
            (0, 0x46, DropClass::Ipv4Options),
            (6, 0x60, DropClass::Ipv4Fragment), // MF set
            (7, 0x01, DropClass::Ipv4Fragment), // offset 1
            (8, 0x00, DropClass::Ipv4Ttl),
        ];
        for (offset, value, class) in cases {
            let mut mutated = [0u8; 64];
            mutated[..payload.len()].copy_from_slice(payload);
            mutated[offset] = value;
            // TTL/protocol/dst/src are checked after the
            // checksum, so repair it for those cases.
            if class == DropClass::Ipv4Ttl {
                write_u16(&mut mutated, 10, 0);
                let sum = internet_checksum(&mutated[..IPV4_HEADER_BYTES]);
                write_u16(&mut mutated, 10, sum);
            }
            assert_eq!(
                parse_ipv4(&mutated[..payload.len()], &DEFAULT_IP),
                Err(class),
                "offset {offset}"
            );
        }
        let mut mutated = [0u8; 64];
        mutated[..payload.len()].copy_from_slice(payload);
        mutated[10] ^= 0xff; // break header checksum only
        assert_eq!(
            parse_ipv4(&mutated[..payload.len()], &DEFAULT_IP),
            Err(DropClass::Ipv4Checksum)
        );
        // Total length past the frame, checksum repaired.
        let mut mutated = [0u8; 64];
        mutated[..payload.len()].copy_from_slice(payload);
        write_u16(&mut mutated, 2, 500);
        write_u16(&mut mutated, 10, 0);
        let sum = internet_checksum(&mutated[..IPV4_HEADER_BYTES]);
        write_u16(&mut mutated, 10, sum);
        assert_eq!(
            parse_ipv4(&mutated[..payload.len()], &DEFAULT_IP),
            Err(DropClass::Ipv4Length)
        );
        // Protocol, destination and source classes.
        for (offset, bytes, class) in [
            (9usize, [47u8, 0, 0, 0], DropClass::Ipv4Protocol),
            (16, [10, 0, 2, 99], DropClass::NotForUs),
            (12, [0, 0, 0, 0], DropClass::BadSource),
            (12, [224, 0, 0, 1], DropClass::BadSource),
        ] {
            let mut mutated = [0u8; 64];
            mutated[..payload.len()].copy_from_slice(payload);
            let width = if offset == 9 { 1 } else { 4 };
            mutated[offset..offset + width].copy_from_slice(&bytes[..width]);
            write_u16(&mut mutated, 10, 0);
            let sum = internet_checksum(&mutated[..IPV4_HEADER_BYTES]);
            write_u16(&mut mutated, 10, sum);
            assert_eq!(
                parse_ipv4(&mutated[..payload.len()], &DEFAULT_IP),
                Err(class),
                "offset {offset}"
            );
        }
    }

    #[test]
    fn icmp_drop_classes() {
        let (frame, len) = icmp_frame(ICMP_ECHO_REQUEST, 1, 1, b"ping");
        let parsed = parse_frame(&frame[..len], &OUR_MAC, &DEFAULT_IP).unwrap();
        let ParsedFrame::Ipv4 { packet, .. } = parsed else {
            panic!("expected IPv4");
        };
        let message = packet.payload;
        assert_eq!(parse_icmp_echo(&message[..7]), Err(DropClass::Truncated));
        let mut mutated = [0u8; 32];
        mutated[..message.len()].copy_from_slice(message);
        mutated[0] = 3; // destination unreachable: classed drop
        assert_eq!(
            parse_icmp_echo(&mutated[..message.len()]),
            Err(DropClass::IcmpType)
        );
        let mut mutated = [0u8; 32];
        mutated[..message.len()].copy_from_slice(message);
        mutated[1] = 1;
        assert_eq!(
            parse_icmp_echo(&mutated[..message.len()]),
            Err(DropClass::IcmpCode)
        );
        let mut mutated = [0u8; 32];
        mutated[..message.len()].copy_from_slice(message);
        mutated[10] ^= 0x01; // payload flip breaks checksum
        assert_eq!(
            parse_icmp_echo(&mutated[..message.len()]),
            Err(DropClass::IcmpChecksum)
        );
    }

    #[test]
    fn udp_round_trip_odd_and_even_payloads() {
        for payload in [&b""[..], b"a", b"zyros-udp-echo", &[0xabu8; 1472]] {
            let (frame, len) = udp_frame(payload);
            let parsed = parse_frame(&frame[..len], &OUR_MAC, &DEFAULT_IP).unwrap();
            let ParsedFrame::Ipv4 { packet, .. } = parsed else {
                panic!("expected IPv4");
            };
            assert_eq!(packet.protocol, IP_PROTO_UDP);
            let datagram = parse_udp(&packet.src, &packet.dst, packet.payload).unwrap();
            assert_eq!(datagram.src_port, 40000);
            assert_eq!(datagram.dst_port, UDP_ECHO_PORT);
            assert!(!datagram.zero_checksum);
            assert_eq!(datagram.payload, payload);
        }
    }

    #[test]
    fn udp_zero_checksum_accepted_and_recorded() {
        let (mut frame, len) = udp_frame(b"no-checksum");
        let udp_at = ETH_HEADER_BYTES + IPV4_HEADER_BYTES;
        frame[udp_at + 6] = 0;
        frame[udp_at + 7] = 0;
        let parsed = parse_frame(&frame[..len], &OUR_MAC, &DEFAULT_IP).unwrap();
        let ParsedFrame::Ipv4 { packet, .. } = parsed else {
            panic!("expected IPv4");
        };
        let datagram = parse_udp(&packet.src, &packet.dst, packet.payload).unwrap();
        assert!(datagram.zero_checksum);
        assert_eq!(datagram.payload, b"no-checksum");
    }

    #[test]
    fn udp_drop_classes() {
        let (frame, len) = udp_frame(b"echo-me");
        let parsed = parse_frame(&frame[..len], &OUR_MAC, &DEFAULT_IP).unwrap();
        let ParsedFrame::Ipv4 { packet, .. } = parsed else {
            panic!("expected IPv4");
        };
        let datagram = packet.payload;
        assert_eq!(
            parse_udp(&packet.src, &packet.dst, &datagram[..7]),
            Err(DropClass::Truncated)
        );
        let mut mutated = [0u8; 64];
        mutated[..datagram.len()].copy_from_slice(datagram);
        write_u16(&mut mutated, 4, 7); // length below header
        assert_eq!(
            parse_udp(&packet.src, &packet.dst, &mutated[..datagram.len()]),
            Err(DropClass::UdpLength)
        );
        let mut mutated = [0u8; 64];
        mutated[..datagram.len()].copy_from_slice(datagram);
        mutated[10] ^= 0x01; // payload flip breaks checksum
        assert_eq!(
            parse_udp(&packet.src, &packet.dst, &mutated[..datagram.len()]),
            Err(DropClass::UdpChecksum)
        );
        // Zero port with a repaired checksum: port class.
        let mut mutated = [0u8; 64];
        mutated[..datagram.len()].copy_from_slice(datagram);
        write_u16(&mut mutated, 0, 0);
        write_u16(&mut mutated, 6, 0);
        let sum = udp_checksum(&packet.src, &packet.dst, &mutated[..datagram.len()]);
        write_u16(&mut mutated, 6, sum);
        assert_eq!(
            parse_udp(&packet.src, &packet.dst, &mutated[..datagram.len()]),
            Err(DropClass::UdpPort)
        );
        // Pseudo-header: same datagram, wrong source IP.
        assert_eq!(
            parse_udp(&[10, 0, 2, 3], &packet.dst, datagram),
            Err(DropClass::UdpChecksum)
        );
    }

    #[test]
    fn builders_refuse_oversize_and_bad_ports() {
        let mut small = [0u8; 32];
        assert_eq!(
            build_udp_frame(
                &PEER_MAC,
                &OUR_MAC,
                &DEFAULT_IP,
                &GATEWAY_IP,
                UDP_ECHO_PORT,
                40000,
                b"hello",
                &mut small,
            ),
            Err(BuildError::BufferTooSmall)
        );
        let mut out = [0u8; MAX_FRAME_BYTES];
        assert_eq!(
            build_udp_frame(
                &PEER_MAC,
                &OUR_MAC,
                &DEFAULT_IP,
                &GATEWAY_IP,
                0,
                40000,
                b"hello",
                &mut out,
            ),
            Err(BuildError::BadPort)
        );
        let big = [0u8; MTU_BYTES];
        assert_eq!(
            build_icmp_echo_frame(
                &PEER_MAC,
                &OUR_MAC,
                &DEFAULT_IP,
                &GATEWAY_IP,
                ICMP_ECHO_REQUEST,
                1,
                1,
                &big,
                &mut out,
            ),
            Err(BuildError::PayloadTooLarge)
        );
        assert_eq!(
            build_ethernet(&PEER_MAC, &OUR_MAC, ETHERTYPE_IPV4, &big, &mut out),
            Ok(MAX_FRAME_BYTES)
        );
    }

    #[test]
    fn drop_counters_exact() {
        let mut counters = DropCounters::new();
        counters.record(DropClass::Truncated);
        counters.record(DropClass::Truncated);
        counters.record(DropClass::UdpChecksum);
        assert_eq!(counters.get(DropClass::Truncated), 2);
        assert_eq!(counters.get(DropClass::UdpChecksum), 1);
        assert_eq!(counters.get(DropClass::Ethertype), 0);
        assert_eq!(counters.total(), 3);
        // Class names are unique and stable.
        for (index, class) in DropClass::ALL.iter().enumerate() {
            assert_eq!(class.index(), index);
            assert!(!class.as_str().is_empty());
        }
    }

    #[test]
    fn arp_cache_learn_lookup_update_expire() {
        let mut cache = ArpCache::new();
        assert_eq!(cache.lookup(&GATEWAY_IP, 0), None);
        cache.learn(GATEWAY_IP, PEER_MAC, 10);
        assert_eq!(cache.lookup(&GATEWAY_IP, 10), Some(PEER_MAC));
        // Last reply wins and refreshes the timeout.
        let moved: Mac = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x03];
        cache.learn(GATEWAY_IP, moved, 400);
        assert_eq!(cache.lookup(&GATEWAY_IP, 400), Some(moved));
        assert_eq!(cache.updates(), 1);
        // Age == timeout is still live; age > timeout is not.
        assert_eq!(
            cache.lookup(&GATEWAY_IP, 400 + ARP_TIMEOUT_TICKS),
            Some(moved)
        );
        assert_eq!(cache.lookup(&GATEWAY_IP, 401 + ARP_TIMEOUT_TICKS), None);
        assert_eq!(cache.expirations(), 1);
        assert_eq!(cache.live_entries(401 + ARP_TIMEOUT_TICKS), 0);
        assert_eq!(cache.hits(), 3);
        assert_eq!(cache.misses(), 2);
    }

    #[test]
    fn arp_cache_eviction_oldest_and_wrap() {
        let mut cache = ArpCache::new();
        for index in 0..ARP_CACHE_ENTRIES {
            cache.learn(
                [10, 0, 2, 10 + index as u8],
                [0x52, 0x54, 0, 0, 0, index as u8],
                100 + index as u64,
            );
        }
        assert_eq!(cache.live_entries(200), ARP_CACHE_ENTRIES);
        cache.learn([10, 0, 2, 99], PEER_MAC, 200);
        assert_eq!(cache.evictions(), 1);
        assert_eq!(cache.lookup(&[10, 0, 2, 10], 200), None);
        assert_eq!(cache.lookup(&[10, 0, 2, 99], 200), Some(PEER_MAC));
        // Tick wraparound: inserted just before u64::MAX,
        // looked up just after.
        let mut cache = ArpCache::new();
        cache.learn(GATEWAY_IP, PEER_MAC, u64::MAX - 10);
        assert_eq!(cache.lookup(&GATEWAY_IP, 20), Some(PEER_MAC));
        assert_eq!(cache.lookup(&GATEWAY_IP, ARP_TIMEOUT_TICKS), None);
    }

    #[test]
    fn buffer_pool_rx_tx_cycles_exact() {
        let mut pool = BufferPool::new();
        assert_eq!(pool.count_state(BufferState::Free), RX_BUFFERS + TX_BUFFERS);
        for index in 0..RX_BUFFERS {
            assert_eq!(pool.next_free_rx(), Some(index));
            pool.post_rx(index).unwrap();
        }
        assert_eq!(pool.next_free_rx(), None);
        assert_eq!(pool.complete_rx(0, 60).unwrap(), None);
        assert_eq!(pool.rx_state(0), BufferState::Filled);
        assert_eq!(pool.rx_len(0), 60);
        pool.copy_out_rx(0).unwrap();
        pool.release_rx(0).unwrap();
        assert_eq!(pool.rx_state(0), BufferState::Free);
        assert_eq!(pool.rx_generation(0), 1);
        // Classed drop path: filled -> free, counted.
        assert_eq!(pool.complete_rx(1, 42).unwrap(), None);
        pool.drop_rx(1).unwrap();
        assert_eq!(pool.rx_drops(), 1);
        // Oversize and runt completions drop in place.
        assert_eq!(
            pool.complete_rx(2, MAX_FRAME_BYTES + 1).unwrap(),
            Some(DropClass::Oversize)
        );
        assert_eq!(pool.rx_state(2), BufferState::Free);
        assert_eq!(pool.complete_rx(3, 10).unwrap(), Some(DropClass::Truncated));
        assert_eq!(pool.rx_drops(), 3);
        // TX mirror cycle.
        pool.claim_tx(0).unwrap();
        assert_eq!(pool.submit_tx(0, 100).unwrap(), None);
        assert_eq!(pool.tx_state(0), BufferState::DeviceOwned);
        pool.complete_tx(0).unwrap();
        assert_eq!(pool.tx_state(0), BufferState::Free);
        assert_eq!(pool.tx_generation(0), 1);
        // Out-of-range submit is refused, state kept.
        pool.claim_tx(1).unwrap();
        assert_eq!(
            pool.submit_tx(1, MAX_FRAME_BYTES + 1).unwrap(),
            Some(DropClass::Oversize)
        );
        assert_eq!(pool.tx_state(1), BufferState::CopiedIn);
        pool.abandon_tx(1).unwrap();
        assert_eq!(pool.tx_state(1), BufferState::Free);
        assert_eq!(pool.rx_posts(), 8);
        assert_eq!(pool.rx_completions(), 4);
        assert_eq!(pool.rx_copy_outs(), 1);
        assert_eq!(pool.tx_claims(), 2);
        assert_eq!(pool.tx_submits(), 1);
        assert_eq!(pool.tx_completions(), 1);
        assert_eq!(pool.illegal_attempts(), 0);
    }

    #[test]
    fn buffer_pool_illegal_transitions_rejected() {
        let mut pool = BufferPool::new();
        // Complete/copy/release/drop before posting.
        assert!(pool.complete_rx(0, 60).is_err());
        assert!(pool.copy_out_rx(0).is_err());
        assert!(pool.release_rx(0).is_err());
        assert!(pool.drop_rx(0).is_err());
        pool.post_rx(0).unwrap();
        // Double-post and release while device-owned.
        assert_eq!(
            pool.post_rx(0),
            Err(TransitionError {
                from: BufferState::DeviceOwned,
                attempted: "post_rx",
            })
        );
        assert!(pool.release_rx(0).is_err());
        assert!(pool.copy_out_rx(0).is_err());
        pool.complete_rx(0, 60).unwrap();
        // Use-after-complete: second completion, repost
        // before copy-out/release.
        assert!(pool.complete_rx(0, 60).is_err());
        assert!(pool.post_rx(0).is_err());
        assert!(pool.release_rx(0).is_err());
        pool.copy_out_rx(0).unwrap();
        assert!(pool.copy_out_rx(0).is_err());
        assert!(pool.drop_rx(0).is_err());
        pool.release_rx(0).unwrap();
        // TX: submit/complete/abandon before claim, and
        // double claim/submit/complete.
        assert!(pool.submit_tx(0, 60).is_err());
        assert!(pool.complete_tx(0).is_err());
        assert!(pool.abandon_tx(0).is_err());
        pool.claim_tx(0).unwrap();
        assert!(pool.claim_tx(0).is_err());
        assert!(pool.complete_tx(0).is_err());
        pool.submit_tx(0, 60).unwrap();
        assert!(pool.submit_tx(0, 60).is_err());
        assert!(pool.abandon_tx(0).is_err());
        pool.complete_tx(0).unwrap();
        assert!(pool.complete_tx(0).is_err());
        assert_eq!(pool.illegal_attempts(), 20);
        // State survived every rejected transition.
        assert_eq!(pool.count_state(BufferState::Free), RX_BUFFERS + TX_BUFFERS);
    }

    #[test]
    fn buffer_pool_wrap_many_cycles() {
        let mut pool = BufferPool::new();
        for cycle in 0..100u64 {
            let rx = pool.next_free_rx().unwrap();
            pool.post_rx(rx).unwrap();
            assert_eq!(pool.complete_rx(rx, 60).unwrap(), None);
            pool.copy_out_rx(rx).unwrap();
            pool.release_rx(rx).unwrap();
            assert_eq!(pool.rx_generation(rx), cycle + 1);
            let tx = pool.next_free_tx().unwrap();
            pool.claim_tx(tx).unwrap();
            assert_eq!(pool.submit_tx(tx, 60).unwrap(), None);
            pool.complete_tx(tx).unwrap();
            assert_eq!(pool.tx_generation(tx), cycle + 1);
        }
        assert_eq!(pool.rx_posts(), 100);
        assert_eq!(pool.tx_completions(), 100);
        assert_eq!(pool.illegal_attempts(), 0);
    }

    #[test]
    fn dma_frame_accounting_exact() {
        // NW-02: 2 queues x order-2 + 8 buffer frames.
        assert_eq!(QUEUE_FRAMES_PER_QUEUE, 4);
        assert_eq!(BUFFER_FRAMES, 8);
        assert_eq!(DMA_FRAMES, 16);
        assert_eq!(
            BUFFER_FRAMES * 4096,
            ((RX_BUFFERS + TX_BUFFERS) * BUFFER_BYTES) as u64
        );
        assert_eq!(VIRTIO_NET_HEADER_BYTES, 10);
        assert!(BUFFER_BYTES >= VIRTIO_NET_HEADER_BYTES + MAX_FRAME_BYTES);
        assert_eq!(VIRTIO_NET_F_MAC, 1 << 5);
    }

    #[test]
    fn rx_ring_burst_fifo_and_backpressure() {
        // NET-01 burst: more frames arrive in one burst
        // than the DMA pool holds, with no waiter. The
        // ring absorbs RX_RING_FRAMES in wire order;
        // the rest are counted ring-full drops and the
        // queued frames are never overwritten.
        let mut ring = RxRing::new();
        let burst = RX_RING_FRAMES + 5;
        for seq in 0..burst {
            let frame = [seq as u8; 60];
            let result = ring.push(&frame);
            if seq < RX_RING_FRAMES {
                assert_eq!(result, Ok(()));
            } else {
                assert_eq!(result, Err(()));
            }
        }
        assert!(ring.is_full());
        assert_eq!(ring.len(), RX_RING_FRAMES);
        assert_eq!(ring.enqueued(), RX_RING_FRAMES as u64);
        assert_eq!(ring.dropped_full(), 5);
        assert_eq!(ring.max_depth(), RX_RING_FRAMES as u64);
        // Delivery is exact FIFO, then the ring accepts
        // again (backpressure releases, wrap is exact).
        for seq in 0..RX_RING_FRAMES {
            assert_eq!(ring.peek().unwrap()[0], seq as u8);
            assert_eq!(ring.pop(), Some(60));
        }
        assert!(ring.is_empty());
        assert_eq!(ring.peek(), None);
        assert_eq!(ring.pop(), None);
        assert_eq!(ring.dequeued(), RX_RING_FRAMES as u64);
        for cycle in 0..3u8 {
            for seq in 0..RX_RING_FRAMES {
                assert_eq!(ring.push(&[cycle * 16 + seq as u8; 42]), Ok(()));
            }
            for seq in 0..RX_RING_FRAMES {
                assert_eq!(ring.peek().unwrap()[0], cycle * 16 + seq as u8);
                assert_eq!(ring.pop(), Some(42));
            }
        }
        // Oversize is a counted refusal, never truncated.
        assert_eq!(ring.push(&[0u8; MAX_FRAME_BYTES + 1]), Err(()));
        assert_eq!(ring.dropped_full(), 6);
        assert!(ring.is_empty());
    }

    #[test]
    fn op_deadline_total_bound_never_resets() {
        // Ping: 512 total, 64 per wait. Junk frames at
        // ticks 100/200/300 do not move the deadline;
        // the wait cap shrinks to the remaining total
        // and reaches zero exactly at expiry.
        let ping = OpDeadline::new(1000, PING_TOTAL_DEADLINE_TICKS);
        assert_eq!(ping.deadline_tick(), 1512);
        assert_eq!(ping.wait_cap(1000, PING_WAIT_CAP_TICKS), 64);
        assert_eq!(ping.wait_cap(1100, PING_WAIT_CAP_TICKS), 64);
        assert_eq!(ping.wait_cap(1470, PING_WAIT_CAP_TICKS), 42);
        assert!(!ping.expired(1511));
        assert_eq!(ping.wait_cap(1511, PING_WAIT_CAP_TICKS), 1);
        assert!(ping.expired(1512));
        assert_eq!(ping.wait_cap(1512, PING_WAIT_CAP_TICKS), 0);
        assert_eq!(ping.wait_cap(9999, PING_WAIT_CAP_TICKS), 0);
        // UDP: 1024 total, per-wait cap is the ABI bound.
        let udp = OpDeadline::new(0, UDP_TOTAL_DEADLINE_TICKS);
        assert_eq!(udp.wait_cap(0, UDP_WAIT_CAP_TICKS), 512);
        assert_eq!(udp.wait_cap(600, UDP_WAIT_CAP_TICKS), 424);
        assert!(udp.expired(1024));
        // A per-wait request above the ABI bound is
        // clamped by the model (the syscall refuses it;
        // the service never asks).
        assert_eq!(udp.wait_cap(0, 4096), 512);
    }

    #[test]
    fn link_state_transitions_counted_once() {
        let mut link = LinkState::present(LinkSource::ConfigStatus, true);
        assert!(link.up());
        assert!(!link.observe(true));
        assert_eq!(link.transitions(), 0);
        assert!(link.observe(false));
        assert!(!link.up());
        assert!(!link.observe(false));
        assert!(link.observe(true));
        assert_eq!(link.transitions(), 2);
        assert_eq!(link.source().as_str(), "config-status");
        let absent = LinkState::absent();
        assert!(!absent.up());
        assert_eq!(absent.source().as_str(), "absent");
        assert_eq!(VIRTIO_NET_F_STATUS, 1 << 16);
        assert_eq!(VIRTIO_NET_S_LINK_UP, 1);
    }

    #[test]
    fn tcp_syn_and_data_round_trip() {
        // NET-02 (ADR-129): SYN carries MSS, data segment
        // parses back exact, IPv4 accepts protocol 6.
        let syn = TcpSegment {
            src_port: 40001,
            dst_port: TCP_ECHO_PORT,
            seq: 0xffff_fff0,
            ack: 0,
            flags: TCP_FLAG_SYN,
            window: TCP_WINDOW_BYTES,
            mss: Some(TCP_MSS_BYTES),
            payload: &[],
        };
        let mut out = [0u8; MAX_FRAME_BYTES];
        let len = build_tcp_frame(
            &OUR_MAC,
            &PEER_MAC,
            &GATEWAY_IP,
            &DEFAULT_IP,
            &syn,
            &mut out,
        )
        .unwrap();
        let parsed = parse_frame(&out[..len], &OUR_MAC, &DEFAULT_IP).unwrap();
        let ParsedFrame::Ipv4 { packet, .. } = parsed else {
            panic!("expected IPv4");
        };
        assert_eq!(packet.protocol, IP_PROTO_TCP);
        let segment = parse_tcp(&packet.src, &packet.dst, packet.payload).unwrap();
        assert_eq!(segment, syn);
        let data = TcpSegment {
            seq: 0xffff_fff1,
            ack: 7,
            flags: TCP_FLAG_ACK | TCP_FLAG_PSH,
            mss: None,
            payload: b"zyros-tcp",
            ..syn
        };
        let len = build_tcp_frame(
            &OUR_MAC,
            &PEER_MAC,
            &GATEWAY_IP,
            &DEFAULT_IP,
            &data,
            &mut out,
        )
        .unwrap();
        let packet = parse_ipv4(&out[ETH_HEADER_BYTES..len], &DEFAULT_IP).unwrap();
        assert_eq!(
            parse_tcp(&packet.src, &packet.dst, packet.payload).unwrap(),
            data
        );
        // Sequence arithmetic wraps.
        assert!(tcp_seq_lt(0xffff_fff0, 5));
        assert!(!tcp_seq_lt(5, 0xffff_fff0));
        assert!(!tcp_seq_lt(5, 5));
    }

    #[test]
    fn tcp_drop_classes() {
        let syn = TcpSegment {
            src_port: 40001,
            dst_port: TCP_ECHO_PORT,
            seq: 1,
            ack: 0,
            flags: TCP_FLAG_SYN,
            window: TCP_WINDOW_BYTES,
            mss: Some(TCP_MSS_BYTES),
            payload: &[],
        };
        let mut out = [0u8; MAX_FRAME_BYTES];
        let len = build_tcp_frame(
            &OUR_MAC,
            &PEER_MAC,
            &GATEWAY_IP,
            &DEFAULT_IP,
            &syn,
            &mut out,
        )
        .unwrap();
        let at = ETH_HEADER_BYTES + IPV4_HEADER_BYTES;
        let segment = &out[at..len];
        assert_eq!(
            parse_tcp(&GATEWAY_IP, &DEFAULT_IP, &segment[..19]),
            Err(DropClass::Truncated)
        );
        let mut mutated = [0u8; 64];
        mutated[..segment.len()].copy_from_slice(segment);
        mutated[12] = 4 << 4; // offset below minimum
        assert_eq!(
            parse_tcp(&GATEWAY_IP, &DEFAULT_IP, &mutated[..segment.len()]),
            Err(DropClass::TcpOffset)
        );
        mutated[..segment.len()].copy_from_slice(segment);
        mutated[13] |= TCP_FLAG_FIN; // SYN+FIN
        assert_eq!(
            parse_tcp(&GATEWAY_IP, &DEFAULT_IP, &mutated[..segment.len()]),
            Err(DropClass::TcpFlags)
        );
        mutated[..segment.len()].copy_from_slice(segment);
        mutated[20] ^= 0xff; // MSS byte: checksum breaks
        assert_eq!(
            parse_tcp(&GATEWAY_IP, &DEFAULT_IP, &mutated[..segment.len()]),
            Err(DropClass::TcpChecksum)
        );
        let zero_port = TcpSegment { src_port: 0, ..syn };
        assert_eq!(
            build_tcp_frame(
                &OUR_MAC,
                &PEER_MAC,
                &GATEWAY_IP,
                &DEFAULT_IP,
                &zero_port,
                &mut out
            ),
            Err(BuildError::BadPort)
        );
    }

    #[test]
    fn dhcp_offer_ack_and_drops() {
        // NET-03 (ADR-130): build a Discover, answer
        // it with a crafted Offer, parse the lease;
        // xid/chaddr/cookie mutations are fields drops.
        let mut out = [0u8; 512];
        let len = build_dhcp_message(
            DHCP_DISCOVER,
            0x5a03_0001,
            &OUR_MAC,
            &[0; 4],
            &[0; 4],
            &mut out,
        )
        .unwrap();
        assert_eq!(len, 300);
        assert_eq!(out[0], 1);
        assert_eq!(&out[28..34], &OUR_MAC);
        let mut offer = [0u8; 300];
        offer[0] = 2;
        offer[1] = 1;
        offer[2] = 6;
        offer[4..8].copy_from_slice(&0x5a03_0001u32.to_be_bytes());
        offer[16..20].copy_from_slice(&[10, 0, 2, 20]);
        offer[28..34].copy_from_slice(&OUR_MAC);
        offer[236..240].copy_from_slice(&[99, 130, 83, 99]);
        let mut at = DHCP_FIXED_BYTES;
        for (code, value) in [
            (53u8, &[DHCP_OFFER][..]),
            (1, &[255, 255, 255, 0][..]),
            (3, &[10, 0, 2, 2][..]),
            (6, &[10, 0, 2, 53][..]),
            (51, &3600u32.to_be_bytes()[..]),
            (54, &[10, 0, 2, 2][..]),
        ] {
            offer[at] = code;
            offer[at + 1] = value.len() as u8;
            offer[at + 2..at + 2 + value.len()].copy_from_slice(value);
            at += 2 + value.len();
        }
        offer[at] = 255;
        let lease = parse_dhcp_reply(&offer, 0x5a03_0001, &OUR_MAC).unwrap();
        assert_eq!(lease.message_type, DHCP_OFFER);
        assert_eq!(lease.address, [10, 0, 2, 20]);
        assert_eq!(lease.mask, [255, 255, 255, 0]);
        assert_eq!(lease.gateway, [10, 0, 2, 2]);
        assert_eq!(lease.dns, [10, 0, 2, 53]);
        assert_eq!(lease.server, [10, 0, 2, 2]);
        assert_eq!(lease.lease_secs, 3600);
        assert_eq!(
            parse_dhcp_reply(&offer[..239], 0x5a03_0001, &OUR_MAC),
            Err(DropClass::Truncated)
        );
        assert_eq!(
            parse_dhcp_reply(&offer, 0x5a03_0002, &OUR_MAC),
            Err(DropClass::DhcpFields)
        );
        let mut mutated = offer;
        mutated[236] = 0;
        assert_eq!(
            parse_dhcp_reply(&mutated, 0x5a03_0001, &OUR_MAC),
            Err(DropClass::DhcpFields)
        );
        // Request carries requested address + server.
        let len = build_dhcp_message(
            DHCP_REQUEST,
            0x5a03_0001,
            &OUR_MAC,
            &[10, 0, 2, 20],
            &[10, 0, 2, 2],
            &mut out,
        )
        .unwrap();
        assert!(out[..len].windows(4).any(|w| w == [10, 0, 2, 20]));
    }

    #[test]
    fn dns_query_and_a_response() {
        // NET-03 (ADR-130): query build, A answer via
        // compression pointer, NXDOMAIN negative,
        // malformed shapes are fields drops.
        let mut out = [0u8; 128];
        let len = build_dns_query(0x5a03, b"example.test", &mut out).unwrap();
        assert_eq!(&out[12..26], b"\x07example\x04test\x00");
        assert_eq!(read_u16(&out, 2), 0x0100);
        assert!(build_dns_query(1, b"BAD.test", &mut out).is_err());
        assert!(dns_name_is_valid(b"a-b.example-1.test"));
        assert!(!dns_name_is_valid(b"-bad.test"));
        // Response: echo the question, one A answer
        // with a pointer to the question name.
        let mut resp = [0u8; 128];
        resp[..len].copy_from_slice(&out[..len]);
        write_u16(&mut resp, 2, 0x8180);
        write_u16(&mut resp, 6, 1);
        let mut at = len;
        resp[at] = 0xc0;
        resp[at + 1] = 12;
        write_u16(&mut resp, at + 2, DNS_TYPE_A);
        write_u16(&mut resp, at + 4, DNS_CLASS_IN);
        resp[at + 6..at + 10].copy_from_slice(&300u32.to_be_bytes());
        write_u16(&mut resp, at + 10, 4);
        resp[at + 12..at + 16].copy_from_slice(&[93, 184, 216, 34]);
        at += 16;
        assert_eq!(
            parse_dns_a_response(&resp[..at], 0x5a03),
            Ok(Some([93, 184, 216, 34]))
        );
        assert_eq!(
            parse_dns_a_response(&resp[..at], 0x5a04),
            Err(DropClass::DnsFields)
        );
        // NXDOMAIN: rcode 3, no answers.
        write_u16(&mut resp, 2, 0x8183);
        write_u16(&mut resp, 6, 0);
        assert_eq!(parse_dns_a_response(&resp[..len], 0x5a03), Ok(None));
        assert_eq!(
            parse_dns_a_response(&resp[..11], 0x5a03),
            Err(DropClass::Truncated)
        );
        // Answer rdlen past the message.
        write_u16(&mut resp, 2, 0x8180);
        write_u16(&mut resp, 6, 1);
        write_u16(&mut resp, len + 10, 64);
        assert_eq!(
            parse_dns_a_response(&resp[..at], 0x5a03),
            Err(DropClass::DnsFields)
        );
    }
}
