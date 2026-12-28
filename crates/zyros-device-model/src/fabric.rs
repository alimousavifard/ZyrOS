// SPDX-License-Identifier: MIT OR Apache-2.0
//! FAB-01 (ADR-121) authenticated two-node link,
//! hardened by SEC-01 (ADR-132).
//!
//! Wire v2: one fixed-format frame in a single UDP
//! datagram. The signed header names sender AND
//! recipient (0 = broadcast, Hello only), a random
//! per-incarnation session id and a strictly
//! monotonic per-session sequence number. Every
//! frame is HMAC-SHA-256 authenticated under a
//! provisioned pre-shared key (SEC-01: no key is
//! compiled in; see ADR-132 provisioning).
//!
//! Session establishment is challenge-response: a
//! Hello from an unknown session never learns the
//! peer. The receiver answers with a Challenge
//! carrying a fresh random value; only a Proof
//! echoing that value, in the announced session
//! with a higher sequence, establishes the peer.
//! A captured Hello/Proof pair therefore cannot be
//! replayed after the receiver restarts (the new
//! challenge differs), and a rebooted sender is not
//! locked out (its new random session re-proves
//! instead of competing with old sequence numbers).
//! Frames from our own id (reflection) and frames
//! addressed to another recipient are rejected
//! before any state changes.
//!
//! Honest scope: authentication, replay and
//! reflection protection only. Payloads are
//! plaintext; there is no encryption and no key
//! exchange. The only remote capability is Observe;
//! every other requested capability is denied by
//! policy with provenance, before any state change.

use crate::{
    evaluate_policy, AuditKind, AuditLog, Capability, DenialProvenance, HealthState, Inventory,
    Policy, PolicyDecision, PolicyRule,
};

/// Frame magic and wire version. SEC-01 bumps both:
/// v1 frames (no recipient/session/challenge) are
/// rejected, never downgraded.
pub const FABRIC_MAGIC: [u8; 4] = *b"ZYF2";
pub const FABRIC_VERSION: u8 = 2;
/// Header: magic(4) version(1) kind(1) reserved(2)
/// sender(8) recipient(8) session(8) seq(8)
/// payload_len(2) reserved(2).
pub const FABRIC_HEADER_BYTES: usize = 44;
pub const FABRIC_TAG_BYTES: usize = 32;
pub const FABRIC_MAX_PAYLOAD: usize = 64;
pub const FABRIC_MAX_FRAME: usize = FABRIC_HEADER_BYTES + FABRIC_MAX_PAYLOAD + FABRIC_TAG_BYTES;
/// Fixed inventory-summary payload size.
pub const FABRIC_SUMMARY_BYTES: usize = 40;
/// Challenge value size (Challenge payload, and the
/// echo prefix of a Proof payload).
pub const FABRIC_CHALLENGE_BYTES: usize = 8;
/// A pending challenge stays answerable this many
/// ticks (one operator fabric window).
pub const FABRIC_CHALLENGE_TICKS: u64 = 1024;
pub const FABRIC_POLICY_EPOCH: u64 = 1;
pub const FABRIC_POLICY_NONCE: u64 = 0xfab_0001;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FabricKind {
    Hello = 1,
    ObserveRequest = 2,
    ObserveResponse = 3,
    Denied = 4,
    /// SEC-01: receiver-issued session challenge.
    Challenge = 5,
    /// SEC-01: sender proof echoing the challenge.
    Proof = 6,
}

impl FabricKind {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Hello),
            2 => Some(Self::ObserveRequest),
            3 => Some(Self::ObserveResponse),
            4 => Some(Self::Denied),
            5 => Some(Self::Challenge),
            6 => Some(Self::Proof),
            _ => None,
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::ObserveRequest => "observe-request",
            Self::ObserveResponse => "observe-response",
            Self::Denied => "denied",
            Self::Challenge => "challenge",
            Self::Proof => "proof",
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FabricError {
    /// Frame shorter than header+tag or longer than max.
    Length,
    /// Bad magic or unsupported version/kind.
    Format,
    /// HMAC tag mismatch (tamper or wrong key).
    Authentication,
    /// Sequence not greater than the last accepted
    /// sequence in the established/pending session.
    Replay,
    /// Sender is not the configured/established peer.
    UnknownPeer,
    /// Payload does not match the frame kind.
    Payload,
    /// SEC-01: sender is our own id (reflection).
    SelfFrame,
    /// SEC-01: recipient is neither us nor (Hello
    /// only) broadcast.
    WrongRecipient,
    /// SEC-01: capability/summary frame before the
    /// session challenge was proven.
    NotEstablished,
    /// SEC-01: Proof without a live matching
    /// challenge (stale, replayed or expired).
    BadProof,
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
            Self::SelfFrame => "self-frame",
            Self::WrongRecipient => "wrong-recipient",
            Self::NotEstablished => "not-established",
            Self::BadProof => "bad-proof",
        }
    }
}

/// SplitMix64 finalizer: derives nonzero session ids
/// and challenge values from caller entropy. This is
/// mixing, not a randomness source; callers supply
/// RDRAND/CSPRNG entropy (netsvc) or test values.
const fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    if z == 0 {
        0x5a59_4652_4943_3032
    } else {
        z
    }
}

/// One node's fabric endpoint state. The key is
/// provisioned out of band (SEC-01 operator
/// provisioning; never compiled in, never on the
/// wire). `peer_id` is the configured peer, or 0 to
/// learn the first peer that completes the
/// challenge-response proof (trust on first use is
/// now proof-gated, not Hello-gated).
pub struct FabricEndpoint {
    key: [u8; 32],
    pub own_id: u64,
    pub peer_id: u64,
    own_session: u64,
    tx_seq: u64,
    /// Established peer session (0 = none proven yet).
    peer_session: u64,
    last_rx_seq: u64,
    /// Pending inbound proof: candidate announced by
    /// Hello, awaiting its Proof echo.
    pending_peer: u64,
    pending_session: u64,
    pending_seq: u64,
    pending_challenge: u64,
    pending_expiry: u64,
    /// Candidate learned from a Challenge addressed
    /// to us, so Proof/Observe name the right
    /// recipient before establishment completes.
    candidate_peer: u64,
    candidate_session: u64,
    candidate_seq: u64,
    pub peer_summary: Option<InventorySummary>,
    pub accepted: u64,
    pub rejected: u64,
    pub audit: AuditLog,
}

impl FabricEndpoint {
    /// `entropy` seeds the random own session id;
    /// a restarted endpoint must pass fresh entropy
    /// so its sequence space never collides with the
    /// previous incarnation (SEC-01 reboot lockout).
    pub const fn new(key: [u8; 32], own_id: u64, peer_id: u64, entropy: u64) -> Self {
        Self {
            key,
            own_id,
            peer_id,
            own_session: mix64(entropy ^ own_id.rotate_left(17)),
            tx_seq: 0,
            peer_session: 0,
            last_rx_seq: 0,
            pending_peer: 0,
            pending_session: 0,
            pending_seq: 0,
            pending_challenge: 0,
            pending_expiry: 0,
            candidate_peer: 0,
            candidate_session: 0,
            candidate_seq: 0,
            peer_summary: None,
            accepted: 0,
            rejected: 0,
            audit: AuditLog::new(),
        }
    }

    /// True once the peer proved the session
    /// challenge; only then are summaries recorded
    /// and Observe served.
    pub const fn established(&self) -> bool {
        self.peer_session != 0
    }

    pub const fn own_session(&self) -> u64 {
        self.own_session
    }

    /// SEC-01: replace key/session (new provisioning
    /// or netsvc restart). Any established or pending
    /// peer state is forgotten: a new key must
    /// re-prove from scratch.
    pub fn reprovision(&mut self, key: [u8; 32], entropy: u64) {
        *self = Self::new(key, self.own_id, 0, entropy);
    }

    fn seal(
        &mut self,
        kind: FabricKind,
        recipient: u64,
        payload: &[u8],
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> usize {
        self.tx_seq += 1;
        out[0..4].copy_from_slice(&FABRIC_MAGIC);
        out[4] = FABRIC_VERSION;
        out[5] = kind as u8;
        out[6..8].copy_from_slice(&[0, 0]);
        out[8..16].copy_from_slice(&self.own_id.to_le_bytes());
        out[16..24].copy_from_slice(&recipient.to_le_bytes());
        out[24..32].copy_from_slice(&self.own_session.to_le_bytes());
        out[32..40].copy_from_slice(&self.tx_seq.to_le_bytes());
        out[40..42].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        out[42..44].copy_from_slice(&[0, 0]);
        out[FABRIC_HEADER_BYTES..FABRIC_HEADER_BYTES + payload.len()].copy_from_slice(payload);
        let signed = FABRIC_HEADER_BYTES + payload.len();
        let tag = hmac_sha256(&self.key, &out[..signed]);
        out[signed..signed + FABRIC_TAG_BYTES].copy_from_slice(&tag);
        signed + FABRIC_TAG_BYTES
    }

    /// Announce this node (broadcast, recipient 0):
    /// invites a Challenge; learns nothing by itself.
    pub fn hello(&mut self, inventory: &Inventory, out: &mut [u8; FABRIC_MAX_FRAME]) -> usize {
        self.hello_summary(&InventorySummary::of(inventory), out)
    }

    pub fn hello_summary(
        &mut self,
        summary: &InventorySummary,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> usize {
        let mut payload = [0u8; FABRIC_SUMMARY_BYTES];
        summary.encode(&mut payload);
        self.seal(FabricKind::Hello, 0, &payload, out)
    }

    fn hello_to(
        &mut self,
        recipient: u64,
        summary: &InventorySummary,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> usize {
        let mut payload = [0u8; FABRIC_SUMMARY_BYTES];
        summary.encode(&mut payload);
        self.seal(FabricKind::Hello, recipient, &payload, out)
    }

    /// Request the peer's inventory summary. The
    /// recipient is the established (or candidate)
    /// peer; the peer serves it only after proof.
    pub fn observe_request(
        &mut self,
        capability: Capability,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> usize {
        let recipient = if self.peer_id != 0 {
            self.peer_id
        } else {
            self.candidate_peer
        };
        let payload = [capability as u8];
        self.seal(FabricKind::ObserveRequest, recipient, &payload, out)
    }

    /// Verify and handle one received datagram.
    /// `entropy` freshens an issued challenge; it
    /// must come from a CSPRNG/RDRAND in production
    /// so a captured Proof can never answer a future
    /// challenge. Authentication, recipient,
    /// reflection and session checks run before
    /// policy; a rejected frame changes no state
    /// except counters and audit.
    pub fn handle(
        &mut self,
        frame: &[u8],
        inventory: &Inventory,
        tick: u64,
        entropy: u64,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> Result<Option<usize>, FabricError> {
        self.handle_summary(frame, &InventorySummary::of(inventory), tick, entropy, out)
    }

    pub fn handle_summary(
        &mut self,
        frame: &[u8],
        summary: &InventorySummary,
        tick: u64,
        entropy: u64,
        out: &mut [u8; FABRIC_MAX_FRAME],
    ) -> Result<Option<usize>, FabricError> {
        match self.handle_inner(frame, summary, tick, entropy, out) {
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

    fn established_sender(&self, sender: u64, session: u64) -> bool {
        self.peer_session != 0 && sender == self.peer_id && session == self.peer_session
    }

    fn handle_inner(
        &mut self,
        frame: &[u8],
        own_summary: &InventorySummary,
        tick: u64,
        entropy: u64,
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
        let recipient = u64::from_le_bytes(frame[16..24].try_into().unwrap());
        let session = u64::from_le_bytes(frame[24..32].try_into().unwrap());
        let seq = u64::from_le_bytes(frame[32..40].try_into().unwrap());
        let payload_len = u16::from_le_bytes(frame[40..42].try_into().unwrap()) as usize;
        if payload_len > FABRIC_MAX_PAYLOAD
            || frame.len() != FABRIC_HEADER_BYTES + payload_len + FABRIC_TAG_BYTES
        {
            return Err(FabricError::Length);
        }
        // SEC-01 reflection: our own frame (e.g. our
        // broadcast Hello looped back) never learns
        // us as our own peer.
        if sender == self.own_id || sender == 0 || session == 0 {
            return Err(FabricError::SelfFrame);
        }
        // SEC-01 recipient binding: the recipient is
        // inside the HMAC, and only broadcast Hello
        // may name recipient 0.
        let broadcast = recipient == 0;
        if broadcast && kind != FabricKind::Hello {
            return Err(FabricError::WrongRecipient);
        }
        if !broadcast && recipient != self.own_id {
            return Err(FabricError::WrongRecipient);
        }
        if self.peer_id != 0 && sender != self.peer_id && kind != FabricKind::Hello {
            return Err(FabricError::UnknownPeer);
        }
        let signed = FABRIC_HEADER_BYTES + payload_len;
        let expected = hmac_sha256(&self.key, &frame[..signed]);
        if !constant_time_eq(&expected, &frame[signed..]) {
            return Err(FabricError::Authentication);
        }
        let payload = &frame[FABRIC_HEADER_BYTES..signed];
        match kind {
            FabricKind::Hello => {
                let summary = InventorySummary::decode(payload).ok_or(FabricError::Payload)?;
                if summary.node_id != sender {
                    return Err(FabricError::Payload);
                }
                if self.established_sender(sender, session) {
                    if seq <= self.last_rx_seq {
                        return Err(FabricError::Replay);
                    }
                    self.last_rx_seq = seq;
                    self.peer_summary = Some(summary);
                    self.audit
                        .push(tick, AuditKind::InventorySampled, sender, None);
                    // Answer a broadcast Hello unicast;
                    // a unicast Hello is the answer and
                    // replying again would ping-pong.
                    if broadcast {
                        let len = self.hello_to(sender, own_summary, out);
                        return Ok(Some(len));
                    }
                    return Ok(None);
                }
                if self.peer_id != 0 && sender != self.peer_id {
                    return Err(FabricError::UnknownPeer);
                }
                // Unknown/new session (first contact or
                // rebooted peer): do not learn yet.
                // Issue a fresh challenge; only the
                // Proof echo establishes this session.
                // A repeated Hello in the pending
                // session must still advance sequence.
                if sender == self.pending_peer
                    && session == self.pending_session
                    && seq <= self.pending_seq
                {
                    return Err(FabricError::Replay);
                }
                let mut seed = [0u8; 40];
                seed[0..8].copy_from_slice(b"ZYF2CHAL");
                seed[8..16].copy_from_slice(&sender.to_le_bytes());
                seed[16..24].copy_from_slice(&session.to_le_bytes());
                seed[24..32].copy_from_slice(&entropy.to_le_bytes());
                seed[32..40].copy_from_slice(&tick.to_le_bytes());
                let tag = hmac_sha256(&self.key, &seed);
                let challenge = u64::from_le_bytes(tag[0..8].try_into().unwrap());
                self.pending_peer = sender;
                self.pending_session = session;
                self.pending_seq = seq;
                self.pending_challenge = challenge;
                self.pending_expiry = tick.saturating_add(FABRIC_CHALLENGE_TICKS);
                let len = self.seal(FabricKind::Challenge, sender, &challenge.to_le_bytes(), out);
                Ok(Some(len))
            }
            FabricKind::Challenge => {
                if payload_len != FABRIC_CHALLENGE_BYTES {
                    return Err(FabricError::Payload);
                }
                if self.peer_id != 0 && sender != self.peer_id {
                    return Err(FabricError::UnknownPeer);
                }
                if sender == self.candidate_peer
                    && session == self.candidate_session
                    && seq <= self.candidate_seq
                {
                    return Err(FabricError::Replay);
                }
                let challenge = u64::from_le_bytes(payload.try_into().unwrap());
                self.candidate_peer = sender;
                self.candidate_session = session;
                self.candidate_seq = seq;
                let mut body = [0u8; FABRIC_CHALLENGE_BYTES + FABRIC_SUMMARY_BYTES];
                body[..FABRIC_CHALLENGE_BYTES].copy_from_slice(&challenge.to_le_bytes());
                own_summary.encode(&mut body[FABRIC_CHALLENGE_BYTES..]);
                let len = self.seal(FabricKind::Proof, sender, &body, out);
                Ok(Some(len))
            }
            FabricKind::Proof => {
                if payload_len != FABRIC_CHALLENGE_BYTES + FABRIC_SUMMARY_BYTES {
                    return Err(FabricError::Payload);
                }
                let echo =
                    u64::from_le_bytes(payload[..FABRIC_CHALLENGE_BYTES].try_into().unwrap());
                let summary = InventorySummary::decode(&payload[FABRIC_CHALLENGE_BYTES..])
                    .ok_or(FabricError::Payload)?;
                if summary.node_id != sender {
                    return Err(FabricError::Payload);
                }
                // The proof must answer the live
                // challenge for exactly this peer and
                // session, in sequence order. A
                // captured proof answers an old
                // challenge and fails here after any
                // restart, because pending state and
                // the challenge value are fresh.
                if sender != self.pending_peer
                    || session != self.pending_session
                    || echo != self.pending_challenge
                    || tick > self.pending_expiry
                {
                    return Err(FabricError::BadProof);
                }
                if seq <= self.pending_seq {
                    return Err(FabricError::Replay);
                }
                self.peer_id = sender;
                self.peer_session = session;
                self.last_rx_seq = seq;
                self.pending_peer = 0;
                self.pending_session = 0;
                self.pending_challenge = 0;
                self.peer_summary = Some(summary);
                self.audit
                    .push(tick, AuditKind::InventorySampled, sender, None);
                // Confirm establishment with our Hello
                // so the peer can challenge/prove us in
                // the other direction symmetrically.
                let len = self.hello_to(sender, own_summary, out);
                Ok(Some(len))
            }
            FabricKind::ObserveRequest | FabricKind::ObserveResponse | FabricKind::Denied => {
                if !self.established_sender(sender, session) {
                    return Err(FabricError::NotEstablished);
                }
                if seq <= self.last_rx_seq {
                    return Err(FabricError::Replay);
                }
                match kind {
                    FabricKind::ObserveResponse => {
                        let summary =
                            InventorySummary::decode(payload).ok_or(FabricError::Payload)?;
                        if summary.node_id != sender {
                            return Err(FabricError::Payload);
                        }
                        self.last_rx_seq = seq;
                        self.peer_summary = Some(summary);
                        self.audit
                            .push(tick, AuditKind::InventorySampled, sender, None);
                        Ok(None)
                    }
                    FabricKind::Denied => {
                        self.last_rx_seq = seq;
                        self.audit.push(tick, AuditKind::PolicyDenied, sender, None);
                        Ok(None)
                    }
                    _ => {
                        if payload_len != 1 {
                            return Err(FabricError::Payload);
                        }
                        self.last_rx_seq = seq;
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
                                let len =
                                    self.seal(FabricKind::ObserveResponse, sender, &body, out);
                                self.audit
                                    .push(tick, AuditKind::InventorySampled, sender, None);
                                Ok(Some(len))
                            }
                            PolicyDecision::Deny(provenance) => {
                                let body = [provenance.reason as u8];
                                let len = self.seal(FabricKind::Denied, sender, &body, out);
                                self.audit.push(tick, AuditKind::PolicyDenied, sender, None);
                                Ok(Some(len))
                            }
                        }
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
