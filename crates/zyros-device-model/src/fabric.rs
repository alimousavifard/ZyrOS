// SPDX-License-Identifier: MIT OR Apache-2.0
//! FAB-01 (ADR-121): minimal authenticated two-node link.
//!
//! One fixed-format frame carried in a single UDP
//! datagram. Every frame is authenticated with
//! HMAC-SHA-256 under a pre-shared key and carries a
//! strictly monotonic per-sender nonce; a receiver
//! accepts a nonce only once and only in increasing
//! order, so a captured frame cannot be replayed.
//!
//! Honest scope: this is authentication and replay
//! protection only. Payloads are plaintext; there is
//! no encryption, no key exchange, no peer discovery
//! and no transport reliability. Confidentiality
//! (an AEAD construction plus key establishment) is
//! deliberately deferred rather than improvised.
//!
//! The only remote capability is Observe: a peer may
//! request this node's inventory summary. Every other
//! requested capability is denied by policy with
//! provenance, before any state changes.

use crate::{
    evaluate_policy, AuditKind, AuditLog, Capability, DenialProvenance, HealthState, Inventory,
    Policy, PolicyDecision, PolicyRule,
};

/// Frame magic and wire version. Append-only: a new
/// version gets a new value, old frames stay rejected.
pub const FABRIC_MAGIC: [u8; 4] = *b"ZYF1";
pub const FABRIC_VERSION: u8 = 1;
/// Header: magic(4) version(1) kind(1) reserved(2)
/// sender(8) nonce(8) payload_len(2) reserved(2).
pub const FABRIC_HEADER_BYTES: usize = 28;
pub const FABRIC_TAG_BYTES: usize = 32;
pub const FABRIC_MAX_PAYLOAD: usize = 64;
pub const FABRIC_MAX_FRAME: usize = FABRIC_HEADER_BYTES + FABRIC_MAX_PAYLOAD + FABRIC_TAG_BYTES;
/// Fixed inventory-summary payload size.
pub const FABRIC_SUMMARY_BYTES: usize = 40;
pub const FABRIC_POLICY_EPOCH: u64 = 1;
pub const FABRIC_POLICY_NONCE: u64 = 0xfab_0001;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FabricKind {
    Hello = 1,
    ObserveRequest = 2,
    ObserveResponse = 3,
    Denied = 4,
}

impl FabricKind {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Hello),
            2 => Some(Self::ObserveRequest),
            3 => Some(Self::ObserveResponse),
            4 => Some(Self::Denied),
            _ => None,
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::ObserveRequest => "observe-request",
            Self::ObserveResponse => "observe-response",
            Self::Denied => "denied",
        }
    }
}

/// Bounded inventory summary exchanged between nodes:
/// identity, health rollup, counts and capability set.
/// It is a summary, not the full inventory; a peer
/// learns shape and health, never operator data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InventorySummary {
    pub node_id: u64,
    pub boot_count: u64,
    pub uptime_ticks: u64,
    pub health: HealthState,
    pub device_count: u8,
    pub workload_count: u8,
    pub capabilities: u32,
}

impl InventorySummary {
    pub fn of(inventory: &Inventory) -> Self {
        Self {
            node_id: inventory.node.identity.id,
            boot_count: inventory.node.identity.boot_count,
            uptime_ticks: inventory.node.health.uptime_ticks,
            health: inventory.rolled_up_health(),
            device_count: inventory.device_count as u8,
            workload_count: inventory.workload_count as u8,
            capabilities: inventory.capabilities().0,
        }
    }
    pub fn encode(self, out: &mut [u8]) {
        out[0..8].copy_from_slice(&self.node_id.to_le_bytes());
        out[8..16].copy_from_slice(&self.boot_count.to_le_bytes());
        out[16..24].copy_from_slice(&self.uptime_ticks.to_le_bytes());
        out[24] = match self.health {
            HealthState::Healthy => 0,
            HealthState::Degraded => 1,
            HealthState::Failed => 2,
            HealthState::Absent => 3,
            HealthState::Stopped => 4,
            HealthState::Unknown => 5,
        };
        out[25] = self.device_count;
        out[26] = self.workload_count;
        out[27] = 0;
        out[28..32].copy_from_slice(&self.capabilities.to_le_bytes());
        out[32..40].copy_from_slice(&[0; 8]);
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != FABRIC_SUMMARY_BYTES {
            return None;
        }
        let health = match bytes[24] {
            0 => HealthState::Healthy,
            1 => HealthState::Degraded,
            2 => HealthState::Failed,
            3 => HealthState::Absent,
            4 => HealthState::Stopped,
            5 => HealthState::Unknown,
            _ => return None,
        };
        Some(Self {
            node_id: u64::from_le_bytes(bytes[0..8].try_into().ok()?),
            boot_count: u64::from_le_bytes(bytes[8..16].try_into().ok()?),
            uptime_ticks: u64::from_le_bytes(bytes[16..24].try_into().ok()?),
            health,
            device_count: bytes[25],
            workload_count: bytes[26],
            capabilities: u32::from_le_bytes(bytes[28..32].try_into().ok()?),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FabricError {
    /// Frame shorter than header+tag or longer than max.
    Length,
    /// Bad magic or unsupported version/kind.
    Format,
    /// HMAC tag mismatch (tamper or wrong key).
    Authentication,
    /// Nonce not greater than the last accepted nonce.
    Replay,
    /// Sender is not the configured peer.
    UnknownPeer,
    /// Payload does not match the frame kind.
    Payload,
}

impl FabricError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Format => "format",
            Self::Authentication => "authentication",
            Self::Replay => "replay",
            Self::UnknownPeer => "unknown-peer",
            Self::Payload => "payload",
        }
    }
}

/// Remote-observe-only policy: Observe allowed, every
/// other capability rule-denied or fail-closed.
pub fn fabric_policy() -> Policy {
    let mut policy = Policy::empty(
        FABRIC_POLICY_EPOCH,
        FABRIC_POLICY_NONCE,
        crate::content_hash(b"zyros-fabric-observe-only-v1"),
    );
    let _ = policy.add_rule(PolicyRule {
        capability: Capability::Observe,
        allow: true,
    });
    policy
}

/// One node's fabric endpoint state. The key is
/// provisioned out of band; FAB-01 defines no key
/// exchange and the key never crosses the wire.
pub struct FabricEndpoint {
    key: [u8; 32],
    pub own_id: u64,
    pub peer_id: u64,
    tx_nonce: u64,
    last_rx_nonce: u64,
    pub peer_summary: Option<InventorySummary>,
    pub accepted: u64,
    pub rejected: u64,
    pub audit: AuditLog,
}

impl FabricEndpoint {
    pub const fn new(key: [u8; 32], own_id: u64, peer_id: u64) -> Self {
        Self {
            key,
            own_id,
            peer_id,
            tx_nonce: 0,
            last_rx_nonce: 0,
            peer_summary: None,
            accepted: 0,
            rejected: 0,
            audit: AuditLog::new(),
        }
    }

    fn seal(
        &mut self,
        kind: FabricKind,
        payload: &[u8],
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> usize {
        self.tx_nonce += 1;
        out[0..4].copy_from_slice(&FABRIC_MAGIC);
        out[4] = FABRIC_VERSION;
        out[5] = kind as u8;
        out[6..8].copy_from_slice(&[0, 0]);
        out[8..16].copy_from_slice(&self.own_id.to_le_bytes());
        out[16..24].copy_from_slice(&self.tx_nonce.to_le_bytes());
        out[24..26].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        out[26..28].copy_from_slice(&[0, 0]);
        out[FABRIC_HEADER_BYTES..FABRIC_HEADER_BYTES + payload.len()].copy_from_slice(payload);
        let signed = FABRIC_HEADER_BYTES + payload.len();
        let tag = hmac_sha256(&self.key, &out[..signed]);
        out[signed..signed + FABRIC_TAG_BYTES].copy_from_slice(&tag);
        signed + FABRIC_TAG_BYTES
    }

    /// Announce this node with its inventory summary.
    pub fn hello(&mut self, inventory: &Inventory, out: &mut [u8; FABRIC_MAX_FRAME]) -> usize {
        self.hello_summary(&InventorySummary::of(inventory), out)
    }

    /// FAB-02: hello from a pre-built summary (the
    /// kernel builds the native summary; netsvc, which
    /// owns the wire, never fabricates inventory).
    pub fn hello_summary(
        &mut self,
        summary: &InventorySummary,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> usize {
        let mut payload = [0u8; FABRIC_SUMMARY_BYTES];
        summary.encode(&mut payload);
        self.seal(FabricKind::Hello, &payload, out)
    }

    /// FAB-02: raise the tx nonce floor (e.g. to the
    /// boot tick) so a restarted endpoint does not
    /// reuse low nonces a peer already accepted.
    pub fn seed_tx_nonce(&mut self, floor: u64) {
        if floor > self.tx_nonce {
            self.tx_nonce = floor;
        }
    }

    /// Request the peer's inventory summary. The payload
    /// names the requested capability so the peer's
    /// policy gate decides; only Observe is ever granted.
    pub fn observe_request(
        &mut self,
        capability: Capability,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> usize {
        let payload = [capability as u8];
        self.seal(FabricKind::ObserveRequest, &payload, out)
    }

    /// Verify and handle one received datagram. On an
    /// allowed observe request, writes the response
    /// frame and returns its length. Authentication and
    /// replay checks run before policy; a rejected frame
    /// changes no state except counters and audit.
    pub fn handle(
        &mut self,
        frame: &[u8],
        inventory: &Inventory,
        tick: u64,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> Result<Option<usize>, FabricError> {
        self.handle_summary(frame, &InventorySummary::of(inventory), tick, out)
    }

    /// FAB-02: `handle` against a pre-built summary.
    /// A `peer_id` of 0 learns the first authenticated
    /// sender (trust on first use, FAB-02 native node:
    /// no enrollment exists yet); a configured peer is
    /// enforced exactly as FAB-01.
    pub fn handle_summary(
        &mut self,
        frame: &[u8],
        summary: &InventorySummary,
        tick: u64,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> Result<Option<usize>, FabricError> {
        match self.handle_inner(frame, summary, tick, out) {
            Ok(done) => {
                self.accepted += 1;
                Ok(done)
            }
            Err(error) => {
                self.rejected += 1;
                self.audit
                    .push(tick, AuditKind::PolicyDenied, self.peer_id, None);
                Err(error)
            }
        }
    }

    fn handle_inner(
        &mut self,
        frame: &[u8],
        own_summary: &InventorySummary,
        tick: u64,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> Result<Option<usize>, FabricError> {
        if frame.len() < FABRIC_HEADER_BYTES + FABRIC_TAG_BYTES || frame.len() > FABRIC_MAX_FRAME {
            return Err(FabricError::Length);
        }
        if frame[0..4] != FABRIC_MAGIC || frame[4] != FABRIC_VERSION {
            return Err(FabricError::Format);
        }
        let kind = FabricKind::from_u8(frame[5]).ok_or(FabricError::Format)?;
        let sender = u64::from_le_bytes(frame[8..16].try_into().unwrap());
        let nonce = u64::from_le_bytes(frame[16..24].try_into().unwrap());
        let payload_len = u16::from_le_bytes(frame[24..26].try_into().unwrap()) as usize;
        if payload_len > FABRIC_MAX_PAYLOAD
            || frame.len() != FABRIC_HEADER_BYTES + payload_len + FABRIC_TAG_BYTES
        {
            return Err(FabricError::Length);
        }
        if self.peer_id != 0 && sender != self.peer_id {
            return Err(FabricError::UnknownPeer);
        }
        let signed = FABRIC_HEADER_BYTES + payload_len;
        let expected = hmac_sha256(&self.key, &frame[..signed]);
        if !constant_time_eq(&expected, &frame[signed..]) {
            return Err(FabricError::Authentication);
        }
        if nonce <= self.last_rx_nonce {
            return Err(FabricError::Replay);
        }
        let payload = &frame[FABRIC_HEADER_BYTES..signed];
        // Validate payload shape before consuming nonce.
        let summary = match kind {
            FabricKind::Hello | FabricKind::ObserveResponse => {
                Some(InventorySummary::decode(payload).ok_or(FabricError::Payload)?)
            }
            FabricKind::ObserveRequest => {
                if payload_len != 1 {
                    return Err(FabricError::Payload);
                }
                None
            }
            FabricKind::Denied => None,
        };
        self.last_rx_nonce = nonce;
        if self.peer_id == 0 {
            // FAB-02 trust-on-first-use learn, only
            // after authentication + replay checks.
            self.peer_id = sender;
        }
        match kind {
            FabricKind::Hello | FabricKind::ObserveResponse => {
                self.peer_summary = summary;
                self.audit
                    .push(tick, AuditKind::InventorySampled, sender, None);
                Ok(None)
            }
            FabricKind::Denied => {
                self.audit.push(tick, AuditKind::PolicyDenied, sender, None);
                Ok(None)
            }
            FabricKind::ObserveRequest => {
                let capability = Capability::ALL.get(payload[0] as usize).copied();
                let decision = match capability {
                    Some(cap) => evaluate_policy(
                        &fabric_policy(),
                        FABRIC_POLICY_EPOCH,
                        FABRIC_POLICY_NONCE,
                        cap,
                    ),
                    None => PolicyDecision::Deny(DenialProvenance {
                        reason: crate::DenialReason::NoRule,
                        capability: Capability::Observe,
                        policy_epoch: FABRIC_POLICY_EPOCH,
                        policy_hash: fabric_policy().hash,
                        presented_epoch: FABRIC_POLICY_EPOCH,
                    }),
                };
                match decision {
                    PolicyDecision::Allow => {
                        let mut body = [0u8; FABRIC_SUMMARY_BYTES];
                        own_summary.encode(&mut body);
                        let len = self.seal(FabricKind::ObserveResponse, &body, out);
                        self.audit
                            .push(tick, AuditKind::InventorySampled, sender, None);
                        Ok(Some(len))
                    }
                    PolicyDecision::Deny(provenance) => {
                        let body = [provenance.reason as u8];
                        let len = self.seal(FabricKind::Denied, &body, out);
                        self.audit.push(tick, AuditKind::PolicyDenied, sender, None);
                        Ok(Some(len))
                    }
                }
            }
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// HMAC-SHA-256 (RFC 2104) over the SHA-256 below.
pub fn hmac_sha256(key: &[u8; 32], message: &[u8]) -> [u8; 32] {
    let mut inner = [0x36u8; 64];
    let mut outer = [0x5cu8; 64];
    for i in 0..32 {
        inner[i] ^= key[i];
        outer[i] ^= key[i];
    }
    let mut buf = [0u8; 64 + FABRIC_MAX_FRAME];
    buf[..64].copy_from_slice(&inner);
    buf[64..64 + message.len()].copy_from_slice(message);
    let inner_hash = sha256(&buf[..64 + message.len()]);
    let mut buf2 = [0u8; 64 + 32];
    buf2[..64].copy_from_slice(&outer);
    buf2[64..].copy_from_slice(&inner_hash);
    sha256(&buf2)
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 (FIPS 180-4), allocation-free, bounded input
/// (fabric frames only; longer input is truncated by
/// the caller's buffer contract, never here).
pub fn sha256(message: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (message.len() as u64) * 8;
    let mut block = [0u8; 64];
    let mut offset = 0;
    loop {
        let remaining = message.len() - offset;
        if remaining >= 64 {
            block.copy_from_slice(&message[offset..offset + 64]);
            compress(&mut h, &block);
            offset += 64;
            continue;
        }
        // Final block(s) with padding.
        block = [0u8; 64];
        block[..remaining].copy_from_slice(&message[offset..]);
        block[remaining] = 0x80;
        if remaining >= 56 {
            compress(&mut h, &block);
            block = [0u8; 64];
        }
        block[56..64].copy_from_slice(&bit_len.to_be_bytes());
        compress(&mut h, &block);
        break;
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
        (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}
