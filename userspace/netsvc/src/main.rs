// SPDX-License-Identifier: MIT OR Apache-2.0
//! NET-01 (ADR-112) netsvc: the supervised ring-3 net
//! service migrated from the hand-laid NW-03/NW-04
//! assembly blob to Rust userspace, keeping image id
//! 10, the supervisor table entry, grants, the IPC
//! request/reply wire format and the Ethernet/ARP/
//! IPv4/ICMP/UDP wire behaviour of the blob:
//!
//! - bring-up: net_recv deadline-bound probe (-EINVAL
//!   above 512 ticks, both NIC classes), net_mac
//!   (absent is a classed -ENOENT), gratuitous ARP
//!   when present, ack `[0xd0, pid, present]` on
//!   channel 1;
//! - requests on channel 3: op 1 status ->
//!   `[0xe1, present|link<<1, mac..]`, op 2 ping ->
//!   ARP resolve (single-entry cache, clean on
//!   restart because the process is new) plus four
//!   ICMP echoes with id/seq/payload/checksum
//!   validation, reply `[0xe2, replies, arp_ok,
//!   drops_delta, timeout]`; op 4 udp -> echo four
//!   exact datagrams addressed to port 7777, reply
//!   `[0xe3, echoes, present, drops_delta, timeout]`;
//!   op 3 stop -> exit 0; op 5 fabric -> one bounded
//!   FAB-02 listen window on UDP 7778 (ADR-122),
//!   reply `[0xe4, accepted, rejected, peer, health,
//!   drops, timeout, present]`. The timeout byte is the
//!   NET-01 append (0, or 1 when the overall deadline
//!   expired: the ETIMEDOUT class);
//! - inbound ARP/ICMP echo requests addressed to the
//!   node are answered while a ping or udp wait is in
//!   flight; other frames are classed drops counted
//!   in the reply delta.
//!
//! NET-01 overall deadlines: ping carries one
//! 512-tick total bound and udp one 1024-tick bound
//! across every frame wait, junk frame and ARP
//! retransmit (per-wait caps stay 64/512). The tick
//! clock is the ABI v0.12 `net_info` selector; each
//! wait shrinks to the remaining total, so no
//! operator command can wait indefinitely. A failed
//! frame send (TX queue full or link down, both
//! classed -EAGAIN in the kernel) is a counted drop
//! here, never a service death: the blob faulted on
//! it, the Rust service survives and the overall
//! deadline still bounds the command.
//!
//! Entry ABI v1: `rdi = pid`, `rsi = process magic`,
//! `rsp = STACK_TOP`.
#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::addr_of_mut;
use zyros_abi::sdk;
use zyros_abi::{EAGAIN, EINVAL, ENOENT, ETIMEDOUT, NODE_OP_FABRIC};
use zyros_device_model::fabric::{
    FabricEndpoint, InventorySummary, FABRIC_MAX_FRAME, FABRIC_SUMMARY_BYTES,
};
use zyros_device_model::HealthState;

const OUR_IP: [u8; 4] = [10, 0, 2, 15];
const MAX_FRAME: usize = 1514;
const CHAN_REQ: u64 = 3;
/// Overall operator-command bounds (ticks, 1 tick =
/// 1 ms) and per-wait caps; mirror the kernel model
/// constants in `src/net.rs` (ADR-112).
const PING_TOTAL_TICKS: u64 = 512;
const UDP_TOTAL_TICKS: u64 = 1024;
const PING_WAIT_CAP: u64 = 64;
const UDP_WAIT_CAP: u64 = 512;
/// FAB-02 (ADR-122): fabric listen window and port.
/// The window is operator-opened (`fabric` command),
/// bounded like the udp op; netsvc never listens in
/// the background. The key is a build-time TEST key,
/// published in source: it proves the authenticated
/// path end to end and is not a secret. Real key
/// provisioning/enrollment is deferred (ADR-122).
const FABRIC_PORT: u16 = 7778;
const FABRIC_TOTAL_TICKS: u64 = 1024;
const FABRIC_TEST_KEY: [u8; 32] = *b"zyros-fabric-test-key-0000000001";

/// Frame buffer and IPC scratch, in the RW segment
/// because syscall copy-in requires a writable NX
/// leaf. Single-threaded service: no aliasing.
static mut FRAME: [u8; MAX_FRAME] = [0; MAX_FRAME];
static mut IPC: [u8; 8] = [0; 8];
static mut MAC: [u8; 6] = [0; 6];
static mut PRESENT: bool = false;
static mut CACHE_IP: [u8; 4] = [0; 4];
static mut CACHE_MAC: [u8; 6] = [0; 6];
static mut CACHE_VALID: bool = false;
static mut DROPS: u64 = 0;
/// FAB-02 endpoint state persists across listen
/// windows (learned peer, replay nonce, counters)
/// for this netsvc incarnation; a restart resets it
/// (documented limit, ADR-122). peer_id 0 learns the
/// first authenticated sender.
static mut ENDPOINT: FabricEndpoint = FabricEndpoint::new(FABRIC_TEST_KEY, 0, 0);
static mut FAB_IN: [u8; FABRIC_MAX_FRAME] = [0; FABRIC_MAX_FRAME];
static mut FAB_OUT: [u8; FABRIC_MAX_FRAME] = [0; FABRIC_MAX_FRAME];
static mut NODE_BUF: [u8; 256] = [0; 256];

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    // A panic is a service failure: exit classed so
    // the supervisor restart policy applies, instead
    // of spinning in ring 3 forever.
    sdk::exit(96);
}

fn frame() -> &'static mut [u8; MAX_FRAME] {
    // SAFETY: single-threaded ring-3 service; FRAME is
    // this process's own RW page.
    unsafe { &mut *addr_of_mut!(FRAME) }
}

fn fab_in() -> &'static mut [u8; FABRIC_MAX_FRAME] {
    // SAFETY: see frame().
    unsafe { &mut *addr_of_mut!(FAB_IN) }
}

fn fab_out() -> &'static mut [u8; FABRIC_MAX_FRAME] {
    // SAFETY: see frame().
    unsafe { &mut *addr_of_mut!(FAB_OUT) }
}

fn ipc() -> &'static mut [u8; 8] {
    // SAFETY: see frame().
    unsafe { &mut *addr_of_mut!(IPC) }
}

fn mac() -> [u8; 6] {
    // SAFETY: see frame().
    unsafe { *addr_of_mut!(MAC) }
}

fn present() -> bool {
    // SAFETY: see frame().
    unsafe { *addr_of_mut!(PRESENT) }
}

fn drops() -> u64 {
    // SAFETY: see frame().
    unsafe { *addr_of_mut!(DROPS) }
}

fn note_drop() {
    // SAFETY: see frame().
    unsafe {
        *addr_of_mut!(DROPS) += 1;
    }
}

/// RFC 1071 checksum of `data`, returned as the value
/// to store big-endian in the checksum field (0 when
/// the field already verifies).
fn checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut index = 0;
    while index + 1 < data.len() {
        sum += u32::from(u16::from_be_bytes([data[index], data[index + 1]]));
        index += 2;
    }
    if index < data.len() {
        sum += u32::from(data[index]) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// FAB-02: checksum over pseudo-header + segment
/// (variable UDP length), same RFC 1071 fold.
fn checksum2(first: &[u8], second: &[u8]) -> u16 {
    fn sum(data: &[u8], mut acc: u32) -> u32 {
        let mut index = 0;
        while index + 1 < data.len() {
            acc += u32::from(u16::from_be_bytes([data[index], data[index + 1]]));
            index += 2;
        }
        if index < data.len() {
            acc += u32::from(data[index]) << 8;
        }
        acc
    }
    let mut total = sum(second, sum(first, 0));
    while total >> 16 != 0 {
        total = (total & 0xffff) + (total >> 16);
    }
    !(total as u16)
}

fn put_checksum(frame: &mut [u8], field: usize, start: usize, len: usize) {
    frame[field] = 0;
    frame[field + 1] = 0;
    let value = checksum(&frame[start..start + len]);
    frame[field..field + 2].copy_from_slice(&value.to_be_bytes());
}

/// Send the first `len` frame bytes. A classed
/// refusal (TX full / link down) is a counted drop,
/// never fatal (NET-01).
fn send_frame(len: usize) -> bool {
    if sdk::net_send(&frame()[..len]) == Ok(len) {
        true
    } else {
        note_drop();
        false
    }
}

fn send_ipc() {
    if sdk::send(zyros_abi::CHAN_CONSOLE_IN, ipc()) != Ok(8) {
        sdk::exit(95);
    }
}

/// One overall operation deadline (NET-01): the total
/// bound never resets; each wait shrinks to what
/// remains of it.
struct Deadline {
    end_tick: u64,
}

enum Wait {
    Frame(usize),
    /// Per-wait cap expired, total budget remains.
    Again,
    /// Overall deadline expired: ETIMEDOUT class.
    Timeout,
}

impl Deadline {
    fn start(total_ticks: u64) -> Self {
        let now = sdk::net_info(zyros_abi::NET_INFO_TICK).unwrap_or(0);
        Self {
            end_tick: now.saturating_add(total_ticks),
        }
    }

    fn remaining(&self) -> u64 {
        let now = sdk::net_info(zyros_abi::NET_INFO_TICK).unwrap_or(self.end_tick);
        self.end_tick.saturating_sub(now)
    }

    /// Block for one frame, at most `per_wait_cap`
    /// ticks and never past the overall deadline.
    fn recv(&self, per_wait_cap: u64) -> Wait {
        let remaining = self.remaining();
        if remaining == 0 {
            return Wait::Timeout;
        }
        let cap = per_wait_cap.min(remaining).min(UDP_WAIT_CAP);
        match sdk::net_recv(frame(), cap) {
            Ok(len) => Wait::Frame(len),
            Err(error) if error.0 == EAGAIN => {
                if self.remaining() == 0 {
                    Wait::Timeout
                } else {
                    Wait::Again
                }
            }
            // Any other class (absent raced, bad buffer
            // cannot happen by construction) is bounded
            // by the same deadline, never a spin: the
            // caller loops and the total still expires.
            Err(_) => {
                if self.remaining() == 0 {
                    Wait::Timeout
                } else {
                    Wait::Again
                }
            }
        }
    }
}

/// Build a 60-byte ARP frame (request when `opcode`
/// is 1 with broadcast destination, gratuitous when
/// target is us) into the frame buffer.
fn build_arp(opcode: u16, dst_mac: [u8; 6], target_mac: [u8; 6], target_ip: [u8; 4]) {
    let f = frame();
    f[..60].fill(0);
    f[0..6].copy_from_slice(&dst_mac);
    f[6..12].copy_from_slice(&mac());
    f[12..14].copy_from_slice(&0x0806u16.to_be_bytes());
    f[14..16].copy_from_slice(&1u16.to_be_bytes());
    f[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
    f[18] = 6;
    f[19] = 4;
    f[20..22].copy_from_slice(&opcode.to_be_bytes());
    f[22..28].copy_from_slice(&mac());
    f[28..32].copy_from_slice(&OUR_IP);
    f[32..38].copy_from_slice(&target_mac);
    f[38..42].copy_from_slice(&target_ip);
}

/// Validate an IPv4/ICMP frame addressed to us
/// (ethertype, dst MAC, version/IHL, total length,
/// protocol, dst IP, both checksums), as the blob's
/// check_ipv4_icmp did.
fn check_ipv4_icmp(len: usize) -> bool {
    let f = frame();
    if len < 42 || f[12..14] != [0x08, 0x00] || f[0..6] != mac() || f[14] != 0x45 {
        return false;
    }
    let total = usize::from(u16::from_be_bytes([f[16], f[17]]));
    if total < 28 || total + 14 > len || f[23] != 1 || f[30..34] != OUR_IP {
        return false;
    }
    if checksum(&f[14..34]) != 0 {
        return false;
    }
    checksum(&f[34..14 + total]) == 0
}

/// Inbound frame that is not the awaited reply:
/// answer an ARP request or ICMP echo request
/// addressed to us, else count a classed drop.
fn handle_inbound(len: usize) {
    let f = frame();
    if len < 42 {
        note_drop();
        return;
    }
    if f[12..14] == [0x08, 0x06] {
        // ARP request for our IP?
        if f[14..16] != [0, 1]
            || f[16..18] != [0x08, 0x00]
            || f[18] != 6
            || f[19] != 4
            || f[20..22] != [0, 1]
            || f[38..42] != OUR_IP
        {
            note_drop();
            return;
        }
        let sender_mac: [u8; 6] = f[22..28].try_into().unwrap();
        let sender_ip: [u8; 4] = f[28..32].try_into().unwrap();
        f[0..6].copy_from_slice(&sender_mac);
        f[6..12].copy_from_slice(&mac());
        f[20..22].copy_from_slice(&2u16.to_be_bytes());
        f[32..38].copy_from_slice(&sender_mac);
        f[38..42].copy_from_slice(&sender_ip);
        f[22..28].copy_from_slice(&mac());
        f[28..32].copy_from_slice(&OUR_IP);
        // The blob answered with a fixed 60-byte frame.
        send_frame(60);
        return;
    }
    if f[12..14] == [0x08, 0x00] && check_ipv4_icmp(len) && f[34] == 8 && f[35] == 0 {
        // Echo reply in place: swap MAC/IP, type 0,
        // recompute both checksums, send the full
        // received length (padding preserved).
        let src_mac: [u8; 6] = f[6..12].try_into().unwrap();
        let src_ip: [u8; 4] = f[26..30].try_into().unwrap();
        f[0..6].copy_from_slice(&src_mac);
        f[6..12].copy_from_slice(&mac());
        f[26..30].copy_from_slice(&OUR_IP);
        f[30..34].copy_from_slice(&src_ip);
        f[34] = 0;
        let total = usize::from(u16::from_be_bytes([f[16], f[17]]));
        put_checksum(f, 24, 14, 20);
        put_checksum(f, 36, 34, total - 20);
        send_frame(len);
        return;
    }
    note_drop();
}

/// Awaited ARP reply for `target`? Validate and
/// cache the sender MAC (single-entry cache).
fn handle_arp_reply(len: usize, target: [u8; 4]) -> bool {
    let f = frame();
    if len < 42
        || f[12..14] != [0x08, 0x06]
        || f[14..16] != [0, 1]
        || f[16..18] != [0x08, 0x00]
        || f[18] != 6
        || f[19] != 4
        || f[20..22] != [0, 2]
        || f[28..32] != target
        || f[38..42] != OUR_IP
    {
        return false;
    }
    // SAFETY: single-threaded service statics.
    unsafe {
        *addr_of_mut!(CACHE_MAC) = f[22..28].try_into().unwrap();
        *addr_of_mut!(CACHE_IP) = target;
        *addr_of_mut!(CACHE_VALID) = true;
    }
    true
}

/// Awaited ICMP echo reply for `seq` from `target`?
fn handle_echo_reply(len: usize, target: [u8; 4], seq: u16) -> bool {
    let f = frame();
    if len != 74 || !check_ipv4_icmp(len) {
        return false;
    }
    if f[26..30] != target || f[34] != 0 || f[35] != 0 {
        return false;
    }
    if f[38..40] != 0x1234u16.to_be_bytes() || f[40..42] != seq.to_be_bytes() {
        return false;
    }
    f[42..74].iter().enumerate().all(|(i, b)| *b == i as u8)
}

/// Build the 74-byte ICMP echo request for `seq`.
fn build_echo(target: [u8; 4], seq: u16) {
    // SAFETY: single-threaded service statics.
    let dst_mac = unsafe { *addr_of_mut!(CACHE_MAC) };
    let f = frame();
    f[..74].fill(0);
    f[0..6].copy_from_slice(&dst_mac);
    f[6..12].copy_from_slice(&mac());
    f[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    f[14] = 0x45;
    f[16..18].copy_from_slice(&60u16.to_be_bytes());
    f[18..20].copy_from_slice(&(0x5a00 + seq).to_be_bytes());
    f[22] = 64;
    f[23] = 1;
    f[26..30].copy_from_slice(&OUR_IP);
    f[30..34].copy_from_slice(&target);
    put_checksum(f, 24, 14, 20);
    f[34] = 8;
    f[38..40].copy_from_slice(&0x1234u16.to_be_bytes());
    f[40..42].copy_from_slice(&seq.to_be_bytes());
    for i in 0..32 {
        f[42 + i] = i as u8;
    }
    put_checksum(f, 36, 34, 40);
}

fn op_ping(target: [u8; 4]) {
    let drops_start = drops();
    let mut replies = 0u8;
    let mut arp_ok = 0u8;
    let mut timeout = 0u8;
    if present() {
        let deadline = Deadline::start(PING_TOTAL_TICKS);
        // ARP resolve, retransmitting on per-wait
        // expiry until the overall deadline (NET-01).
        // SAFETY: single-threaded service statics.
        let cached = unsafe { *addr_of_mut!(CACHE_VALID) && *addr_of_mut!(CACHE_IP) == target };
        if cached {
            arp_ok = 1;
        } else {
            'arp: loop {
                build_arp(1, [0xff; 6], [0; 6], target);
                send_frame(60);
                loop {
                    match deadline.recv(PING_WAIT_CAP) {
                        Wait::Frame(len) => {
                            if handle_arp_reply(len, target) {
                                arp_ok = 1;
                                break 'arp;
                            }
                            handle_inbound(len);
                        }
                        Wait::Again => continue 'arp,
                        Wait::Timeout => {
                            timeout = 1;
                            break 'arp;
                        }
                    }
                }
            }
        }
        if arp_ok == 1 {
            for seq in 1..=4u16 {
                build_echo(target, seq);
                send_frame(74);
                loop {
                    match deadline.recv(PING_WAIT_CAP) {
                        Wait::Frame(len) => {
                            if handle_echo_reply(len, target, seq) {
                                replies += 1;
                                break;
                            }
                            handle_inbound(len);
                        }
                        // Per-seq wait expired: count the
                        // miss and try the next sequence
                        // while total budget remains.
                        Wait::Again => break,
                        Wait::Timeout => {
                            timeout = 1;
                            break;
                        }
                    }
                }
                if timeout == 1 {
                    break;
                }
            }
        }
    }
    let msg = ipc();
    msg[0] = 0xe2;
    msg[1] = replies;
    msg[2] = arp_ok;
    msg[3] = (drops() - drops_start) as u8;
    msg[4] = timeout;
    msg[5..8].fill(0);
    send_ipc();
}

/// Awaited UDP echo datagram for `seq`? Validate the
/// exact 74-byte frame before mutating anything; on
/// success swap MAC/IP/ports in place (payload
/// untouched, echo byte-exact), recompute checksums
/// and send. False: not the awaited datagram (the
/// caller classifies it through the inbound path).
fn handle_udp_echo(len: usize, seq: u16) -> bool {
    let f = frame();
    if len != 74
        || f[12..14] != [0x08, 0x00]
        || f[0..6] != mac()
        || f[6] & 1 != 0
        || f[14] != 0x45
        || f[16..18] != 60u16.to_be_bytes()
        || f[20] & 0xbf != 0
        || f[22] == 0
        || f[23] != 17
        || f[30..34] != OUR_IP
        || f[26] == 0
        || f[26] >= 224
        || f[26..30] == OUR_IP
        || f[34..36] == [0, 0]
        || f[36..38] != 7777u16.to_be_bytes()
        || f[38..40] != 40u16.to_be_bytes()
    {
        return false;
    }
    // Payload: "ZYROS-UDP-ECHO-" + seq digit +
    // pattern bytes 16..31 at +42.
    if &f[42..56] != b"ZYROS-UDP-ECHO" || f[56] != b'-' || f[57] != b'0' + seq as u8 {
        return false;
    }
    if !f[58..74]
        .iter()
        .enumerate()
        .all(|(i, b)| *b == (i + 16) as u8)
    {
        return false;
    }
    if checksum(&f[14..34]) != 0 {
        return false;
    }
    // UDP checksum must verify when present (zero is
    // accepted per RFC 768, NW-01 model).
    if f[40..42] != [0, 0] && udp_checksum(f) != 0 {
        return false;
    }
    let src_mac: [u8; 6] = f[6..12].try_into().unwrap();
    let src_ip: [u8; 4] = f[26..30].try_into().unwrap();
    let src_port: [u8; 2] = f[34..36].try_into().unwrap();
    f[0..6].copy_from_slice(&src_mac);
    f[6..12].copy_from_slice(&mac());
    f[26..30].copy_from_slice(&OUR_IP);
    f[30..34].copy_from_slice(&src_ip);
    f[34..36].copy_from_slice(&7777u16.to_be_bytes());
    f[36..38].copy_from_slice(&src_port);
    f[22] = 64;
    put_checksum(f, 24, 14, 20);
    f[40] = 0;
    f[41] = 0;
    let mut value = udp_checksum(f);
    if value == 0 {
        value = 0xffff;
    }
    f[40..42].copy_from_slice(&value.to_be_bytes());
    send_frame(74);
    true
}

/// UDP pseudo-header checksum over the frame's
/// current src/dst/segment (52 bytes of checksum
/// input), as the blob built at its scratch slot.
fn udp_checksum(f: &[u8; MAX_FRAME]) -> u16 {
    let mut scratch = [0u8; 52];
    scratch[0..4].copy_from_slice(&f[26..30]);
    scratch[4..8].copy_from_slice(&f[30..34]);
    scratch[9] = 17;
    scratch[10..12].copy_from_slice(&40u16.to_be_bytes());
    scratch[12..52].copy_from_slice(&f[34..74]);
    checksum(&scratch)
}

fn op_udp() {
    let drops_start = drops();
    let mut echoes = 0u8;
    let mut timeout = 0u8;
    if present() {
        let deadline = Deadline::start(UDP_TOTAL_TICKS);
        let mut seq = 1u16;
        while seq <= 4 {
            match deadline.recv(UDP_WAIT_CAP) {
                Wait::Frame(len) => {
                    if handle_udp_echo(len, seq) {
                        echoes += 1;
                        seq += 1;
                    } else {
                        handle_inbound(len);
                    }
                }
                // Per-wait cap expired with total budget
                // left (slow peer): keep waiting inside
                // the same overall bound.
                Wait::Again => {}
                Wait::Timeout => {
                    timeout = 1;
                    break;
                }
            }
        }
    }
    let msg = ipc();
    msg[0] = 0xe3;
    msg[1] = echoes;
    msg[2] = u8::from(present());
    msg[3] = (drops() - drops_start) as u8;
    msg[4] = timeout;
    msg[5..8].fill(0);
    send_ipc();
}

/// FAB-02: validate one inbound UDP datagram to the
/// fabric port; on success copy the payload into
/// FAB_IN and return (payload_len, src_mac, src_ip,
/// src_port). Anything else is not fabric traffic.
fn parse_fabric_udp(len: usize) -> Option<(usize, [u8; 6], [u8; 4], u16, bool)> {
    let f = frame();
    // Destination is us or broadcast (window-start
    // Hello); source MAC must be another unicast node.
    // Source IP may equal ours: two native nodes share
    // the static address today, identity is the fabric
    // node id + MAC, not the IP (ADR-122 limit).
    if len < 42 + 61
        || f[12..14] != [0x08, 0x00]
        || (f[0..6] != mac() && f[0..6] != [0xff; 6])
        || f[6] & 1 != 0
        || f[6..12] == mac()
        || f[14] != 0x45
        || f[23] != 17
        || (f[30..34] != OUR_IP && f[30..34] != [255; 4])
        || f[26] == 0
        || f[26] >= 224
        || f[34..36] == [0, 0]
        || f[36..38] != FABRIC_PORT.to_be_bytes()
    {
        return None;
    }
    let ip_total = usize::from(u16::from_be_bytes([f[16], f[17]]));
    let udp_len = usize::from(u16::from_be_bytes([f[38], f[39]]));
    if ip_total < 20 + 8 + 61
        || 14 + ip_total > len
        || udp_len != ip_total - 20
        || udp_len - 8 > FABRIC_MAX_FRAME
    {
        return None;
    }
    if checksum(&f[14..34]) != 0 {
        return None;
    }
    if f[40..42] != [0, 0] {
        let mut pseudo = [0u8; 12];
        pseudo[0..4].copy_from_slice(&f[26..30]);
        pseudo[4..8].copy_from_slice(&f[30..34]);
        pseudo[9] = 17;
        pseudo[10..12].copy_from_slice(&f[38..40]);
        if checksum2(&pseudo, &f[34..14 + ip_total]) != 0 {
            return None;
        }
    }
    let payload_len = udp_len - 8;
    let src_mac: [u8; 6] = f[6..12].try_into().unwrap();
    let src_ip: [u8; 4] = f[26..30].try_into().unwrap();
    let src_port = u16::from_be_bytes([f[34], f[35]]);
    fab_in()[..payload_len].copy_from_slice(&f[42..42 + payload_len]);
    Some((payload_len, src_mac, src_ip, src_port, f[0..6] == [0xff; 6]))
}

/// FAB-02: send FAB_OUT[..len] as one UDP datagram
/// from the fabric port to the peer.
fn send_fabric_udp(len: usize, dst_mac: [u8; 6], dst_ip: [u8; 4], dst_port: u16) {
    let f = frame();
    let total = 14 + 20 + 8 + len;
    f[..total].fill(0);
    f[0..6].copy_from_slice(&dst_mac);
    f[6..12].copy_from_slice(&mac());
    f[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    f[14] = 0x45;
    f[16..18].copy_from_slice(&((20 + 8 + len) as u16).to_be_bytes());
    f[18..20].copy_from_slice(&0x5a02u16.to_be_bytes());
    f[22] = 64;
    f[23] = 17;
    f[26..30].copy_from_slice(&OUR_IP);
    f[30..34].copy_from_slice(&dst_ip);
    put_checksum(f, 24, 14, 20);
    f[34..36].copy_from_slice(&FABRIC_PORT.to_be_bytes());
    f[36..38].copy_from_slice(&dst_port.to_be_bytes());
    f[38..40].copy_from_slice(&((8 + len) as u16).to_be_bytes());
    f[42..42 + len].copy_from_slice(&fab_out()[..len]);
    let mut pseudo = [0u8; 12];
    pseudo[0..4].copy_from_slice(&OUR_IP);
    pseudo[4..8].copy_from_slice(&dst_ip);
    pseudo[9] = 17;
    pseudo[10..12].copy_from_slice(&((8 + len) as u16).to_be_bytes());
    let mut value = checksum2(&pseudo, &frame()[34..total]);
    if value == 0 {
        value = 0xffff;
    }
    frame()[40..42].copy_from_slice(&value.to_be_bytes());
    send_frame(total);
}

/// FAB-02 (ADR-122): one bounded fabric listen
/// window. The kernel builds the live inventory
/// summary (NODE_OP_FABRIC); netsvc seals/handles
/// frames with the device-model endpoint and answers
/// Hello with its own Hello, ObserveRequest with the
/// policy-gated response/denial. Reply [0xe4,
/// accepted_delta, rejected_delta, peer_known,
/// peer_health_code, drops_delta, timeout, present];
/// timeout=1 means the window elapsed with no
/// accepted frame.
fn op_fabric() {
    let drops_start = drops();
    // SAFETY: single-threaded service statics.
    let endpoint = unsafe { &mut *addr_of_mut!(ENDPOINT) };
    let accepted_start = endpoint.accepted;
    let rejected_start = endpoint.rejected;
    let mut timeout = 0u8;
    if present() {
        let tick = sdk::net_info(zyros_abi::NET_INFO_TICK).unwrap_or(0);
        // Live summary from the kernel; in the demo
        // scenario SYS_NODE is unavailable and the
        // summary is honestly unknown/zero.
        let summary = {
            // SAFETY: single-threaded service statics.
            let buf = unsafe { &mut *addr_of_mut!(NODE_BUF) };
            match sdk::node_line(buf, NODE_OP_FABRIC) {
                Ok(len) if len == FABRIC_SUMMARY_BYTES => InventorySummary::decode(&buf[..len])
                    .unwrap_or(InventorySummary {
                        node_id: 0,
                        boot_count: 0,
                        uptime_ticks: tick,
                        health: HealthState::Unknown,
                        device_count: 0,
                        workload_count: 0,
                        capabilities: 0,
                    }),
                _ => InventorySummary {
                    node_id: 0,
                    boot_count: 0,
                    uptime_ticks: tick,
                    health: HealthState::Unknown,
                    device_count: 0,
                    workload_count: 0,
                    capabilities: 0,
                },
            }
        };
        if summary.node_id != 0 {
            endpoint.own_id = summary.node_id;
        }
        endpoint.seed_tx_nonce(tick);
        // Announce ourselves: broadcast Hello so a peer
        // node in its own window learns us and answers
        // unicast. A refused send is a counted drop.
        let hello_len = endpoint.hello_summary(&summary, fab_out());
        send_fabric_udp(hello_len, [0xff; 6], [255; 4], FABRIC_PORT);
        let deadline = Deadline::start(FABRIC_TOTAL_TICKS);
        loop {
            match deadline.recv(UDP_WAIT_CAP) {
                Wait::Frame(len) => match parse_fabric_udp(len) {
                    Some((payload_len, src_mac, src_ip, src_port, broadcast)) => {
                        let kind = fab_in()[5];
                        let input: &[u8] = &fab_in()[..payload_len];
                        let out = fab_out();
                        let now = sdk::net_info(zyros_abi::NET_INFO_TICK).unwrap_or(tick);
                        match endpoint.handle_summary(&input[..payload_len], &summary, now, out) {
                            Ok(Some(reply_len)) => {
                                send_fabric_udp(reply_len, src_mac, src_ip, src_port)
                            }
                            Ok(None) if kind == 1 && broadcast => {
                                // Broadcast Hello: answer
                                // unicast with our own Hello
                                // summary. Unicast Hello is
                                // the answer; replying again
                                // would ping-pong.
                                let reply_len = endpoint.hello_summary(&summary, fab_out());
                                send_fabric_udp(reply_len, src_mac, src_ip, src_port);
                            }
                            Ok(None) => {}
                            Err(_) => {}
                        }
                    }
                    None => handle_inbound(len),
                },
                Wait::Again => {}
                Wait::Timeout => break,
            }
        }
        if endpoint.accepted == accepted_start {
            timeout = 1;
        }
    }
    let peer_health = match endpoint.peer_summary {
        Some(summary) => match summary.health {
            HealthState::Healthy => 0,
            HealthState::Degraded => 1,
            HealthState::Failed => 2,
            HealthState::Absent => 3,
            HealthState::Stopped => 4,
            HealthState::Unknown => 5,
        },
        None => 5,
    };
    let msg = ipc();
    msg[0] = 0xe4;
    msg[1] = (endpoint.accepted - accepted_start).min(255) as u8;
    msg[2] = (endpoint.rejected - rejected_start).min(255) as u8;
    msg[3] = u8::from(endpoint.peer_id != 0);
    msg[4] = peer_health;
    msg[5] = (drops() - drops_start) as u8;
    msg[6] = timeout;
    msg[7] = u8::from(present());
    send_ipc();
}

fn op_status() {
    // NET-01: link state rides bit 1 of the present
    // byte (append-only reply extension; absent NIC
    // is present=0, link=0 without a query).
    let link = if present() {
        sdk::net_info(zyros_abi::NET_INFO_LINK).unwrap_or(0) as u8
    } else {
        0
    };
    let msg = ipc();
    msg[0] = 0xe1;
    msg[1] = u8::from(present()) | (link << 1);
    msg[2..8].copy_from_slice(&mac());
    send_ipc();
}

#[no_mangle]
pub extern "C" fn _start(pid: u64, magic: u64) -> ! {
    if !sdk::verify_entry(pid, magic) || sdk::getpid() != pid {
        sdk::exit(94);
    }
    // ABI deadline-bound probe: 513 ticks is -EINVAL
    // for the grant holder in both NIC classes
    // (argument validation precedes the absent class);
    // no park, no frame consumed.
    if sdk::net_recv(frame(), 513) != Err(sdk::Error(EINVAL)) {
        sdk::exit(94);
    }
    match sdk::net_mac() {
        Ok(packed) => {
            // SAFETY: single-threaded service statics.
            unsafe {
                *addr_of_mut!(MAC) = packed.to_le_bytes()[..6].try_into().unwrap();
                *addr_of_mut!(PRESENT) = true;
            }
            // Gratuitous ARP announcement (sender =
            // target). A refused send (link down) is a
            // counted drop, not a death (NET-01): the
            // service still acks and serves status.
            build_arp(1, [0xff; 6], mac(), OUR_IP);
            send_frame(60);
        }
        Err(error) if error.0 == ENOENT => {}
        Err(_) => sdk::exit(94),
    }
    // Ack [0xd0, pid, present] on channel 1.
    let msg = ipc();
    msg[0] = 0xd0;
    msg[1] = pid as u8;
    msg[2] = u8::from(present());
    msg[3..8].fill(0);
    send_ipc();
    // Request loop on channel 3. The stop op exits 0
    // (clean supervised stop); an unknown op is a
    // classed service failure (exit 95, restart
    // policy applies), never a hang.
    // IPC recv cap must equal the 128-byte frame.
    let mut req = [0u8; 128];
    loop {
        if sdk::recv(CHAN_REQ, &mut req) != Ok(8) || req[0] != 0xe0 {
            sdk::exit(95);
        }
        match req[1] {
            1 => op_status(),
            2 => op_ping(req[2..6].try_into().unwrap()),
            3 => sdk::exit(0),
            4 => op_udp(),
            5 => op_fabric(),
            _ => sdk::exit(95),
        }
    }
}

// ETIMEDOUT is the class the timeout reply byte
// names; keep the constant referenced so the wire
// class and the ABI errno cannot drift silently.
const _: i64 = ETIMEDOUT;
