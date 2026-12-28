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
//!   drops, timeout, present]`; op 6 tcp-server ->
//!   one bounded echo connection on port 7779, op 7
//!   tcp-client -> connect/pattern/verified-echo/
//!   close to req[2..6]:req[6..8], both reply
//!   `[0xe5, result, bytes_lo, bytes_hi, rtx, drops,
//!   timeout, present]` (NET-02, ADR-129); op 8 dhcp
//!   -> one DORA exchange, lease applied to the
//!   service config, reply `[0xe6, result, ip, gw,
//!   dns, lease_secs_be, drops, timeout, present]`
//!   (21 bytes); op 9 dns -> A-record resolve of the
//!   name in req[2..], reply `[0xe7, result, ip,
//!   drops, timeout, present]` (9 bytes) (NET-03,
//!   ADR-130). The
//!   timeout byte is the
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
    hmac_sha256, FabricEndpoint, InventorySummary, FABRIC_MAX_FRAME, FABRIC_SUMMARY_BYTES,
};
use zyros_device_model::HealthState;

/// Static defaults before any DHCP lease (slirp
/// subnet); NET-03 (ADR-130) a lease replaces them
/// in the config statics below for this netsvc
/// incarnation. A restart returns to the defaults
/// (documented limit: no lease persistence).
const DEFAULT_IP: [u8; 4] = [10, 0, 2, 15];
const DEFAULT_MASK: [u8; 4] = [255, 255, 255, 0];
const DEFAULT_GATEWAY: [u8; 4] = [10, 0, 2, 2];
const DEFAULT_DNS: [u8; 4] = [10, 0, 2, 3];
const MAX_FRAME: usize = 1514;
const CHAN_REQ: u64 = 3;
/// Overall operator-command bounds (ticks, 1 tick =
/// 1 ms) and per-wait caps; mirror the kernel model
/// constants in `src/net.rs` (ADR-112).
const PING_TOTAL_TICKS: u64 = 512;
const UDP_TOTAL_TICKS: u64 = 1024;
const PING_WAIT_CAP: u64 = 64;
const UDP_WAIT_CAP: u64 = 512;
/// FAB-02 (ADR-122) fabric listen window and port,
/// hardened by SEC-01 (ADR-132): the window is
/// operator-opened (`fabric` command), bounded like
/// the udp op; netsvc never listens in the
/// background. No key is compiled in: init loads
/// the operator-provisioned key from the persistent
/// object store and passes it in the op-5 request;
/// without a provisioned key init refuses before
/// any request reaches netsvc.
const FABRIC_PORT: u16 = 7778;
const FABRIC_TOTAL_TICKS: u64 = 1024;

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
static mut ENDPOINT: FabricEndpoint = FabricEndpoint::new([0; 32], 0, 0, 0);
/// SEC-01: the provisioned key currently loaded in
/// ENDPOINT (zero = none yet). A different key in
/// an op-5 request re-provisions the endpoint and
/// forgets any established peer.
static mut FABRIC_KEY: [u8; 32] = [0; 32];
static mut FAB_IN: [u8; FABRIC_MAX_FRAME] = [0; FABRIC_MAX_FRAME];
static mut FAB_OUT: [u8; FABRIC_MAX_FRAME] = [0; FABRIC_MAX_FRAME];
static mut NODE_BUF: [u8; 256] = [0; 256];
/// NET-03 lease configuration (ADR-130).
static mut CFG_IP: [u8; 4] = DEFAULT_IP;
static mut CFG_MASK: [u8; 4] = DEFAULT_MASK;
static mut CFG_GATEWAY: [u8; 4] = DEFAULT_GATEWAY;
static mut CFG_DNS: [u8; 4] = DEFAULT_DNS;

fn our_ip() -> [u8; 4] {
    // SAFETY: single-threaded service statics.
    unsafe { *addr_of_mut!(CFG_IP) }
}

fn cfg_mask() -> [u8; 4] {
    // SAFETY: single-threaded service statics.
    unsafe { *addr_of_mut!(CFG_MASK) }
}

fn gateway_ip() -> [u8; 4] {
    // SAFETY: single-threaded service statics.
    unsafe { *addr_of_mut!(CFG_GATEWAY) }
}

fn dns_ip() -> [u8; 4] {
    // SAFETY: single-threaded service statics.
    unsafe { *addr_of_mut!(CFG_DNS) }
}

/// On-subnet test under the configured mask: the
/// next hop is the target itself on-subnet, else
/// the configured gateway (NET-03; NET-02 used a
/// fixed /24 + slirp gateway).
fn next_hop(target: [u8; 4]) -> [u8; 4] {
    let (ip, mask) = (our_ip(), cfg_mask());
    let same = (0..4).all(|i| target[i] & mask[i] == ip[i] & mask[i]);
    if same {
        target
    } else {
        gateway_ip()
    }
}

/// SEC-01 (ADR-132) randomness: HMAC-SHA-256 DRBG
/// seeded from RDRAND when the CPU offers it, else
/// from TSC/tick/MAC mixing (weaker, documented in
/// ADR-132; QEMU qemu64 has no RDRAND). Outputs
/// randomize TCP ISNs, DNS id/source port, DHCP xid
/// and fabric session/challenge entropy, replacing
/// the tick-derived predictable values.
static mut RNG_STATE: [u8; 32] = [0; 32];
static mut RNG_COUNTER: u64 = 0;
static mut RNG_SEEDED: bool = false;

fn rdrand64() -> Option<u64> {
    // CPUID.01H:ECX bit 30 advertises RDRAND.
    let ecx: u32;
    // SAFETY: CPUID is unprivileged; rbx is preserved
    // by the compiler around the instruction.
    unsafe {
        core::arch::asm!(
            "push rbx",
            "cpuid",
            "pop rbx",
            inout("eax") 1u32 => _,
            out("ecx") ecx,
            out("edx") _,
            options(nomem, nostack)
        );
    }
    if ecx & (1 << 30) == 0 {
        return None;
    }
    for _ in 0..10 {
        let value: u64;
        let ok: u8;
        // SAFETY: RDRAND advertised above; CF reports
        // success. Ring-3 execution is permitted.
        unsafe {
            core::arch::asm!(
                "rdrand {value}",
                "setc {ok}",
                value = out(reg) value,
                ok = out(reg_byte) ok,
                options(nomem, nostack)
            );
        }
        if ok != 0 {
            return Some(value);
        }
    }
    None
}

fn tsc() -> u64 {
    let lo: u32;
    let hi: u32;
    // SAFETY: RDTSC is unprivileged unless CR4.TSD;
    // the kernel does not set TSD (ADR-132).
    unsafe {
        core::arch::asm!(
            "rdtsc",
            out("eax") lo,
            out("edx") hi,
            options(nomem, nostack)
        );
    }
    (u64::from(hi) << 32) | u64::from(lo)
}

fn entropy64(salt: u64) -> u64 {
    if let Some(value) = rdrand64() {
        return value ^ salt.rotate_left(23);
    }
    // Fallback mixing (no RDRAND): TSC jitter, tick
    // and MAC. Unpredictable to an off-path peer who
    // cannot observe boot timing exactly, but not a
    // substitute for hardware entropy (ADR-132).
    let mut z = tsc()
        ^ tick_now().rotate_left(31)
        ^ salt
        ^ u64::from_le_bytes([
            mac()[0],
            mac()[1],
            mac()[2],
            mac()[3],
            mac()[4],
            mac()[5],
            0x5a,
            0x02,
        ]);
    z ^= z >> 33;
    z = z.wrapping_mul(0xff51_afd7_ed55_8ccd);
    z ^= z >> 33;
    z = z.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    z ^ (z >> 33)
}

fn rng_seed() {
    // SAFETY: single-threaded service statics.
    unsafe {
        if *addr_of_mut!(RNG_SEEDED) {
            return;
        }
        let mut seed = [0u8; 32];
        for index in 0..4 {
            seed[index * 8..index * 8 + 8]
                .copy_from_slice(&entropy64(0x5ec0_0001 + index as u64).to_le_bytes());
        }
        *addr_of_mut!(RNG_STATE) = hmac_sha256(&seed, b"zyros-netsvc-drbg-v1");
        *addr_of_mut!(RNG_SEEDED) = true;
    }
}

/// Next 64 DRBG bits; reseeds from fresh entropy
/// every 1024 outputs and rekeys on every output.
fn random_u64() -> u64 {
    rng_seed();
    // SAFETY: single-threaded service statics.
    unsafe {
        let counter = *addr_of_mut!(RNG_COUNTER) + 1;
        *addr_of_mut!(RNG_COUNTER) = counter;
        if counter % 1024 == 0 {
            let fresh = entropy64(counter);
            let state = *addr_of_mut!(RNG_STATE);
            *addr_of_mut!(RNG_STATE) = hmac_sha256(&state, &fresh.to_le_bytes());
        }
        let state = *addr_of_mut!(RNG_STATE);
        let block = hmac_sha256(&state, &counter.to_le_bytes());
        *addr_of_mut!(RNG_STATE) = hmac_sha256(&state, b"zyros-netsvc-drbg-rekey");
        u64::from_le_bytes(block[..8].try_into().unwrap())
    }
}

/// Random ephemeral source port (49152..=65535).
fn random_port() -> u16 {
    49152 + (random_u64() % 16384) as u16
}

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
    f[28..32].copy_from_slice(&our_ip());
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
    if total < 28 || total + 14 > len || f[23] != 1 || f[30..34] != our_ip() {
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
            || f[38..42] != our_ip()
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
        f[28..32].copy_from_slice(&our_ip());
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
        f[26..30].copy_from_slice(&our_ip());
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
        || f[38..42] != our_ip()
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
    f[26..30].copy_from_slice(&our_ip());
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
        || f[30..34] != our_ip()
        || f[26] == 0
        || f[26] >= 224
        || f[26..30] == our_ip()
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
    f[26..30].copy_from_slice(&our_ip());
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
    if len < 42 + 77
        || f[12..14] != [0x08, 0x00]
        || (f[0..6] != mac() && f[0..6] != [0xff; 6])
        || f[6] & 1 != 0
        || f[6..12] == mac()
        || f[14] != 0x45
        || f[23] != 17
        || (f[30..34] != our_ip() && f[30..34] != [255; 4])
        || f[26] == 0
        || f[26] >= 224
        || f[34..36] == [0, 0]
        || f[36..38] != FABRIC_PORT.to_be_bytes()
    {
        return None;
    }
    let ip_total = usize::from(u16::from_be_bytes([f[16], f[17]]));
    let udp_len = usize::from(u16::from_be_bytes([f[38], f[39]]));
    if ip_total < 20 + 8 + 77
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
    f[26..30].copy_from_slice(&our_ip());
    f[30..34].copy_from_slice(&dst_ip);
    put_checksum(f, 24, 14, 20);
    f[34..36].copy_from_slice(&FABRIC_PORT.to_be_bytes());
    f[36..38].copy_from_slice(&dst_port.to_be_bytes());
    f[38..40].copy_from_slice(&((8 + len) as u16).to_be_bytes());
    f[42..42 + len].copy_from_slice(&fab_out()[..len]);
    let mut pseudo = [0u8; 12];
    pseudo[0..4].copy_from_slice(&our_ip());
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
fn op_fabric(key: [u8; 32]) {
    let drops_start = drops();
    // SAFETY: single-threaded service statics.
    let endpoint = unsafe { &mut *addr_of_mut!(ENDPOINT) };
    // SEC-01: a changed provisioned key resets the
    // endpoint (new random session, peer forgotten);
    // the same key keeps the established session.
    // SAFETY: single-threaded service statics.
    if unsafe { *addr_of_mut!(FABRIC_KEY) } != key {
        endpoint.reprovision(key, random_u64());
        // SAFETY: single-threaded service statics.
        unsafe {
            *addr_of_mut!(FABRIC_KEY) = key;
        }
    }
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
        // Announce ourselves: broadcast Hello so a peer
        // node in its own window learns us and answers
        // unicast. A refused send is a counted drop.
        let hello_len = endpoint.hello_summary(&summary, fab_out());
        send_fabric_udp(hello_len, [0xff; 6], [255; 4], FABRIC_PORT);
        let deadline = Deadline::start(FABRIC_TOTAL_TICKS);
        loop {
            match deadline.recv(UDP_WAIT_CAP) {
                Wait::Frame(len) => match parse_fabric_udp(len) {
                    Some((payload_len, src_mac, src_ip, src_port, _broadcast)) => {
                        let input: &[u8] = &fab_in()[..payload_len];
                        let out = fab_out();
                        let now = sdk::net_info(zyros_abi::NET_INFO_TICK).unwrap_or(tick);
                        // SEC-01: fresh DRBG entropy per
                        // frame freshens issued challenges;
                        // replies (Challenge/Proof/Hello
                        // confirm/ObserveResponse/Denied)
                        // come from the endpoint itself.
                        match endpoint.handle_summary(
                            &input[..payload_len],
                            &summary,
                            now,
                            random_u64(),
                            out,
                        ) {
                            Ok(Some(reply_len)) => {
                                send_fabric_udp(reply_len, src_mac, src_ip, src_port)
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

/// NET-02 (ADR-129): bounded TCP in netsvc. One
/// connection per operator window, in the ring-3
/// service like the rest of the stack: the kernel
/// still owns only the device/DMA frame pipe.
/// Profile: MSS 512, window 1024, no options beyond
/// MSS on SYN, no SACK/timestamps/window scaling,
/// in-order delivery only (out-of-order data is
/// dropped with a duplicate ACK, never buffered),
/// one tracked unacked segment retransmitted every
/// 128 ticks inside one overall 3072-tick deadline.
/// Server echoes at most 1024 bytes; client sends a
/// fixed 32-byte pattern and verifies the echo.
const TCP_PORT: u16 = 7779;
const TCP_TOTAL_TICKS: u64 = 3072;
const TCP_RTX_TICKS: u64 = 128;
const TCP_MSS: usize = 512;
const TCP_WINDOW: u16 = 1024;
const TCP_MAX_ECHO: usize = 1024;
const TCP_FLAG_FIN: u8 = 0x01;
const TCP_FLAG_SYN: u8 = 0x02;
const TCP_FLAG_RST: u8 = 0x04;
const TCP_FLAG_PSH: u8 = 0x08;
const TCP_FLAG_ACK: u8 = 0x10;
const TCP_CLIENT_PATTERN: &[u8; 32] = b"ZYROS-TCP-ECHO-0123456789abcdef!";
/// Result classes in the 0xe5 reply.
const TCP_RESULT_OK: u8 = 0;
const TCP_RESULT_TIMEOUT: u8 = 1;
const TCP_RESULT_RESET: u8 = 2;
const TCP_RESULT_ABSENT: u8 = 3;

static mut TCP_TX: [u8; TCP_MSS] = [0; TCP_MSS];
static mut TCP_RX: [u8; TCP_MSS] = [0; TCP_MSS];

fn tcp_tx() -> &'static mut [u8; TCP_MSS] {
    // SAFETY: single-threaded service statics.
    unsafe { &mut *addr_of_mut!(TCP_TX) }
}

fn tcp_rx() -> &'static mut [u8; TCP_MSS] {
    // SAFETY: single-threaded service statics.
    unsafe { &mut *addr_of_mut!(TCP_RX) }
}

fn tick_now() -> u64 {
    sdk::net_info(zyros_abi::NET_INFO_TICK).unwrap_or(0)
}

/// Wrapping sequence comparison (serial arithmetic).
fn seq_lt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

fn seq_le(a: u32, b: u32) -> bool {
    a == b || seq_lt(a, b)
}

struct TcpSeg {
    src_mac: [u8; 6],
    src_ip: [u8; 4],
    src_port: u16,
    dst_port: u16,
    seq: u32,
    ack: u32,
    flags: u8,
    payload_len: usize,
}

/// Validate one inbound TCP segment addressed to us
/// (ethernet/IPv4 shape, protocol 6, both checksums,
/// header offset, flag profile, nonzero ports).
/// Payload up to TCP_MSS is copied to TCP_RX; a
/// longer payload reports its length without copying
/// (the caller drops it with a duplicate ACK: the
/// advertised MSS bounds conforming peers).
fn parse_tcp(len: usize) -> Option<TcpSeg> {
    let f = frame();
    if len < 54
        || f[12..14] != [0x08, 0x00]
        || f[0..6] != mac()
        || f[6] & 1 != 0
        || f[6..12] == mac()
        || f[14] != 0x45
        || f[23] != 6
        || f[30..34] != our_ip()
        || f[26] == 0
        || f[26] >= 224
        || f[26..30] == our_ip()
    {
        return None;
    }
    let ip_total = usize::from(u16::from_be_bytes([f[16], f[17]]));
    if ip_total < 40 || 14 + ip_total > len || checksum(&f[14..34]) != 0 {
        return None;
    }
    let seg = &f[34..14 + ip_total];
    let header_len = usize::from(seg[12] >> 4) * 4;
    let flags = seg[13];
    if header_len < 20
        || header_len > seg.len()
        || seg[12] & 0x0e != 0
        || flags & 0xe0 != 0
        || (flags & TCP_FLAG_SYN != 0 && flags & TCP_FLAG_FIN != 0)
        || seg[0..2] == [0, 0]
        || seg[2..4] == [0, 0]
    {
        return None;
    }
    let mut pseudo = [0u8; 12];
    pseudo[0..4].copy_from_slice(&f[26..30]);
    pseudo[4..8].copy_from_slice(&f[30..34]);
    pseudo[9] = 6;
    pseudo[10..12].copy_from_slice(&(seg.len() as u16).to_be_bytes());
    if seg[16..18] == [0, 0] || checksum2(&pseudo, seg) != 0 {
        return None;
    }
    let payload_len = seg.len() - header_len;
    if payload_len <= TCP_MSS {
        tcp_rx()[..payload_len].copy_from_slice(&seg[header_len..]);
    }
    Some(TcpSeg {
        src_mac: f[6..12].try_into().unwrap(),
        src_ip: f[26..30].try_into().unwrap(),
        src_port: u16::from_be_bytes([seg[0], seg[1]]),
        dst_port: u16::from_be_bytes([seg[2], seg[3]]),
        seq: u32::from_be_bytes([seg[4], seg[5], seg[6], seg[7]]),
        ack: u32::from_be_bytes([seg[8], seg[9], seg[10], seg[11]]),
        flags,
        payload_len,
    })
}

/// One bounded TCP connection (server or client).
struct TcpConn {
    peer_mac: [u8; 6],
    peer_ip: [u8; 4],
    peer_port: u16,
    local_port: u16,
    snd_una: u32,
    snd_nxt: u32,
    rcv_nxt: u32,
    /// Tracked unacked segment for retransmit.
    unacked_flags: u8,
    unacked_seq: u32,
    unacked_len: usize,
    unacked_end: u32,
    last_send_tick: u64,
    rtx: u64,
}

impl TcpConn {
    fn new(peer_mac: [u8; 6], peer_ip: [u8; 4], peer_port: u16, local_port: u16) -> Self {
        Self {
            peer_mac,
            peer_ip,
            peer_port,
            local_port,
            snd_una: 0,
            snd_nxt: 0,
            rcv_nxt: 0,
            unacked_flags: 0,
            unacked_seq: 0,
            unacked_len: 0,
            unacked_end: 0,
            last_send_tick: 0,
            rtx: 0,
        }
    }

    /// Build and send one segment; payload bytes come
    /// from `payload` (at most TCP_MSS).
    fn send_seg(&mut self, flags: u8, seq: u32, payload: &[u8]) {
        let syn = flags & TCP_FLAG_SYN != 0;
        let header_len = if syn { 24 } else { 20 };
        let total = 14 + 20 + header_len + payload.len();
        let f = frame();
        f[..total].fill(0);
        f[0..6].copy_from_slice(&self.peer_mac);
        f[6..12].copy_from_slice(&mac());
        f[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
        f[14] = 0x45;
        f[16..18].copy_from_slice(&((20 + header_len + payload.len()) as u16).to_be_bytes());
        f[18..20].copy_from_slice(&0x5a04u16.to_be_bytes());
        f[22] = 64;
        f[23] = 6;
        f[26..30].copy_from_slice(&our_ip());
        f[30..34].copy_from_slice(&self.peer_ip);
        put_checksum(f, 24, 14, 20);
        f[34..36].copy_from_slice(&self.local_port.to_be_bytes());
        f[36..38].copy_from_slice(&self.peer_port.to_be_bytes());
        f[38..42].copy_from_slice(&seq.to_be_bytes());
        let ack = if flags & TCP_FLAG_ACK != 0 {
            self.rcv_nxt
        } else {
            0
        };
        f[42..46].copy_from_slice(&ack.to_be_bytes());
        f[46] = ((header_len / 4) as u8) << 4;
        f[47] = flags;
        f[48..50].copy_from_slice(&TCP_WINDOW.to_be_bytes());
        if syn {
            f[54] = 2;
            f[55] = 4;
            f[56..58].copy_from_slice(&(TCP_MSS as u16).to_be_bytes());
        }
        f[34 + header_len..total].copy_from_slice(payload);
        let mut pseudo = [0u8; 12];
        pseudo[0..4].copy_from_slice(&our_ip());
        pseudo[4..8].copy_from_slice(&self.peer_ip);
        pseudo[9] = 6;
        pseudo[10..12].copy_from_slice(&((header_len + payload.len()) as u16).to_be_bytes());
        let mut value = checksum2(&pseudo, &frame()[34..total]);
        if value == 0 {
            value = 0xffff;
        }
        frame()[50..52].copy_from_slice(&value.to_be_bytes());
        send_frame(total);
        self.last_send_tick = tick_now();
    }

    /// Send a segment that must be retransmitted until
    /// ACKed (SYN, data, FIN): payload is staged in
    /// TCP_TX and snd_nxt advances past it.
    fn send_tracked(&mut self, flags: u8, payload: &[u8]) {
        tcp_tx()[..payload.len()].copy_from_slice(payload);
        let seq = self.snd_nxt;
        let staged: &[u8] = &tcp_tx()[..payload.len()];
        // Copy out of the static before send_seg borrows
        // the frame buffer (distinct statics, but keep
        // the borrow simple and bounded).
        let mut buf = [0u8; TCP_MSS];
        buf[..payload.len()].copy_from_slice(staged);
        self.send_seg(flags, seq, &buf[..payload.len()]);
        let span = payload.len() as u32
            + u32::from(flags & TCP_FLAG_SYN != 0)
            + u32::from(flags & TCP_FLAG_FIN != 0);
        self.snd_nxt = seq.wrapping_add(span);
        self.unacked_flags = flags;
        self.unacked_seq = seq;
        self.unacked_len = payload.len();
        self.unacked_end = self.snd_nxt;
    }

    fn send_ack(&mut self) {
        let seq = self.snd_nxt;
        self.send_seg(TCP_FLAG_ACK, seq, &[]);
    }

    fn send_rst(&mut self, seq: u32) {
        self.send_seg(TCP_FLAG_RST | TCP_FLAG_ACK, seq, &[]);
    }

    /// Process an ACK field; true when it newly
    /// acknowledges tracked data.
    fn note_ack(&mut self, seg: &TcpSeg) -> bool {
        if seg.flags & TCP_FLAG_ACK == 0 {
            return false;
        }
        if seq_lt(self.snd_una, seg.ack) && seq_le(seg.ack, self.snd_nxt) {
            self.snd_una = seg.ack;
            if self.unacked_flags != 0 && seq_le(self.unacked_end, seg.ack) {
                self.unacked_flags = 0;
                self.unacked_len = 0;
            }
            true
        } else {
            false
        }
    }

    fn retransmit_if_due(&mut self) {
        if self.unacked_flags == 0 {
            return;
        }
        if tick_now().saturating_sub(self.last_send_tick) < TCP_RTX_TICKS {
            return;
        }
        let mut buf = [0u8; TCP_MSS];
        buf[..self.unacked_len].copy_from_slice(&tcp_tx()[..self.unacked_len]);
        let (flags, seq, len) = (self.unacked_flags, self.unacked_seq, self.unacked_len);
        self.send_seg(flags, seq, &buf[..len]);
        self.rtx += 1;
    }

    fn matches(&self, seg: &TcpSeg) -> bool {
        seg.src_ip == self.peer_ip
            && seg.src_port == self.peer_port
            && seg.dst_port == self.local_port
    }
}

/// Wait for the next TCP segment for `conn` (or any
/// segment when `conn` is None, the listen phase),
/// answering ARP/ICMP meanwhile and retransmitting
/// the tracked segment on schedule. None on overall
/// deadline expiry.
fn tcp_wait(deadline: &Deadline, conn: Option<&mut TcpConn>) -> Option<TcpSeg> {
    let mut conn = conn;
    loop {
        if let Some(c) = conn.as_deref_mut() {
            c.retransmit_if_due();
        }
        match deadline.recv(64) {
            Wait::Frame(len) => match parse_tcp(len) {
                Some(seg) => {
                    let wanted = match conn.as_deref() {
                        Some(c) => c.matches(&seg),
                        None => seg.dst_port == TCP_PORT,
                    };
                    if wanted {
                        return Some(seg);
                    }
                    note_drop();
                }
                None => handle_inbound(len),
            },
            Wait::Again => {}
            Wait::Timeout => return None,
        }
    }
}

fn tcp_reply(result: u8, bytes: usize, rtx: u64, drops_start: u64, timeout: u8) {
    let msg = ipc();
    msg[0] = 0xe5;
    msg[1] = result;
    msg[2] = (bytes & 0xff) as u8;
    msg[3] = (bytes >> 8) as u8;
    msg[4] = rtx.min(255) as u8;
    msg[5] = (drops() - drops_start) as u8;
    msg[6] = timeout;
    msg[7] = u8::from(present());
    send_ipc();
}

/// NET-02 server window: accept one connection on
/// TCP_PORT, echo in-order data (at most
/// TCP_MAX_ECHO bytes), close on peer FIN. The
/// overall deadline bounds listen + connection; a
/// close whose final ACK never arrives still counts
/// as success once the echo was ACKed (grace), which
/// the reply timeout byte does not hide: result=0
/// with the echoed byte count is the claim.
fn op_tcp_server() {
    let drops_start = drops();
    if !present() {
        tcp_reply(TCP_RESULT_ABSENT, 0, 0, drops_start, 0);
        return;
    }
    let deadline = Deadline::start(TCP_TOTAL_TICKS);
    // Listen phase: first SYN wins; anything else to
    // the port is reset (bounded, classed).
    let syn = loop {
        match tcp_wait(&deadline, None) {
            Some(seg) => {
                if seg.flags & TCP_FLAG_SYN != 0
                    && seg.flags & TCP_FLAG_ACK == 0
                    && seg.payload_len == 0
                {
                    break seg;
                }
                let mut rst = TcpConn::new(seg.src_mac, seg.src_ip, seg.src_port, TCP_PORT);
                rst.rcv_nxt = seg.seq.wrapping_add(1);
                rst.send_rst(seg.ack);
            }
            None => {
                tcp_reply(TCP_RESULT_TIMEOUT, 0, 0, drops_start, 1);
                return;
            }
        }
    };
    let isn = random_u64() as u32;
    let mut conn = TcpConn::new(syn.src_mac, syn.src_ip, syn.src_port, TCP_PORT);
    conn.snd_una = isn;
    conn.snd_nxt = isn;
    conn.rcv_nxt = syn.seq.wrapping_add(1);
    conn.send_tracked(TCP_FLAG_SYN | TCP_FLAG_ACK, &[]);
    let mut echoed = 0usize;
    let mut established = false;
    let mut closing = false;
    let mut peer_fin = false;
    let mut close_grace_end = u64::MAX;
    let result = loop {
        if closing && tick_now() >= close_grace_end {
            break TCP_RESULT_OK;
        }
        let Some(seg) = tcp_wait(&deadline, Some(&mut conn)) else {
            break if closing {
                TCP_RESULT_OK
            } else {
                TCP_RESULT_TIMEOUT
            };
        };
        if seg.flags & TCP_FLAG_RST != 0 {
            break TCP_RESULT_RESET;
        }
        conn.note_ack(&seg);
        if conn.snd_una == isn.wrapping_add(1) {
            established = true;
        }
        if closing {
            if conn.unacked_flags == 0 {
                break TCP_RESULT_OK;
            }
            continue;
        }
        // Retransmitted SYN (our SYN-ACK was lost):
        // resend it; the tracked segment is the SYN-ACK
        // until the handshake ACK clears it.
        if seg.flags & TCP_FLAG_SYN != 0 && seg.seq.wrapping_add(1) == conn.rcv_nxt {
            if conn.unacked_flags & TCP_FLAG_SYN != 0 {
                conn.last_send_tick = 0;
                conn.retransmit_if_due();
            }
            continue;
        }
        let mut progressed = false;
        if seg.payload_len > 0 {
            if established
                && seg.seq == conn.rcv_nxt
                && seg.payload_len <= TCP_MSS
                && conn.unacked_flags == 0
            {
                if echoed + seg.payload_len > TCP_MAX_ECHO {
                    conn.send_rst(conn.snd_nxt);
                    break TCP_RESULT_RESET;
                }
                let mut buf = [0u8; TCP_MSS];
                buf[..seg.payload_len].copy_from_slice(&tcp_rx()[..seg.payload_len]);
                conn.rcv_nxt = conn.rcv_nxt.wrapping_add(seg.payload_len as u32);
                echoed += seg.payload_len;
                conn.send_tracked(TCP_FLAG_ACK | TCP_FLAG_PSH, &buf[..seg.payload_len]);
                progressed = true;
            } else {
                // Duplicate, out-of-order, oversize or
                // unacked-echo backpressure: duplicate
                // ACK of the in-order point; the peer
                // retransmits what we still need.
                conn.send_ack();
                continue;
            }
        }
        if seg.flags & TCP_FLAG_FIN != 0
            && seg.seq.wrapping_add(seg.payload_len as u32) == conn.rcv_nxt
            && !peer_fin
        {
            conn.rcv_nxt = conn.rcv_nxt.wrapping_add(1);
            peer_fin = true;
            progressed = true;
        }
        // Send our FIN only once the tracked echo is
        // ACKed, so retransmit never loses echo bytes
        // behind the FIN.
        if peer_fin && !closing && conn.unacked_flags == 0 {
            conn.send_tracked(TCP_FLAG_ACK | TCP_FLAG_FIN, &[]);
            closing = true;
            close_grace_end = tick_now().saturating_add(512);
            progressed = true;
        } else if peer_fin && !closing {
            conn.send_ack();
        }
        if !progressed && seg.payload_len == 0 && seg.flags & TCP_FLAG_FIN == 0 {
            // Pure ACK / window update: nothing to send.
        }
    };
    let timeout = u8::from(result == TCP_RESULT_TIMEOUT);
    tcp_reply(result, echoed, conn.rtx, drops_start, timeout);
}

/// NET-02 client exchange: ARP the next hop (target
/// on-subnet, else the slirp gateway), connect,
/// send the fixed pattern, verify the exact echo,
/// close. Every phase shares the overall deadline;
/// SYN/data/FIN retransmit on schedule.
fn op_tcp_client(target: [u8; 4], port: u16) {
    let drops_start = drops();
    if !present() || port == 0 {
        tcp_reply(TCP_RESULT_ABSENT, 0, 0, drops_start, 0);
        return;
    }
    let deadline = Deadline::start(TCP_TOTAL_TICKS);
    let hop = if target[..3] == our_ip()[..3] {
        target
    } else {
        [10, 0, 2, 2]
    };
    // ARP resolve the next hop (single-entry cache).
    // SAFETY: single-threaded service statics.
    let cached = unsafe { *addr_of_mut!(CACHE_VALID) && *addr_of_mut!(CACHE_IP) == hop };
    if !cached {
        let mut resolved = false;
        'arp: loop {
            build_arp(1, [0xff; 6], [0; 6], hop);
            send_frame(60);
            loop {
                match deadline.recv(PING_WAIT_CAP) {
                    Wait::Frame(len) => {
                        if handle_arp_reply(len, hop) {
                            resolved = true;
                            break 'arp;
                        }
                        handle_inbound(len);
                    }
                    Wait::Again => continue 'arp,
                    Wait::Timeout => break 'arp,
                }
            }
        }
        if !resolved {
            tcp_reply(TCP_RESULT_TIMEOUT, 0, 0, drops_start, 1);
            return;
        }
    }
    // SAFETY: single-threaded service statics.
    let peer_mac = unsafe { *addr_of_mut!(CACHE_MAC) };
    let isn = random_u64() as u32;
    let mut conn = TcpConn::new(peer_mac, target, port, random_port());
    conn.snd_una = isn;
    conn.snd_nxt = isn;
    conn.send_tracked(TCP_FLAG_SYN, &[]);
    let mut verified = 0usize;
    let mut phase = 0u8; // 0 handshake, 1 echo, 2 closing
    let mut close_grace_end = u64::MAX;
    let result = loop {
        if phase == 2 && tick_now() >= close_grace_end {
            break TCP_RESULT_OK;
        }
        let Some(seg) = tcp_wait(&deadline, Some(&mut conn)) else {
            break if phase == 2 {
                TCP_RESULT_OK
            } else {
                TCP_RESULT_TIMEOUT
            };
        };
        if seg.flags & TCP_FLAG_RST != 0 {
            break TCP_RESULT_RESET;
        }
        match phase {
            0 => {
                if seg.flags & TCP_FLAG_SYN != 0
                    && seg.flags & TCP_FLAG_ACK != 0
                    && seg.ack == isn.wrapping_add(1)
                {
                    conn.note_ack(&seg);
                    conn.rcv_nxt = seg.seq.wrapping_add(1);
                    conn.send_ack();
                    conn.send_tracked(TCP_FLAG_ACK | TCP_FLAG_PSH, TCP_CLIENT_PATTERN);
                    phase = 1;
                }
            }
            1 => {
                conn.note_ack(&seg);
                if seg.payload_len > 0 {
                    if seg.seq == conn.rcv_nxt && seg.payload_len <= TCP_MSS {
                        let take = seg.payload_len.min(TCP_CLIENT_PATTERN.len() - verified);
                        if tcp_rx()[..take] != TCP_CLIENT_PATTERN[verified..verified + take] {
                            conn.send_rst(conn.snd_nxt);
                            break TCP_RESULT_RESET;
                        }
                        verified += take;
                        conn.rcv_nxt = conn.rcv_nxt.wrapping_add(seg.payload_len as u32);
                        if verified == TCP_CLIENT_PATTERN.len() {
                            conn.send_tracked(TCP_FLAG_ACK | TCP_FLAG_FIN, &[]);
                            phase = 2;
                            close_grace_end = tick_now().saturating_add(512);
                        } else {
                            conn.send_ack();
                        }
                    } else {
                        conn.send_ack();
                    }
                }
            }
            _ => {
                conn.note_ack(&seg);
                if seg.flags & TCP_FLAG_FIN != 0 && seg.seq == conn.rcv_nxt {
                    conn.rcv_nxt = conn.rcv_nxt.wrapping_add(1);
                    conn.send_ack();
                    break TCP_RESULT_OK;
                }
                if conn.unacked_flags == 0 && verified == TCP_CLIENT_PATTERN.len() {
                    // Our FIN is ACKed; peer FIN may still
                    // come inside the grace window.
                }
            }
        }
    };
    let timeout = u8::from(result == TCP_RESULT_TIMEOUT);
    tcp_reply(result, verified, conn.rtx, drops_start, timeout);
}

/// NET-03 (ADR-130): DHCP client + DNS A resolver
/// in netsvc, bounded like every other op: one
/// overall deadline per command, retransmits inside
/// it, classed results, no background renewal (the
/// operator re-runs `dhcp`; lease expiry is not
/// tracked across the window, documented limit).
const DHCP_CLIENT_PORT: u16 = 68;
const DHCP_SERVER_PORT: u16 = 67;
const DNS_PORT: u16 = 53;
/// SEC-01: DNS source port is random per query
/// (see op_dns); no fixed client port remains.
const DHCP_TOTAL_TICKS: u64 = 2048;
const DNS_TOTAL_TICKS: u64 = 1024;
const NET03_RTX_TICKS: u64 = 256;
const RESULT_OK: u8 = 0;
const RESULT_TIMEOUT: u8 = 1;
const RESULT_REFUSED: u8 = 2;
const RESULT_ABSENT: u8 = 3;

fn udp_payload() -> &'static mut [u8; 512] {
    // NET-03 reuses the TCP receive staging buffer:
    // ops are sequential, never concurrent, and a
    // separate 512-byte static would push the image
    // over the ELF memory quota.
    tcp_rx()
}

/// Send one UDP datagram with an explicit source
/// address (DHCP before a lease sends from
/// 0.0.0.0 to broadcast).
fn send_udp(
    dst_mac: [u8; 6],
    dst_ip: [u8; 4],
    src_ip: [u8; 4],
    src_port: u16,
    dst_port: u16,
    payload: &[u8],
) {
    let total = 14 + 20 + 8 + payload.len();
    let f = frame();
    f[..total].fill(0);
    f[0..6].copy_from_slice(&dst_mac);
    f[6..12].copy_from_slice(&mac());
    f[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    f[14] = 0x45;
    f[16..18].copy_from_slice(&((20 + 8 + payload.len()) as u16).to_be_bytes());
    f[18..20].copy_from_slice(&0x5a03u16.to_be_bytes());
    f[22] = 64;
    f[23] = 17;
    f[26..30].copy_from_slice(&src_ip);
    f[30..34].copy_from_slice(&dst_ip);
    put_checksum(f, 24, 14, 20);
    f[34..36].copy_from_slice(&src_port.to_be_bytes());
    f[36..38].copy_from_slice(&dst_port.to_be_bytes());
    f[38..40].copy_from_slice(&((8 + payload.len()) as u16).to_be_bytes());
    f[42..42 + payload.len()].copy_from_slice(payload);
    let mut pseudo = [0u8; 12];
    pseudo[0..4].copy_from_slice(&src_ip);
    pseudo[4..8].copy_from_slice(&dst_ip);
    pseudo[9] = 17;
    pseudo[10..12].copy_from_slice(&((8 + payload.len()) as u16).to_be_bytes());
    let mut value = checksum2(&pseudo, &frame()[34..total]);
    if value == 0 {
        value = 0xffff;
    }
    frame()[40..42].copy_from_slice(&value.to_be_bytes());
    send_frame(total);
}

/// Validate one inbound UDP datagram for the
/// awaited port pair; payload (at most 512 bytes)
/// is copied to UDP_PAYLOAD. Destination may be
/// our address or broadcast (DHCP replies before a
/// lease); source must be a unicast non-self host.
fn parse_udp_in(len: usize, src_port: u16, dst_port: u16) -> Option<(usize, [u8; 6], [u8; 4])> {
    let f = frame();
    if len < 42
        || f[12..14] != [0x08, 0x00]
        || (f[0..6] != mac() && f[0..6] != [0xff; 6])
        || f[6] & 1 != 0
        || f[6..12] == mac()
        || f[14] != 0x45
        || f[23] != 17
        || (f[30..34] != our_ip() && f[30..34] != [255; 4])
        || f[26] == 0
        || f[26] >= 224
        || f[34..36] != src_port.to_be_bytes()
        || f[36..38] != dst_port.to_be_bytes()
    {
        return None;
    }
    let ip_total = usize::from(u16::from_be_bytes([f[16], f[17]]));
    let udp_len = usize::from(u16::from_be_bytes([f[38], f[39]]));
    if ip_total < 28
        || 14 + ip_total > len
        || udp_len != ip_total - 20
        || udp_len - 8 > 512
        || checksum(&f[14..34]) != 0
    {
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
    udp_payload()[..payload_len].copy_from_slice(&f[42..42 + payload_len]);
    Some((payload_len, src_mac, src_ip))
}

/// ARP-resolve the next hop for `target` inside
/// `deadline` (single-entry cache, retransmit on
/// per-wait expiry). None on deadline expiry.
fn resolve_next_hop(target: [u8; 4], deadline: &Deadline) -> Option<[u8; 6]> {
    let hop = next_hop(target);
    // SAFETY: single-threaded service statics.
    if unsafe { *addr_of_mut!(CACHE_VALID) && *addr_of_mut!(CACHE_IP) == hop } {
        // SAFETY: single-threaded service statics.
        return Some(unsafe { *addr_of_mut!(CACHE_MAC) });
    }
    'arp: loop {
        build_arp(1, [0xff; 6], [0; 6], hop);
        send_frame(60);
        loop {
            match deadline.recv(PING_WAIT_CAP) {
                Wait::Frame(len) => {
                    if handle_arp_reply(len, hop) {
                        // SAFETY: single-threaded statics.
                        return Some(unsafe { *addr_of_mut!(CACHE_MAC) });
                    }
                    handle_inbound(len);
                }
                Wait::Again => continue 'arp,
                Wait::Timeout => return None,
            }
        }
    }
}

struct Lease {
    message_type: u8,
    address: [u8; 4],
    mask: [u8; 4],
    gateway: [u8; 4],
    dns: [u8; 4],
    server: [u8; 4],
    lease_secs: u32,
}

/// Parse one DHCP Offer/Ack/Nak for `xid` (mirror
/// of the kernel model `parse_dhcp_reply`).
fn parse_dhcp(payload: &[u8], xid: u32) -> Option<Lease> {
    if payload.len() < 240
        || payload[0] != 2
        || payload[1] != 1
        || payload[2] != 6
        || payload[4..8] != xid.to_be_bytes()
        || payload[28..34] != mac()
        || payload[236..240] != [99, 130, 83, 99]
    {
        return None;
    }
    let mut lease = Lease {
        message_type: 0,
        address: payload[16..20].try_into().unwrap(),
        mask: [0; 4],
        gateway: [0; 4],
        dns: [0; 4],
        server: [0; 4],
        lease_secs: 0,
    };
    let mut at = 240;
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
            return None;
        }
        let len = usize::from(payload[at + 1]);
        if at + 2 + len > payload.len() {
            return None;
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
    if !matches!(lease.message_type, 2 | 5 | 6)
        || (lease.message_type != 6
            && (lease.address == [0; 4] || lease.address[0] == 0 || lease.address[0] >= 224))
    {
        return None;
    }
    Some(lease)
}

/// Build and broadcast one DHCP client message
/// (300-byte BOOTP minimum, broadcast flag set).
fn send_dhcp(message_type: u8, xid: u32, requested: [u8; 4], server: [u8; 4]) {
    let mut buf = [0u8; 300];
    buf[0] = 1;
    buf[1] = 1;
    buf[2] = 6;
    buf[4..8].copy_from_slice(&xid.to_be_bytes());
    buf[10] = 0x80;
    buf[28..34].copy_from_slice(&mac());
    buf[236..240].copy_from_slice(&[99, 130, 83, 99]);
    let mut at = 240;
    let mut option = |buf: &mut [u8; 300], code: u8, value: &[u8]| {
        buf[at] = code;
        buf[at + 1] = value.len() as u8;
        buf[at + 2..at + 2 + value.len()].copy_from_slice(value);
        at += 2 + value.len();
    };
    option(&mut buf, 53, &[message_type]);
    if requested != [0; 4] {
        option(&mut buf, 50, &requested);
    }
    if server != [0; 4] {
        option(&mut buf, 54, &server);
    }
    option(&mut buf, 55, &[1, 3, 6, 51]);
    buf[at] = 255;
    send_udp(
        [0xff; 6],
        [255; 4],
        [0; 4],
        DHCP_CLIENT_PORT,
        DHCP_SERVER_PORT,
        &buf,
    );
}

fn dhcp_reply(result: u8, lease_secs: u32, drops_start: u64, timeout: u8) {
    // SAFETY: single-threaded service statics.
    let buf = unsafe { &mut *addr_of_mut!(NODE_BUF) };
    buf[0] = 0xe6;
    buf[1] = result;
    buf[2..6].copy_from_slice(&our_ip());
    buf[6..10].copy_from_slice(&gateway_ip());
    buf[10..14].copy_from_slice(&dns_ip());
    buf[14..18].copy_from_slice(&lease_secs.to_be_bytes());
    buf[18] = (drops() - drops_start) as u8;
    buf[19] = timeout;
    buf[20] = u8::from(present());
    if sdk::send(zyros_abi::CHAN_CONSOLE_IN, &buf[..21]) != Ok(21) {
        sdk::exit(95);
    }
}

/// NET-03 DHCP: one bounded DORA exchange. The
/// first Offer wins; the Request names it; an Ack
/// applies address/mask/gateway/DNS to the config
/// (options the server omitted keep their current
/// values), clears the ARP cache (the subnet may
/// have changed) and announces the new address
/// with a gratuitous ARP. Nak is the refused
/// result; expiry is timeout; neither disturbs the
/// previous configuration.
fn op_dhcp() {
    let drops_start = drops();
    if !present() {
        dhcp_reply(RESULT_ABSENT, 0, drops_start, 0);
        return;
    }
    let xid = random_u64() as u32;
    let deadline = Deadline::start(DHCP_TOTAL_TICKS);
    let mut phase = 1u8; // 1 discover, 3 request
    let mut offered: Option<Lease> = None;
    send_dhcp(1, xid, [0; 4], [0; 4]);
    let mut last_send = tick_now();
    let (result, lease_secs) = loop {
        match deadline.recv(64) {
            Wait::Frame(len) => match parse_udp_in(len, DHCP_SERVER_PORT, DHCP_CLIENT_PORT) {
                Some((payload_len, _, _)) => {
                    // Parse in place: send_dhcp writes
                    // the frame buffer, not this staging
                    // buffer, so the lease fields stay
                    // valid across the Request send.
                    match parse_dhcp(&udp_payload()[..payload_len], xid) {
                        Some(lease) if phase == 1 && lease.message_type == 2 => {
                            send_dhcp(3, xid, lease.address, lease.server);
                            last_send = tick_now();
                            offered = Some(lease);
                            phase = 3;
                        }
                        Some(lease) if phase == 3 && lease.message_type == 5 => {
                            // Apply the lease.
                            // SAFETY: single-threaded statics.
                            unsafe {
                                *addr_of_mut!(CFG_IP) = lease.address;
                                if lease.mask != [0; 4] {
                                    *addr_of_mut!(CFG_MASK) = lease.mask;
                                }
                                if lease.gateway != [0; 4] {
                                    *addr_of_mut!(CFG_GATEWAY) = lease.gateway;
                                }
                                if lease.dns != [0; 4] {
                                    *addr_of_mut!(CFG_DNS) = lease.dns;
                                }
                                *addr_of_mut!(CACHE_VALID) = false;
                            }
                            build_arp(1, [0xff; 6], mac(), our_ip());
                            send_frame(60);
                            break (RESULT_OK, lease.lease_secs);
                        }
                        Some(lease) if lease.message_type == 6 => {
                            break (RESULT_REFUSED, 0);
                        }
                        _ => note_drop(),
                    }
                }
                None => handle_inbound(len),
            },
            Wait::Again => {
                if tick_now().saturating_sub(last_send) >= NET03_RTX_TICKS {
                    match (&offered, phase) {
                        (Some(lease), 3) => {
                            send_dhcp(3, xid, lease.address, lease.server);
                        }
                        _ => send_dhcp(1, xid, [0; 4], [0; 4]),
                    }
                    last_send = tick_now();
                }
            }
            Wait::Timeout => break (RESULT_TIMEOUT, 0),
        }
    };
    let timeout = u8::from(result == RESULT_TIMEOUT);
    dhcp_reply(result, lease_secs, drops_start, timeout);
}

fn dns_name_valid(name: &[u8]) -> bool {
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

fn skip_dns_name(payload: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = *payload.get(at)?;
        if len == 0 {
            return Some(at + 1);
        }
        if len & 0xc0 == 0xc0 {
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

/// Parse a DNS response for `id`: Some(ip) first A
/// record, None well-formed negative (NXDOMAIN /
/// no A answer); Err(()) malformed (mirror of the
/// kernel model `parse_dns_a_response`).
fn parse_dns(payload: &[u8], id: u16) -> Result<Option<[u8; 4]>, ()> {
    if payload.len() < 12 {
        return Err(());
    }
    let flags = u16::from_be_bytes([payload[2], payload[3]]);
    if u16::from_be_bytes([payload[0], payload[1]]) != id
        || flags & 0x8000 == 0
        || flags & 0x7800 != 0
    {
        return Err(());
    }
    let questions = usize::from(u16::from_be_bytes([payload[4], payload[5]]));
    let answers = usize::from(u16::from_be_bytes([payload[6], payload[7]]));
    if questions > 1 || answers > 16 {
        return Err(());
    }
    let mut at = 12;
    for _ in 0..questions {
        at = skip_dns_name(payload, at).ok_or(())?;
        if at + 4 > payload.len() {
            return Err(());
        }
        at += 4;
    }
    if flags & 0x000f != 0 {
        return Ok(None);
    }
    for _ in 0..answers {
        at = skip_dns_name(payload, at).ok_or(())?;
        if at + 10 > payload.len() {
            return Err(());
        }
        let kind = u16::from_be_bytes([payload[at], payload[at + 1]]);
        let class = u16::from_be_bytes([payload[at + 2], payload[at + 3]]);
        let rdlen = usize::from(u16::from_be_bytes([payload[at + 8], payload[at + 9]]));
        if at + 10 + rdlen > payload.len() {
            return Err(());
        }
        if kind == 1 && class == 1 && rdlen == 4 {
            return Ok(Some(payload[at + 10..at + 14].try_into().unwrap()));
        }
        at += 10 + rdlen;
    }
    Ok(None)
}

fn dns_reply(result: u8, address: [u8; 4], drops_start: u64, timeout: u8) {
    // SAFETY: single-threaded service statics.
    let buf = unsafe { &mut *addr_of_mut!(NODE_BUF) };
    buf[0] = 0xe7;
    buf[1] = result;
    buf[2..6].copy_from_slice(&address);
    buf[6] = (drops() - drops_start) as u8;
    buf[7] = timeout;
    buf[8] = u8::from(present());
    if sdk::send(zyros_abi::CHAN_CONSOLE_IN, &buf[..9]) != Ok(9) {
        sdk::exit(95);
    }
}

/// NET-03 DNS: resolve one A record through the
/// configured DNS server (lease value, else the
/// slirp default). ARP-resolves the next hop,
/// retransmits the query inside one overall
/// deadline, validates id/flags/question/answers
/// before trusting the address.
fn op_dns(name: &[u8]) {
    let drops_start = drops();
    if !present() || !dns_name_valid(name) {
        dns_reply(RESULT_ABSENT, [0; 4], drops_start, 0);
        return;
    }
    let server = dns_ip();
    let deadline = Deadline::start(DNS_TOTAL_TICKS);
    let Some(dst_mac) = resolve_next_hop(server, &deadline) else {
        dns_reply(RESULT_TIMEOUT, [0; 4], drops_start, 1);
        return;
    };
    // SEC-01: random query id and source port per
    // exchange (was tick-derived id, fixed port).
    let id = random_u64() as u16;
    let client_port = random_port();
    let mut query = [0u8; 96];
    query[0..2].copy_from_slice(&id.to_be_bytes());
    query[2..4].copy_from_slice(&0x0100u16.to_be_bytes());
    query[4..6].copy_from_slice(&1u16.to_be_bytes());
    let mut at = 12;
    for label in name.split(|&byte| byte == b'.') {
        query[at] = label.len() as u8;
        query[at + 1..at + 1 + label.len()].copy_from_slice(label);
        at += 1 + label.len();
    }
    query[at] = 0;
    query[at + 1..at + 3].copy_from_slice(&1u16.to_be_bytes());
    query[at + 3..at + 5].copy_from_slice(&1u16.to_be_bytes());
    let query_len = at + 5;
    send_udp(
        dst_mac,
        server,
        our_ip(),
        client_port,
        DNS_PORT,
        &query[..query_len],
    );
    let mut last_send = tick_now();
    let (result, address) = loop {
        match deadline.recv(64) {
            Wait::Frame(len) => match parse_udp_in(len, DNS_PORT, client_port) {
                Some((payload_len, _, src_ip)) if src_ip == server => {
                    match parse_dns(&udp_payload()[..payload_len], id) {
                        Ok(Some(address)) => break (RESULT_OK, address),
                        Ok(None) => break (RESULT_REFUSED, [0; 4]),
                        Err(()) => note_drop(),
                    }
                }
                Some(_) => note_drop(),
                None => handle_inbound(len),
            },
            Wait::Again => {
                if tick_now().saturating_sub(last_send) >= NET03_RTX_TICKS {
                    send_udp(
                        dst_mac,
                        server,
                        our_ip(),
                        client_port,
                        DNS_PORT,
                        &query[..query_len],
                    );
                    last_send = tick_now();
                }
            }
            Wait::Timeout => break (RESULT_TIMEOUT, [0; 4]),
        }
    };
    let timeout = u8::from(result == RESULT_TIMEOUT);
    dns_reply(result, address, drops_start, timeout);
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
            build_arp(1, [0xff; 6], mac(), our_ip());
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
        // NET-03: the dns op carries the name in
        // req[2..], so requests are variable-length;
        // every other op keeps the exact 8-byte shape.
        let req_len = match sdk::recv(CHAN_REQ, &mut req) {
            Ok(len) if len >= 2 && req[0] == 0xe0 => len,
            _ => sdk::exit(95),
        };
        // SEC-01: op 5 carries the 32-byte provisioned
        // fabric key in req[2..34]; op 9 carries the
        // dns name; every other op is exactly 8 bytes.
        if (req[1] == 5 && req_len != 34) || (req[1] != 5 && req[1] != 9 && req_len != 8) {
            sdk::exit(95);
        }
        match req[1] {
            1 => op_status(),
            2 => op_ping(req[2..6].try_into().unwrap()),
            3 => sdk::exit(0),
            4 => op_udp(),
            5 => op_fabric(req[2..34].try_into().unwrap()),
            6 => op_tcp_server(),
            7 => op_tcp_client(
                req[2..6].try_into().unwrap(),
                u16::from_be_bytes([req[6], req[7]]),
            ),
            8 => op_dhcp(),
            9 => {
                let mut name = [0u8; 63];
                let name_len = req_len - 2;
                if name_len > name.len() {
                    sdk::exit(95);
                }
                name[..name_len].copy_from_slice(&req[2..req_len]);
                op_dns(&name[..name_len]);
            }
            _ => sdk::exit(95),
        }
    }
}

// ETIMEDOUT is the class the timeout reply byte
// names; keep the constant referenced so the wire
// class and the ABI errno cannot drift silently.
const _: i64 = ETIMEDOUT;
