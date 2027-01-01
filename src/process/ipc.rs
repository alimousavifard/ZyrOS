// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-03 bounded IPC channels, console line discipline and echo batching (ARCH-01 split of `process.rs`; behavior unchanged).
//!
//! Declared from `src/process.rs` with `#[path]` and
//! re-exported at the process root, so the standalone
//! `MODEL=src/process.rs` host steps and every caller
//! path (`crate::process::...`) are unchanged.
use super::*;

/// NV-03 bounded directed-channel IPC model (ADR-088). Pure and
/// allocation-free: four channels, each a FIFO of at most
/// IPC_QUEUE_DEPTH fixed-capacity frames (1..=128 payload
/// bytes), exactly one receiver (claimed by the recv grant at
/// spawn; init pre-claims console-in), any number of granted
/// senders. Send is non-blocking: queue-full is -EAGAIN, a
/// terminated receiver is -EPIPE. Send before the receiver is
/// spawned queues (bounded) so init can prove queue-full
/// before spawning the consumer. Recv blocks (guest dispatcher
/// state) when the queue is empty. Rejected operations leave
/// the table unchanged except for their error counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcMessage {
    pub sender: u64,
    /// IPC-01 (ADR-162): kernel-stamped sender uid
    /// and primary gid. Never user-supplied, so a
    /// payload claiming another identity is inert.
    pub sender_uid: u16,
    pub sender_gid: u16,
    /// RES-01 (ADR-110): stable service identity of the
    /// sender (never the pid, which changes on restart)
    /// and its supervisor generation. Quota accounting
    /// sums over generations; attribution keeps both.
    pub service: u64,
    pub generation: u64,
    pub len: usize,
    pub bytes: [u8; IPC_MSG_BYTES],
}

impl IpcMessage {
    pub const EMPTY: Self = Self {
        sender: 0,
        sender_uid: 0,
        sender_gid: 0,
        service: 0,
        generation: 0,
        len: 0,
        bytes: [0; IPC_MSG_BYTES],
    };

    #[allow(dead_code)]
    pub fn checksum(&self) -> u64 {
        checksum_fnv1a64(&self.bytes[..self.len])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcError {
    Perm,
    /// IPC-01: grant held, but the endpoint
    /// owner/group/other mode denies this uid.
    Access,
    Inval,
    Again,
    Pipe,
    /// Recv would block: queue empty, receiver granted.
    Block,
}

/// IPC-01 caller identity as the kernel knows it:
/// descriptor uid, primary gid, and whether the uid
/// is a member of the endpoint's gid (the guest
/// resolves membership from the persistent group
/// table; the model never trusts a user claim).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcCaller {
    pub uid: u16,
    pub gid: u16,
    pub member: bool,
}

impl IpcCaller {
    pub const ROOT: Self = Self {
        uid: 0,
        gid: 0,
        member: true,
    };
    pub const fn new(uid: u16, gid: u16, member: bool) -> Self {
        Self { uid, gid, member }
    }
}

/// IPC-01 endpoint policy: owner uid, group gid and
/// 9-bit mode. Send = write bit, recv = read bit,
/// delegation = execute bit, owner/group/other
/// precedence, root bypasses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcPolicy {
    pub owner: u16,
    pub gid: u16,
    pub mode: u16,
}

impl IpcPolicy {
    pub const fn new(owner: u16, gid: u16, mode: u16) -> Self {
        Self { owner, gid, mode }
    }
    pub fn allows(&self, caller: IpcCaller, bits: u16) -> bool {
        if caller.uid == 0 {
            return true;
        }
        let shift = if caller.uid == self.owner {
            6
        } else if caller.member {
            3
        } else {
            0
        };
        (self.mode >> shift) & bits == bits
    }
    #[allow(dead_code)]
    pub const fn pack(&self) -> u64 {
        self.owner as u64 | ((self.gid as u64) << 16) | ((self.mode as u64) << 32)
    }
}

/// IPC-01 audit op codes in the denial ring.
pub const IPC_AUDIT_SEND: u8 = 0;
pub const IPC_AUDIT_RECV: u8 = 1;
pub const IPC_AUDIT_DELEGATE: u8 = 2;
pub const IPC_AUDIT_SET: u8 = 3;
#[allow(dead_code)]
pub const IPC_AUDIT_GET: u8 = 4;
pub const IPC_AUDIT_WRITE: u8 = 5;

#[derive(Clone, Copy)]
struct IpcChannel {
    policy: IpcPolicy,
    /// False only for channel 2 before its first
    /// receiver claim establishes the owner.
    policy_set: bool,
    queue: [IpcMessage; IPC_QUEUE_DEPTH],
    head: usize,
    len: usize,
    receiver: u64,
    receiver_dead: bool,
    blocked_receiver: u64,
    /// PERF-06 (ADR-103): a wake notification is already
    /// outstanding (receiver woken, not yet re-blocked),
    /// so further sends coalesce instead of waking again.
    wake_pending: bool,
}

impl IpcChannel {
    const fn new() -> Self {
        Self {
            policy: IpcPolicy::new(0, 0, 0o770),
            policy_set: false,
            queue: [IpcMessage::EMPTY; IPC_QUEUE_DEPTH],
            head: 0,
            len: 0,
            receiver: 0,
            receiver_dead: false,
            blocked_receiver: 0,
            wake_pending: false,
        }
    }
}

pub struct IpcTable {
    channels: [IpcChannel; IPC_CHANNELS],
    send_ok: u64,
    recv_ok: u64,
    kernel_sends: u64,
    send_eagain: u64,
    send_epipe: u64,
    send_eperm: u64,
    send_einval: u64,
    recv_eperm: u64,
    recv_einval: u64,
    discarded: u64,
    /// PERF-06: sends whose wake notification coalesced
    /// into an already-runnable / already-notified
    /// receiver instead of waking it again.
    wake_coalesced: u64,
    /// PERF-11 (ADR-105): sends refused by a per-service
    /// IPC quota (distinct from a full channel queue).
    quota_rejects: u64,
    /// IPC-01 bounded denial ring (uid, channel,
    /// op), drained by init into the persistent log.
    audit: [(u16, u8, u8); 4],
    audit_len: usize,
    send_eaccess: u64,
    recv_eaccess: u64,
}

impl Default for IpcTable {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl IpcTable {
    /// Fresh table with init (pid 1) as console-in receiver.
    pub const fn new() -> Self {
        let mut channels = [IpcChannel::new(); IPC_CHANNELS];
        // IPC-01 fixed system endpoints: console-out
        // is world-writable but owner-readable only,
        // console-in is ack-writable,
        // owner-readable only, channel 3 (pong /
        // net requests) is root group. Channel 2 is
        // established by its first receiver claim.
        channels[CHAN_CONSOLE_OUT as usize].policy = IpcPolicy::new(0, 0, 0o622);
        channels[CHAN_CONSOLE_OUT as usize].policy_set = true;
        channels[CHAN_CONSOLE_IN as usize].policy = IpcPolicy::new(0, 0, 0o622);
        channels[CHAN_CONSOLE_IN as usize].policy_set = true;
        channels[CHAN_PONG as usize].policy = IpcPolicy::new(0, 0, 0o660);
        channels[CHAN_PONG as usize].policy_set = true;
        channels[CHAN_CONSOLE_IN as usize].receiver = 1;
        Self {
            channels,
            send_ok: 0,
            recv_ok: 0,
            kernel_sends: 0,
            send_eagain: 0,
            send_epipe: 0,
            send_eperm: 0,
            send_einval: 0,
            recv_eperm: 0,
            recv_einval: 0,
            discarded: 0,
            wake_coalesced: 0,
            quota_rejects: 0,
            audit: [(0, 0, 0); 4],
            audit_len: 0,
            send_eaccess: 0,
            recv_eaccess: 0,
        }
    }

    pub fn send_ok(&self) -> u64 {
        self.send_ok
    }
    pub fn recv_ok(&self) -> u64 {
        self.recv_ok
    }
    pub fn kernel_sends(&self) -> u64 {
        self.kernel_sends
    }
    pub fn send_eagain(&self) -> u64 {
        self.send_eagain
    }
    pub fn send_epipe(&self) -> u64 {
        self.send_epipe
    }
    pub fn send_eperm(&self) -> u64 {
        self.send_eperm
    }
    pub fn send_einval(&self) -> u64 {
        self.send_einval
    }
    pub fn recv_eperm(&self) -> u64 {
        self.recv_eperm
    }
    pub fn recv_einval(&self) -> u64 {
        self.recv_einval
    }
    pub fn discarded(&self) -> u64 {
        self.discarded
    }
    #[allow(dead_code)]
    pub fn wake_coalesced(&self) -> u64 {
        self.wake_coalesced
    }
    pub fn quota_rejects(&self) -> u64 {
        self.quota_rejects
    }
    pub fn send_eaccess(&self) -> u64 {
        self.send_eaccess
    }
    pub fn recv_eaccess(&self) -> u64 {
        self.recv_eaccess
    }

    pub fn policy(&self, channel: u64) -> Option<IpcPolicy> {
        self.channels.get(channel as usize).map(|c| c.policy)
    }

    fn note_deny(&mut self, uid: u16, channel: u64, op: u8) {
        if self.audit_len < 4 {
            self.audit[self.audit_len] = (uid, channel as u8, op);
            self.audit_len += 1;
        } else {
            self.audit.rotate_left(1);
            self.audit[3] = (uid, channel as u8, op);
        }
    }

    /// Record a denial decided outside the table
    /// (disabled/unknown caller uid in the guest).
    pub fn note_external_deny(&mut self, uid: u16, channel: u64, op: u8) {
        self.note_deny(uid, channel, op);
    }

    /// Oldest recorded denial, if any.
    pub fn audit_drain(&mut self) -> Option<(u16, u8, u8)> {
        if self.audit_len == 0 {
            return None;
        }
        let first = self.audit[0];
        self.audit.rotate_left(1);
        self.audit_len -= 1;
        Some(first)
    }

    /// IPC-01 set endpoint policy: owner or root
    /// only. The guest validates that the new owner
    /// is enabled and the gid exists.
    pub fn set_policy(
        &mut self,
        caller: IpcCaller,
        channel: u64,
        policy: IpcPolicy,
    ) -> Result<(), IpcError> {
        if channel as usize >= IPC_CHANNELS || policy.mode > 0o777 {
            return Err(IpcError::Inval);
        }
        let current = self.channels[channel as usize].policy;
        if caller.uid != 0 && caller.uid != current.owner {
            self.note_deny(caller.uid, channel, IPC_AUDIT_SET);
            return Err(IpcError::Access);
        }
        let chan = &mut self.channels[channel as usize];
        chan.policy = policy;
        chan.policy_set = true;
        Ok(())
    }

    /// IPC-01 delegate one grant: caller must hold
    /// it and the execute bit; the target class must
    /// hold write (send copy) or read (recv transfer,
    /// receiver slot moves to the target). Returns
    /// the grant bit the guest adds to the target;
    /// for recv the guest also revokes the caller's.
    pub fn delegate(
        &mut self,
        caller: IpcCaller,
        caller_grants: u64,
        target: IpcCaller,
        target_pid: u64,
        channel: u64,
        recv: bool,
    ) -> Result<u64, IpcError> {
        if channel as usize >= IPC_CHANNELS || target_pid == 0 {
            return Err(IpcError::Inval);
        }
        let grant = if recv {
            grant_recv(channel)
        } else {
            grant_send(channel)
        };
        if caller_grants & grant == 0 {
            return Err(IpcError::Perm);
        }
        let policy = self.channels[channel as usize].policy;
        let target_bits = if recv { 4 } else { 2 };
        if !policy.allows(caller, 1) || !policy.allows(target, target_bits) {
            self.note_deny(caller.uid, channel, IPC_AUDIT_DELEGATE);
            return Err(IpcError::Access);
        }
        if recv {
            if self.channels[channel as usize].receiver == 0 {
                return Err(IpcError::Pipe);
            }
            let chan = &mut self.channels[channel as usize];
            chan.receiver = target_pid;
            chan.receiver_dead = false;
            chan.blocked_receiver = 0;
            chan.wake_pending = false;
        }
        Ok(grant)
    }

    /// PERF-11 (ADR-105): messages `sender` currently holds
    /// queued across every channel.
    pub fn queued_by_sender(&self, sender: u64) -> u64 {
        self.channels
            .iter()
            .flat_map(|chan| {
                (0..chan.len)
                    .map(move |index| chan.queue[(chan.head + index) % IPC_QUEUE_DEPTH].sender)
            })
            .filter(|queued_sender| *queued_sender == sender)
            .count() as u64
    }

    /// RES-01 (ADR-110): messages attributed to service
    /// `service` currently queued across every channel,
    /// summed over all generations. A restart therefore
    /// inherits the previous generation's queued messages
    /// against its IPC quota until they drain or are
    /// discarded on receiver claim: restart is not a
    /// quota evasion path.
    pub fn queued_by_service(&self, service: u64) -> u64 {
        self.channels
            .iter()
            .flat_map(|chan| {
                (0..chan.len)
                    .map(move |index| chan.queue[(chan.head + index) % IPC_QUEUE_DEPTH].service)
            })
            .filter(|queued_service| *queued_service == service)
            .count() as u64
    }

    /// RES-01: messages attributed to exactly one
    /// (service, generation) pair currently queued.
    pub fn queued_by_key(&self, key: ServiceKey) -> u64 {
        self.channels
            .iter()
            .flat_map(|chan| {
                (0..chan.len).map(move |index| {
                    let message = chan.queue[(chan.head + index) % IPC_QUEUE_DEPTH];
                    (message.service, message.generation)
                })
            })
            .filter(|queued| *queued == (key.service, key.generation))
            .count() as u64
    }

    pub fn receiver(&self, channel: u64) -> u64 {
        if channel as usize >= IPC_CHANNELS {
            return 0;
        }
        self.channels[channel as usize].receiver
    }

    pub fn receiver_live(&self, channel: u64) -> bool {
        if channel as usize >= IPC_CHANNELS {
            return false;
        }
        let chan = &self.channels[channel as usize];
        chan.receiver != 0 && !chan.receiver_dead
    }

    pub fn queue_len(&self, channel: u64) -> usize {
        if channel as usize >= IPC_CHANNELS {
            return 0;
        }
        self.channels[channel as usize].len
    }

    pub fn blocked_receiver(&self, channel: u64) -> u64 {
        if channel as usize >= IPC_CHANNELS {
            return 0;
        }
        self.channels[channel as usize].blocked_receiver
    }

    pub fn all_queues_empty(&self) -> bool {
        self.channels.iter().all(|chan| chan.len == 0)
    }

    /// Claim receiver slots for a freshly spawned process.
    /// A dead receiver's channel resets (queue discarded);
    /// claiming a live receiver is rejected by the spawn
    /// table before construction, so this cannot conflict.
    pub fn claim_receivers(&mut self, pid: u64, grants: u64, caller: IpcCaller) {
        for channel in 0..IPC_CHANNELS {
            if grants & grant_recv(channel as u64) == 0 {
                continue;
            }
            let chan = &mut self.channels[channel];
            // IPC-01: first claim of an unestablished
            // endpoint (channel 2) fixes its owner to
            // the claimant uid and gid to the
            // claimant primary gid, mode 0o770. Later
            // claims never move the owner.
            if !chan.policy_set {
                chan.policy = IpcPolicy::new(caller.uid, caller.gid, 0o770);
                chan.policy_set = true;
            }
            if chan.receiver_dead {
                self.discarded += chan.len as u64;
                chan.head = 0;
                chan.len = 0;
            }
            chan.receiver = pid;
            chan.receiver_dead = false;
            chan.blocked_receiver = 0;
            chan.wake_pending = false;
        }
    }

    fn enqueue(&mut self, channel: usize, message: IpcMessage) -> Result<u64, IpcError> {
        let chan = &mut self.channels[channel];
        if chan.receiver_dead {
            return Err(IpcError::Pipe);
        }
        if chan.len >= IPC_QUEUE_DEPTH {
            return Err(IpcError::Again);
        }
        // PERF-06 wakeup coalescing: only a blocked
        // receiver is woken. If it is already runnable
        // with a notification outstanding or messages
        // already queued, this send coalesces into that
        // pending wake instead of notifying again.
        if chan.blocked_receiver == 0 && chan.receiver != 0 && (chan.wake_pending || chan.len > 0) {
            self.wake_coalesced += 1;
        }
        let tail = (chan.head + chan.len) % IPC_QUEUE_DEPTH;
        chan.queue[tail] = message;
        chan.len += 1;
        if chan.blocked_receiver != 0 {
            chan.wake_pending = true;
        }
        Ok(chan.blocked_receiver)
    }

    /// Granted send. Returns the blocked receiver pid to wake
    /// (0 when nobody is blocked; the message stays queued).
    /// The guest delivers to a woken receiver by dequeueing
    /// through `deliver_blocked`, preserving FIFO order.
    pub fn send(
        &mut self,
        sender: u64,
        caller: IpcCaller,
        key: ServiceKey,
        grants: u64,
        channel: u64,
        bytes: &[u8],
    ) -> Result<u64, IpcError> {
        if channel as usize >= IPC_CHANNELS || bytes.is_empty() || bytes.len() > IPC_MSG_BYTES {
            self.send_einval += 1;
            return Err(IpcError::Inval);
        }
        if grants & grant_send(channel) == 0 {
            self.send_eperm += 1;
            return Err(IpcError::Perm);
        }
        if !self.channels[channel as usize].policy.allows(caller, 2) {
            self.send_eaccess += 1;
            self.note_deny(caller.uid, channel, IPC_AUDIT_SEND);
            return Err(IpcError::Access);
        }
        let mut message = IpcMessage::EMPTY;
        message.sender = sender;
        message.sender_uid = caller.uid;
        message.sender_gid = caller.gid;
        message.service = key.service;
        message.generation = key.generation;
        message.len = bytes.len();
        message.bytes[..bytes.len()].copy_from_slice(bytes);
        match self.enqueue(channel as usize, message) {
            Ok(wake) => {
                self.send_ok += 1;
                Ok(wake)
            }
            Err(IpcError::Again) => {
                self.send_eagain += 1;
                Err(IpcError::Again)
            }
            Err(error) => {
                self.send_epipe += 1;
                Err(error)
            }
        }
    }

    /// PERF-11 (ADR-105) granted send under a per-service
    /// IPC quota; RES-01 (ADR-110) keys the accounting by
    /// stable service identity instead of pid. When the
    /// service already holds `quota` messages queued
    /// across all channels and all generations the send
    /// is refused `-EAGAIN` and counted as a quota
    /// reject, even if the target channel still has
    /// room; the table is otherwise unchanged.
    #[allow(clippy::too_many_arguments)]
    pub fn send_with_quota(
        &mut self,
        sender: u64,
        caller: IpcCaller,
        key: ServiceKey,
        grants: u64,
        channel: u64,
        bytes: &[u8],
        quota: u64,
    ) -> Result<u64, IpcError> {
        if self.queued_by_service(key.service) >= quota {
            self.quota_rejects += 1;
            self.send_eagain += 1;
            return Err(IpcError::Again);
        }
        self.send(sender, caller, key, grants, channel, bytes)
    }

    /// Kernel-originated send (console echo, completed input
    /// line): sender pid 0, no grant, same bounded queue.
    pub fn kernel_send(&mut self, channel: u64, bytes: &[u8]) -> Result<u64, IpcError> {
        if channel as usize >= IPC_CHANNELS || bytes.is_empty() || bytes.len() > IPC_MSG_BYTES {
            return Err(IpcError::Inval);
        }
        let mut message = IpcMessage::EMPTY;
        message.sender = 0;
        message.service = ServiceKey::KERNEL.service;
        message.generation = ServiceKey::KERNEL.generation;
        message.len = bytes.len();
        message.bytes[..bytes.len()].copy_from_slice(bytes);
        let wake = self.enqueue(channel as usize, message)?;
        self.kernel_sends += 1;
        Ok(wake)
    }

    /// Console write enqueue: a granted sender's bytes become
    /// a console-out message. Counted with kernel sends only
    /// in the guest's write counters, not send_ok, because it
    /// entered through the write syscall; the returned wake
    /// pid is the console service when it is recv-blocked.
    pub fn console_write(
        &mut self,
        sender: u64,
        caller: IpcCaller,
        key: ServiceKey,
        grants: u64,
        bytes: &[u8],
    ) -> Result<u64, IpcError> {
        if bytes.is_empty() || bytes.len() > IPC_MSG_BYTES {
            return Err(IpcError::Inval);
        }
        if grants & grant_send(CHAN_CONSOLE_OUT) == 0 {
            return Err(IpcError::Perm);
        }
        if !self.channels[CHAN_CONSOLE_OUT as usize]
            .policy
            .allows(caller, 2)
        {
            self.note_deny(caller.uid, CHAN_CONSOLE_OUT, IPC_AUDIT_WRITE);
            return Err(IpcError::Access);
        }
        if !self.receiver_live(CHAN_CONSOLE_OUT) {
            return Err(IpcError::Pipe);
        }
        let mut message = IpcMessage::EMPTY;
        message.sender = sender;
        message.sender_uid = caller.uid;
        message.sender_gid = caller.gid;
        message.service = key.service;
        message.generation = key.generation;
        message.len = bytes.len();
        message.bytes[..bytes.len()].copy_from_slice(bytes);
        self.enqueue(CHAN_CONSOLE_OUT as usize, message)
    }

    fn dequeue(&mut self, channel: usize) -> Option<IpcMessage> {
        let chan = &mut self.channels[channel];
        if chan.len == 0 {
            return None;
        }
        let message = chan.queue[chan.head];
        chan.queue[chan.head] = IpcMessage::EMPTY;
        chan.head = (chan.head + 1) % IPC_QUEUE_DEPTH;
        chan.len -= 1;
        self.recv_ok += 1;
        Some(message)
    }

    /// Granted recv: a queued message, or Block (the guest
    /// parks the caller and records it via `note_blocked`).
    pub fn recv(
        &mut self,
        pid: u64,
        caller: IpcCaller,
        grants: u64,
        channel: u64,
    ) -> Result<IpcMessage, IpcError> {
        if channel as usize >= IPC_CHANNELS {
            self.recv_einval += 1;
            return Err(IpcError::Inval);
        }
        if grants & grant_recv(channel) == 0 || self.channels[channel as usize].receiver != pid {
            self.recv_eperm += 1;
            return Err(IpcError::Perm);
        }
        if !self.channels[channel as usize].policy.allows(caller, 4) {
            self.recv_eaccess += 1;
            self.note_deny(caller.uid, channel, IPC_AUDIT_RECV);
            return Err(IpcError::Access);
        }
        match self.dequeue(channel as usize) {
            Some(message) => Ok(message),
            None => Err(IpcError::Block),
        }
    }

    /// Record that the receiver is parked in a blocking recv.
    pub fn note_blocked(&mut self, pid: u64, channel: u64) {
        if (channel as usize) < IPC_CHANNELS {
            self.channels[channel as usize].blocked_receiver = pid;
            self.channels[channel as usize].wake_pending = false;
        }
    }

    /// Deliver the head message to the parked receiver after
    /// a send woke it. Exactly once: clears the parked mark.
    pub fn deliver_blocked(&mut self, channel: u64) -> Option<(u64, IpcMessage)> {
        if channel as usize >= IPC_CHANNELS {
            return None;
        }
        let pid = self.channels[channel as usize].blocked_receiver;
        if pid == 0 {
            return None;
        }
        let message = self.dequeue(channel as usize)?;
        self.channels[channel as usize].blocked_receiver = 0;
        Some((pid, message))
    }

    /// A process terminated: channels it received on become
    /// dead pipes (later sends -EPIPE, queued messages stay
    /// until a new receiver claims and discards them).
    pub fn terminate(&mut self, pid: u64) {
        for chan in self.channels.iter_mut() {
            if chan.receiver == pid {
                chan.receiver_dead = true;
                chan.blocked_receiver = 0;
                chan.wake_pending = false;
            }
        }
    }
}

/// NV-03 minimal console line discipline (ADR-088): printable
/// bytes append (bounded 128) and echo, backspace/DEL removes
/// one byte and echoes erase, CR/LF completes the line and
/// echoes CRLF, other control bytes are ignored. Pure model;
/// the guest owns COM1 polling and echo delivery to the
/// console service.
pub struct LineDiscipline {
    buffer: [u8; CONSOLE_LINE_BYTES],
    len: usize,
    dropped: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEvent {
    /// Echo these bytes through the console service.
    Echo([u8; 3], usize),
    /// Line complete; echo CRLF and deliver the line.
    Complete,
    /// Byte ignored (control byte, or backspace on empty).
    Ignored,
}

impl Default for LineDiscipline {
    fn default() -> Self {
        Self::new()
    }
}

impl LineDiscipline {
    pub const fn new() -> Self {
        Self {
            buffer: [0; CONSOLE_LINE_BYTES],
            len: 0,
            dropped: 0,
        }
    }

    pub fn line(&self) -> &[u8] {
        &self.buffer[..self.len]
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.len = 0;
    }

    pub fn feed(&mut self, byte: u8) -> LineEvent {
        match byte {
            b'\r' | b'\n' => LineEvent::Complete,
            0x08 | 0x7f => {
                if self.len == 0 {
                    LineEvent::Ignored
                } else {
                    self.len -= 1;
                    LineEvent::Echo([0x08, b' ', 0x08], 3)
                }
            }
            0x20..=0x7e => {
                if self.len >= CONSOLE_LINE_BYTES {
                    self.dropped += 1;
                    return LineEvent::Ignored;
                }
                self.buffer[self.len] = byte;
                self.len += 1;
                LineEvent::Echo([byte, 0, 0], 1)
            }
            _ => LineEvent::Ignored,
        }
    }
}

/// PERF-06 console echo batching (ADR-103): echo bytes
/// from one available input burst coalesce into a
/// single bounded console-out IPC message instead of
/// one message (and one console-service wake/dispatch
/// cycle) per byte. The byte stream is identical and
/// in order; only message boundaries move. The guest
/// flushes at safe points only: line completion, a
/// full batch, or the end of the available burst (so a
/// lone typed byte still echoes immediately, never
/// held waiting for more input).
pub struct EchoBatch {
    buffer: [u8; IPC_MSG_BYTES],
    len: usize,
    batches: u64,
    bytes: u64,
}

impl Default for EchoBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoBatch {
    pub const fn new() -> Self {
        Self {
            buffer: [0; IPC_MSG_BYTES],
            len: 0,
            batches: 0,
            bytes: 0,
        }
    }

    #[allow(dead_code)]
    pub fn batches(&self) -> u64 {
        self.batches
    }

    #[allow(dead_code)]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Append one echo chunk. When the chunk does not
    /// fit, the pending batch is returned for flushing
    /// first and the chunk starts a fresh batch.
    pub fn push(&mut self, chunk: &[u8]) -> Option<([u8; IPC_MSG_BYTES], usize)> {
        let flushed = if self.len > 0 && self.len + chunk.len() > IPC_MSG_BYTES {
            self.take()
        } else {
            None
        };
        self.buffer[self.len..self.len + chunk.len()].copy_from_slice(chunk);
        self.len += chunk.len();
        flushed
    }

    /// Flush the pending batch, if any, counting it.
    pub fn take(&mut self) -> Option<([u8; IPC_MSG_BYTES], usize)> {
        if self.len == 0 {
            return None;
        }
        let batch = (self.buffer, self.len);
        self.batches += 1;
        self.bytes += self.len as u64;
        self.len = 0;
        Some(batch)
    }
}
