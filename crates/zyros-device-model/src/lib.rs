// SPDX-License-Identifier: MIT OR Apache-2.0
//! D-01 (ADR-119): the ZyrOS device model.
//!
//! One allocation-free, `no_std` vocabulary shared by the
//! native node today and by a future managed (hosted) node:
//! `Node`, `Device`, `Identity`, `Inventory`, `Health`,
//! `Capability`, `Policy`, `Workload`, `Task`,
//! `ExecutionResult` and `AuditEvent`. The kernel builds
//! the native inventory from devices and services that
//! actually exist in the running system (single BSP, Buddy
//! RAM, virtio-blk store with its FIX-02 mount state, COM1
//! console, LAPIC timer, virtio-net presence/link, and the
//! supervised service table with live states) and serves
//! it to the operator `device` command. Nothing here
//! invents hardware: an absent NIC is an absent device,
//! a recovery mount is degraded health, and a zero node
//! identity stays zero (FIX-02 identity protection).
//!
//! Policy, task execution and audit are model-and-design
//! only in D-01: the types and the pure decision function
//! exist and are host-tested, but no kernel gate enforces
//! them yet and no task runs through them. The policy
//! staleness guard (monotonic epoch plus nonce), denial
//! provenance (the exact policy epoch/hash that denied)
//! and the per-run evidence manifest are recorded design
//! inputs for the Fabric/policy layer; see ADR-119 for
//! attribution. No mechanism is copied from any external
//! protocol and no wire format is defined here.

#![no_std]

#[cfg(test)]
extern crate std;

/// Model version. Append-only within a major version:
/// new kinds/capabilities append, existing values never
/// change meaning.
pub const DEVICE_MODEL_VERSION: (u64, u64) = (0, 1);

/// Bounded inventory sizes. The native node uses six
/// devices and five workloads; the bounds leave room for
/// a managed node's richer inventory without allocation.
pub const MAX_DEVICES: usize = 12;
pub const MAX_WORKLOADS: usize = 8;
pub const MAX_POLICY_RULES: usize = 8;
pub const MAX_AUDIT_EVENTS: usize = 16;
/// The operator device line fits the FIX-05 node-line
/// frame; formatting is bounded and never truncates a
/// native inventory (host tests pin the extremes).
pub const DEVICE_LINE_BYTES: usize = 256;

/// Stable node identity. `id == 0` is the recovery
/// identity: storage could not prove a persisted
/// identity and none was minted (FIX-02). Identity is
/// not authority; policy decides what a node may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub id: u64,
    pub boot_count: u64,
    pub kind: NodeKind,
}

impl Identity {
    pub const fn is_recovery(self) -> bool {
        self.id == 0
    }
}

/// A native node runs the ZyrOS kernel; a managed node is
/// an existing system (first: Linux) reporting the same
/// model through an agent. D-01 implements only native
/// inventory; the kind exists so both share one model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Native,
    Managed,
}

impl NodeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Managed => "managed",
        }
    }
}

/// Health of a node, device or workload. `Absent` is a
/// device that was probed and is not there; `Stopped` is
/// a workload that exists and is not running. Neither is
/// silently reported as healthy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthState {
    Healthy,
    Degraded,
    Failed,
    Absent,
    Stopped,
    Unknown,
}

impl HealthState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Failed => "failed",
            Self::Absent => "absent",
            Self::Stopped => "stopped",
            Self::Unknown => "unknown",
        }
    }
    /// Worst-of rollup for inventory summaries.
    pub const fn worst(self, other: Self) -> Self {
        const fn rank(state: HealthState) -> u8 {
            match state {
                HealthState::Healthy => 0,
                HealthState::Stopped => 1,
                HealthState::Unknown => 2,
                HealthState::Absent => 3,
                HealthState::Degraded => 4,
                HealthState::Failed => 5,
            }
        }
        if rank(other) > rank(self) {
            other
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    pub state: HealthState,
    pub uptime_ticks: u64,
    pub restarts: u64,
}

impl Health {
    pub const fn new(state: HealthState, uptime_ticks: u64, restarts: u64) -> Self {
        Self {
            state,
            uptime_ticks,
            restarts,
        }
    }
}

/// One thing a node, device or workload can do. Policy
/// rules grant or deny capabilities; a capability present
/// in an inventory is a claim the platform must be able
/// to back, not a permission by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Observe,
    Console,
    StorageRead,
    StorageWrite,
    Network,
    Spawn,
    ServiceControl,
    Power,
}

impl Capability {
    pub const ALL: [Capability; 8] = [
        Capability::Observe,
        Capability::Console,
        Capability::StorageRead,
        Capability::StorageWrite,
        Capability::Network,
        Capability::Spawn,
        Capability::ServiceControl,
        Capability::Power,
    ];
    pub const fn bit(self) -> u32 {
        1 << match self {
            Self::Observe => 0,
            Self::Console => 1,
            Self::StorageRead => 2,
            Self::StorageWrite => 3,
            Self::Network => 4,
            Self::Spawn => 5,
            Self::ServiceControl => 6,
            Self::Power => 7,
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Observe => "observe",
            Self::Console => "console",
            Self::StorageRead => "storage-read",
            Self::StorageWrite => "storage-write",
            Self::Network => "network",
            Self::Spawn => "spawn",
            Self::ServiceControl => "service-control",
            Self::Power => "power",
        }
    }
}

/// A set of capabilities as a bitmask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CapabilitySet(pub u32);

impl CapabilitySet {
    pub const EMPTY: Self = Self(0);
    pub const fn of(capabilities: &[Capability]) -> Self {
        let mut bits = 0u32;
        let mut index = 0;
        while index < capabilities.len() {
            bits |= capabilities[index].bit();
            index += 1;
        }
        Self(bits)
    }
    pub const fn contains(self, capability: Capability) -> bool {
        self.0 & capability.bit() != 0
    }
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Cpu,
    Memory,
    Storage,
    Console,
    Timer,
    Network,
    Other,
}

impl DeviceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Storage => "storage",
            Self::Console => "console",
            Self::Timer => "timer",
            Self::Network => "network",
            Self::Other => "other",
        }
    }
}

/// One inventoried device. `detail` is a small
/// kind-specific quantity the platform can prove (RAM
/// frames for memory, 1 for the single BSP, link state
/// 0/1 for network); it is never a marketing number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: u64,
    pub kind: DeviceKind,
    pub name: &'static str,
    pub health: HealthState,
    pub detail: u64,
    pub capabilities: CapabilitySet,
}

/// One supervised unit of work on the node (a service
/// today; an agent workload later). `generation` is the
/// start count, so a restarted workload is the same
/// workload at a new generation, matching RES-01
/// service+generation accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Workload {
    pub id: u64,
    pub name: &'static str,
    pub state: WorkloadState,
    pub generation: u64,
    pub restarts: u64,
    pub capabilities: CapabilitySet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkloadState {
    Idle,
    Running,
    Backoff,
    Stopped,
    Failed,
    Stopping,
}

impl WorkloadState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Backoff => "backoff",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Stopping => "stopping",
        }
    }
    pub const fn health(self) -> HealthState {
        match self {
            Self::Running => HealthState::Healthy,
            Self::Idle | Self::Stopped => HealthState::Stopped,
            Self::Backoff | Self::Stopping => HealthState::Degraded,
            Self::Failed => HealthState::Failed,
        }
    }
}

/// The node itself: identity plus rolled-up health.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub identity: Identity,
    pub health: Health,
}

/// A bounded snapshot of one node: its devices and
/// workloads at one sampled tick. This is the unit a
/// future Fabric exchanges; D-01 only builds and reports
/// the native one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inventory {
    pub node: Node,
    pub sampled_tick: u64,
    pub devices: [Option<Device>; MAX_DEVICES],
    pub device_count: usize,
    pub workloads: [Option<Workload>; MAX_WORKLOADS],
    pub workload_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelError {
    /// More devices/workloads than the bounded model holds.
    Capacity,
    /// Two devices or workloads share an id or a name.
    Duplicate,
    /// A count field disagrees with the populated slots.
    CountMismatch,
    /// An empty name, or a name outside `[a-z0-9-]`.
    BadName,
}

fn name_is_valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 16
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

impl Inventory {
    pub const fn empty(node: Node, sampled_tick: u64) -> Self {
        Self {
            node,
            sampled_tick,
            devices: [None; MAX_DEVICES],
            device_count: 0,
            workloads: [None; MAX_WORKLOADS],
            workload_count: 0,
        }
    }

    pub fn add_device(&mut self, device: Device) -> Result<(), ModelError> {
        if !name_is_valid(device.name) {
            return Err(ModelError::BadName);
        }
        if self.device_count >= MAX_DEVICES {
            return Err(ModelError::Capacity);
        }
        for existing in self.devices[..self.device_count].iter().flatten() {
            if existing.id == device.id || existing.name == device.name {
                return Err(ModelError::Duplicate);
            }
        }
        self.devices[self.device_count] = Some(device);
        self.device_count += 1;
        Ok(())
    }

    pub fn add_workload(&mut self, workload: Workload) -> Result<(), ModelError> {
        if !name_is_valid(workload.name) {
            return Err(ModelError::BadName);
        }
        if self.workload_count >= MAX_WORKLOADS {
            return Err(ModelError::Capacity);
        }
        for existing in self.workloads[..self.workload_count].iter().flatten() {
            if existing.id == workload.id || existing.name == workload.name {
                return Err(ModelError::Duplicate);
            }
        }
        self.workloads[self.workload_count] = Some(workload);
        self.workload_count += 1;
        Ok(())
    }

    /// Structural validity: counts match populated slots,
    /// ids/names unique, names well-formed. Identity zero
    /// is valid (recovery); it is reported, not hidden.
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.device_count > MAX_DEVICES || self.workload_count > MAX_WORKLOADS {
            return Err(ModelError::Capacity);
        }
        let mut rebuilt = Inventory::empty(self.node, self.sampled_tick);
        for device in self.devices.iter().flatten() {
            rebuilt.add_device(*device)?;
        }
        if rebuilt.device_count != self.device_count {
            return Err(ModelError::CountMismatch);
        }
        for workload in self.workloads.iter().flatten() {
            rebuilt.add_workload(*workload)?;
        }
        if rebuilt.workload_count != self.workload_count {
            return Err(ModelError::CountMismatch);
        }
        Ok(())
    }

    /// Worst health across node, devices and workloads.
    /// An absent optional device (no NIC) does not degrade
    /// the node below `Absent`; callers that require a
    /// device check it by name.
    pub fn rolled_up_health(&self) -> HealthState {
        let mut state = self.node.health.state;
        for device in self.devices[..self.device_count].iter().flatten() {
            // An absent optional device (no NIC) is
            // inventoried honestly but does not degrade
            // the node; callers that require it check by
            // name.
            if device.health != HealthState::Absent {
                state = state.worst(device.health);
            }
        }
        for workload in self.workloads[..self.workload_count].iter().flatten() {
            // Idle/stopped optional workloads do not degrade
            // the node; backoff/stopping/failed do.
            let health = workload.state.health();
            if health != HealthState::Stopped {
                state = state.worst(health);
            }
        }
        state
    }

    pub fn device(&self, name: &str) -> Option<Device> {
        self.devices[..self.device_count]
            .iter()
            .flatten()
            .find(|device| device.name == name)
            .copied()
    }

    /// Union of every device and workload capability:
    /// what this node can do, before policy decides what
    /// it may do.
    pub fn capabilities(&self) -> CapabilitySet {
        let mut set = CapabilitySet::EMPTY;
        for device in self.devices[..self.device_count].iter().flatten() {
            set = set.union(device.capabilities);
        }
        for workload in self.workloads[..self.workload_count].iter().flatten() {
            set = set.union(workload.capabilities);
        }
        set
    }
}

/// Live native-node facts the kernel supplies. Every
/// field is sampled from the running system; the model
/// crate never probes hardware itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeFacts {
    pub node_id: u64,
    pub boot_count: u64,
    pub uptime_ticks: u64,
    pub ram_frames: u64,
    pub storage_present: bool,
    /// FIX-02 mount health, mapped by the kernel:
    /// healthy/fresh -> Healthy, degraded/read-only ->
    /// Degraded, corrupt/unsupported -> Failed.
    pub storage_health: HealthState,
    pub storage_writable: bool,
    pub net_present: bool,
    pub net_link_up: bool,
    /// (id, short name, state, generation=starts, restarts)
    /// in supervisor table order.
    pub services: [(u64, &'static str, WorkloadState, u64, u64); 5],
}

/// Build the native inventory from actual devices and
/// services. Device ids are stable small integers in a
/// fixed order (cpu, ram, blk, com1, lapic, net) so two
/// boots of the same machine inventory identically apart
/// from health/detail.
pub fn native_inventory(facts: &NativeFacts) -> Inventory {
    let identity = Identity {
        id: facts.node_id,
        boot_count: facts.boot_count,
        kind: NodeKind::Native,
    };
    let node_health = if identity.is_recovery() {
        HealthState::Degraded
    } else {
        HealthState::Healthy
    };
    let mut inventory = Inventory::empty(
        Node {
            identity,
            health: Health::new(node_health, facts.uptime_ticks, 0),
        },
        facts.uptime_ticks,
    );
    let devices = [
        Device {
            id: 1,
            kind: DeviceKind::Cpu,
            name: "cpu",
            health: HealthState::Healthy,
            detail: 1,
            capabilities: CapabilitySet::of(&[Capability::Spawn]),
        },
        Device {
            id: 2,
            kind: DeviceKind::Memory,
            name: "ram",
            health: HealthState::Healthy,
            detail: facts.ram_frames,
            capabilities: CapabilitySet::EMPTY,
        },
        Device {
            id: 3,
            kind: DeviceKind::Storage,
            name: "blk",
            health: if facts.storage_present {
                facts.storage_health
            } else {
                HealthState::Absent
            },
            detail: u64::from(facts.storage_writable),
            capabilities: if facts.storage_writable {
                CapabilitySet::of(&[Capability::StorageRead, Capability::StorageWrite])
            } else {
                CapabilitySet::of(&[Capability::StorageRead])
            },
        },
        Device {
            id: 4,
            kind: DeviceKind::Console,
            name: "com1",
            health: HealthState::Healthy,
            detail: 1,
            capabilities: CapabilitySet::of(&[Capability::Console, Capability::Observe]),
        },
        Device {
            id: 5,
            kind: DeviceKind::Timer,
            name: "lapic",
            health: HealthState::Healthy,
            detail: 1,
            capabilities: CapabilitySet::EMPTY,
        },
        Device {
            id: 6,
            kind: DeviceKind::Network,
            name: "net",
            health: if !facts.net_present {
                HealthState::Absent
            } else if facts.net_link_up {
                HealthState::Healthy
            } else {
                HealthState::Degraded
            },
            detail: u64::from(facts.net_link_up),
            capabilities: if facts.net_present {
                CapabilitySet::of(&[Capability::Network])
            } else {
                CapabilitySet::EMPTY
            },
        },
    ];
    for device in devices {
        // Fixed table: capacity/duplicate cannot trigger.
        let _ = inventory.add_device(device);
    }
    for (id, name, state, generation, restarts) in facts.services {
        let _ = inventory.add_workload(Workload {
            id,
            name,
            state,
            generation,
            restarts,
            capabilities: CapabilitySet::of(&[Capability::Observe]),
        });
    }
    inventory
}

/// Format the operator device line into the FIX-05
/// 256-byte frame. Native inventories always fit (host
/// tests pin full-width identity/boot/RAM); a foreign
/// inventory that would overflow is cut at a field
/// boundary with a trailing `+` marker rather than
/// silently truncated mid-field.
pub fn format_device_line(inventory: &Inventory, out: &mut [u8; DEVICE_LINE_BYTES]) -> usize {
    struct Line<'a> {
        out: &'a mut [u8; DEVICE_LINE_BYTES],
        len: usize,
        overflow: bool,
    }
    impl Line<'_> {
        fn push(&mut self, bytes: &[u8]) {
            // Reserve room for "+\n" once overflow is possible.
            if self.len + bytes.len() + 2 > DEVICE_LINE_BYTES {
                self.overflow = true;
                return;
            }
            self.out[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
        }
        fn push_dec(&mut self, value: u64) {
            let mut digits = [0u8; 20];
            let mut count = 0usize;
            let mut rest = value;
            loop {
                digits[count] = b'0' + (rest % 10) as u8;
                count += 1;
                rest /= 10;
                if rest == 0 {
                    break;
                }
            }
            digits[..count].reverse();
            self.push(&digits[..count]);
        }
        fn push_hex16(&mut self, value: u64) {
            let mut digits = [0u8; 16];
            for (index, digit) in digits.iter_mut().enumerate() {
                let nibble = ((value >> ((15 - index) * 4)) & 0xf) as u8;
                *digit = if nibble < 10 {
                    b'0' + nibble
                } else {
                    b'a' + nibble - 10
                };
            }
            self.push(&digits);
        }
    }
    let mut line = Line {
        out,
        len: 0,
        overflow: false,
    };
    line.push(b"device: id=");
    line.push_hex16(inventory.node.identity.id);
    line.push(b" ");
    line.push(inventory.node.identity.kind.as_str().as_bytes());
    line.push(b" boot=");
    line.push_dec(inventory.node.identity.boot_count);
    line.push(b" health=");
    line.push(inventory.rolled_up_health().as_str().as_bytes());
    line.push(b" dev=");
    for (index, device) in inventory.devices[..inventory.device_count]
        .iter()
        .flatten()
        .enumerate()
    {
        if index > 0 {
            line.push(b",");
        }
        line.push(device.name.as_bytes());
        line.push(b":");
        line.push(device.health.as_str().as_bytes());
        line.push(b"/");
        line.push_dec(device.detail);
    }
    line.push(b" svc=");
    for (index, workload) in inventory.workloads[..inventory.workload_count]
        .iter()
        .flatten()
        .enumerate()
    {
        if index > 0 {
            line.push(b",");
        }
        line.push(workload.name.as_bytes());
        line.push(b":");
        line.push(workload.state.as_str().as_bytes());
        line.push(b"/");
        line.push_dec(workload.generation);
    }
    if line.overflow {
        line.out[line.len] = b'+';
        line.len += 1;
    }
    line.out[line.len] = b'\n';
    line.len += 1;
    line.len
}

/// One policy rule: a capability is allowed or denied.
/// Rules are evaluated in order; the first match decides
/// and no match denies (fail closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyRule {
    pub capability: Capability,
    pub allow: bool,
}

/// A versioned policy snapshot (design only in D-01; no
/// kernel gate enforces it yet).
///
/// Staleness guard design: every policy carries a
/// monotonic `epoch` and a `nonce`. A presenter must
/// show the current epoch and nonce; an older epoch is
/// stale and denied even if its rules would allow, so a
/// delayed policy update cannot silently widen bounds.
/// `hash` identifies the exact policy content that made
/// a decision, for denial provenance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub epoch: u64,
    pub nonce: u64,
    pub hash: [u8; 32],
    pub rules: [Option<PolicyRule>; MAX_POLICY_RULES],
    pub rule_count: usize,
}

impl Policy {
    pub const fn empty(epoch: u64, nonce: u64, hash: [u8; 32]) -> Self {
        Self {
            epoch,
            nonce,
            hash,
            rules: [None; MAX_POLICY_RULES],
            rule_count: 0,
        }
    }
    pub fn add_rule(&mut self, rule: PolicyRule) -> Result<(), ModelError> {
        if self.rule_count >= MAX_POLICY_RULES {
            return Err(ModelError::Capacity);
        }
        self.rules[self.rule_count] = Some(rule);
        self.rule_count += 1;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenialReason {
    /// Presented epoch is older than the current policy.
    StaleEpoch,
    /// Presented nonce does not match the current policy.
    NonceMismatch,
    /// A rule explicitly denies the capability.
    RuleDeny,
    /// No rule grants the capability (fail closed).
    NoRule,
}

impl DenialReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StaleEpoch => "stale-epoch",
            Self::NonceMismatch => "nonce-mismatch",
            Self::RuleDeny => "rule-deny",
            Self::NoRule => "no-rule",
        }
    }
}

/// Why a request was denied, with provenance: the exact
/// policy epoch and hash that rejected it, recorded at
/// the deciding gate before any mutation (design).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DenialProvenance {
    pub reason: DenialReason,
    pub capability: Capability,
    pub policy_epoch: u64,
    pub policy_hash: [u8; 32],
    pub presented_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow,
    Deny(DenialProvenance),
}

/// Pure policy evaluation (design only). Staleness is
/// checked before rules: a stale presenter is denied
/// regardless of what its old rules allowed.
pub fn evaluate_policy(
    policy: &Policy,
    presented_epoch: u64,
    presented_nonce: u64,
    capability: Capability,
) -> PolicyDecision {
    let deny = |reason| {
        PolicyDecision::Deny(DenialProvenance {
            reason,
            capability,
            policy_epoch: policy.epoch,
            policy_hash: policy.hash,
            presented_epoch,
        })
    };
    if presented_epoch < policy.epoch {
        return deny(DenialReason::StaleEpoch);
    }
    if presented_nonce != policy.nonce {
        return deny(DenialReason::NonceMismatch);
    }
    for rule in policy.rules[..policy.rule_count].iter().flatten() {
        if rule.capability == capability {
            return if rule.allow {
                PolicyDecision::Allow
            } else {
                deny(DenialReason::RuleDeny)
            };
        }
    }
    deny(DenialReason::NoRule)
}

/// A unit of requested work against a workload,
/// requiring one capability. Design only in D-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: u64,
    pub workload_id: u64,
    pub capability: Capability,
    pub state: TaskState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    Pending,
    Running,
    Completed,
    Failed,
    Denied,
}

impl TaskState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Denied => "denied",
        }
    }
}

/// Per-run evidence manifest (design): what ran, under
/// which policy, and the accepted/rejected/dropped/error
/// counts, tied to a run id and a content hash so a run
/// can be replayed or audited later. D-01 defines the
/// shape only; no manifest is produced by the kernel yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvidenceManifest {
    pub run_id: u64,
    pub policy_epoch: u64,
    pub policy_hash: [u8; 32],
    pub accepted: u64,
    pub rejected: u64,
    pub dropped: u64,
    pub errors: u64,
    pub manifest_hash: [u8; 32],
}

/// The recorded outcome of one task, with its evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionResult {
    pub task_id: u64,
    pub state: TaskState,
    pub exit_code: i64,
    pub denial: Option<DenialProvenance>,
    pub evidence: EvidenceManifest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditKind {
    InventorySampled,
    PolicyAllowed,
    PolicyDenied,
    TaskCompleted,
    TaskFailed,
    HealthChanged,
}

impl AuditKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InventorySampled => "inventory-sampled",
            Self::PolicyAllowed => "policy-allowed",
            Self::PolicyDenied => "policy-denied",
            Self::TaskCompleted => "task-completed",
            Self::TaskFailed => "task-failed",
            Self::HealthChanged => "health-changed",
        }
    }
}

/// One audit record. Denials carry their provenance so
/// the trail shows which policy rejected what, not just
/// that something was rejected (design).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditEvent {
    pub seq: u64,
    pub tick: u64,
    pub kind: AuditKind,
    pub subject_id: u64,
    pub denial: Option<DenialProvenance>,
}

/// Bounded audit ring: newest events overwrite oldest,
/// sequence numbers make the loss visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditLog {
    pub events: [Option<AuditEvent>; MAX_AUDIT_EVENTS],
    pub next_seq: u64,
    pub written: u64,
}

impl Default for AuditLog {
    fn default() -> Self {
        Self::new()
    }
}

impl AuditLog {
    pub const fn new() -> Self {
        Self {
            events: [None; MAX_AUDIT_EVENTS],
            next_seq: 1,
            written: 0,
        }
    }
    pub fn push(
        &mut self,
        tick: u64,
        kind: AuditKind,
        subject_id: u64,
        denial: Option<DenialProvenance>,
    ) -> u64 {
        let seq = self.next_seq;
        self.events[(seq as usize - 1) % MAX_AUDIT_EVENTS] = Some(AuditEvent {
            seq,
            tick,
            kind,
            subject_id,
            denial,
        });
        self.next_seq += 1;
        self.written += 1;
        seq
    }
    pub fn latest(&self) -> Option<AuditEvent> {
        if self.written == 0 {
            return None;
        }
        self.events[(self.next_seq as usize - 2) % MAX_AUDIT_EVENTS]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    fn facts() -> NativeFacts {
        NativeFacts {
            node_id: 0x0123_4567_89ab_cdef,
            boot_count: 2,
            uptime_ticks: 3600,
            ram_frames: 65536,
            storage_present: true,
            storage_health: HealthState::Healthy,
            storage_writable: true,
            net_present: true,
            net_link_up: true,
            services: [
                (1, "fault", WorkloadState::Idle, 0, 0),
                (2, "ok", WorkloadState::Running, 1, 0),
                (3, "once", WorkloadState::Idle, 0, 0),
                (4, "net", WorkloadState::Running, 1, 0),
                (5, "kill", WorkloadState::Idle, 0, 0),
            ],
        }
    }

    fn line(inventory: &Inventory) -> String {
        let mut out = [0u8; DEVICE_LINE_BYTES];
        let len = format_device_line(inventory, &mut out);
        String::from_utf8(out[..len].to_vec()).unwrap()
    }

    #[test]
    fn native_inventory_is_valid_and_exact() {
        let inventory = native_inventory(&facts());
        assert_eq!(inventory.validate(), Ok(()));
        assert_eq!(inventory.device_count, 6);
        assert_eq!(inventory.workload_count, 5);
        assert_eq!(
            inventory.device("net").unwrap().health,
            HealthState::Healthy
        );
        assert_eq!(inventory.device("ram").unwrap().detail, 65536);
        assert!(inventory.capabilities().contains(Capability::Network));
        assert!(inventory.capabilities().contains(Capability::StorageWrite));
        assert_eq!(
            line(&inventory),
            "device: id=0123456789abcdef native boot=2 health=healthy \
             dev=cpu:healthy/1,ram:healthy/65536,blk:healthy/1,com1:healthy/1,\
             lapic:healthy/1,net:healthy/1 \
             svc=fault:idle/0,ok:running/1,once:idle/0,net:running/1,kill:idle/0\n"
        );
    }

    #[test]
    fn absent_net_and_recovery_identity_are_honest() {
        let mut facts = facts();
        facts.node_id = 0;
        facts.net_present = false;
        facts.net_link_up = false;
        facts.storage_health = HealthState::Failed;
        facts.storage_writable = false;
        let inventory = native_inventory(&facts);
        assert!(inventory.node.identity.is_recovery());
        assert_eq!(inventory.device("net").unwrap().health, HealthState::Absent);
        assert!(!inventory.capabilities().contains(Capability::Network));
        assert!(!inventory.capabilities().contains(Capability::StorageWrite));
        assert!(inventory.capabilities().contains(Capability::StorageRead));
        assert_eq!(inventory.rolled_up_health(), HealthState::Failed);
        let mut no_net = facts;
        no_net.node_id = 1;
        no_net.storage_health = HealthState::Healthy;
        no_net.storage_writable = true;
        no_net.net_present = false;
        no_net.net_link_up = false;
        assert_eq!(
            native_inventory(&no_net).rolled_up_health(),
            HealthState::Healthy
        );
        assert!(line(&inventory).contains("id=0000000000000000"));
        assert!(line(&inventory).contains("net:absent/0"));
    }

    #[test]
    fn device_line_fits_full_width_values() {
        let mut facts = facts();
        facts.boot_count = u64::MAX;
        facts.ram_frames = u64::MAX;
        let text = line(&native_inventory(&facts));
        assert!(text.len() <= DEVICE_LINE_BYTES);
        assert!(text.contains("boot=18446744073709551615"));
        assert!(text.contains("ram:healthy/18446744073709551615"));
        assert!(!text.contains('+'));
    }

    #[test]
    fn inventory_rejects_duplicates_and_bad_names() {
        let mut inventory = native_inventory(&facts());
        let mut dup = inventory.device("cpu").unwrap();
        dup.name = "cpu2";
        assert_eq!(inventory.add_device(dup), Err(ModelError::Duplicate));
        dup.id = 99;
        dup.name = "Bad Name";
        assert_eq!(inventory.add_device(dup), Err(ModelError::BadName));
        let mut broken = inventory;
        broken.device_count = 3;
        assert_eq!(broken.validate(), Err(ModelError::CountMismatch));
    }

    #[test]
    fn policy_staleness_nonce_and_provenance() {
        let mut policy = Policy::empty(7, 42, [9u8; 32]);
        policy
            .add_rule(PolicyRule {
                capability: Capability::Observe,
                allow: true,
            })
            .unwrap();
        policy
            .add_rule(PolicyRule {
                capability: Capability::Power,
                allow: false,
            })
            .unwrap();
        assert_eq!(
            evaluate_policy(&policy, 7, 42, Capability::Observe),
            PolicyDecision::Allow
        );
        // Stale epoch denies even an allowed capability.
        match evaluate_policy(&policy, 6, 42, Capability::Observe) {
            PolicyDecision::Deny(denial) => {
                assert_eq!(denial.reason, DenialReason::StaleEpoch);
                assert_eq!(denial.policy_epoch, 7);
                assert_eq!(denial.policy_hash, [9u8; 32]);
                assert_eq!(denial.presented_epoch, 6);
            }
            other => panic!("expected stale denial, got {other:?}"),
        }
        match evaluate_policy(&policy, 7, 41, Capability::Observe) {
            PolicyDecision::Deny(denial) => {
                assert_eq!(denial.reason, DenialReason::NonceMismatch)
            }
            other => panic!("expected nonce denial, got {other:?}"),
        }
        match evaluate_policy(&policy, 7, 42, Capability::Power) {
            PolicyDecision::Deny(denial) => assert_eq!(denial.reason, DenialReason::RuleDeny),
            other => panic!("expected rule denial, got {other:?}"),
        }
        match evaluate_policy(&policy, 7, 42, Capability::Spawn) {
            PolicyDecision::Deny(denial) => assert_eq!(denial.reason, DenialReason::NoRule),
            other => panic!("expected no-rule denial, got {other:?}"),
        }
    }

    #[test]
    fn audit_ring_wraps_with_visible_sequence() {
        let mut log = AuditLog::new();
        for tick in 0..(MAX_AUDIT_EVENTS as u64 + 2) {
            log.push(tick, AuditKind::InventorySampled, 1, None);
        }
        assert_eq!(log.written, MAX_AUDIT_EVENTS as u64 + 2);
        assert_eq!(log.latest().unwrap().seq, MAX_AUDIT_EVENTS as u64 + 2);
    }

    #[test]
    fn task_result_carries_evidence_and_denial() {
        let result = ExecutionResult {
            task_id: 1,
            state: TaskState::Denied,
            exit_code: -1,
            denial: Some(DenialProvenance {
                reason: DenialReason::StaleEpoch,
                capability: Capability::Power,
                policy_epoch: 7,
                policy_hash: [9u8; 32],
                presented_epoch: 6,
            }),
            evidence: EvidenceManifest {
                run_id: 1,
                policy_epoch: 7,
                policy_hash: [9u8; 32],
                accepted: 0,
                rejected: 1,
                dropped: 0,
                errors: 0,
                manifest_hash: [0u8; 32],
            },
        };
        assert_eq!(result.state.as_str(), "denied");
        assert_eq!(result.evidence.rejected, 1);
    }
}
