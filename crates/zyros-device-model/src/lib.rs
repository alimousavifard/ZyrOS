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
//! AGT-01 (ADR-120) makes policy, task execution and
//! audit live for one bounded job: the native agent
//! observes the inventory, diagnoses a stopped or
//! degraded service, and may restart it only through
//! the policy gate below, with every decision audited.
//! The policy
//! staleness guard (monotonic epoch plus nonce), denial
//! provenance (the exact policy epoch/hash that denied)
//! and the per-run evidence manifest are recorded design
//! inputs for the Fabric/policy layer; see ADR-119 for
//! attribution. No mechanism is copied from any external
//! protocol. FAB-01 (ADR-121) adds the first wire
//! format in `fabric`: HMAC-authenticated, replay-
//! guarded inventory exchange; remote observe only.

#![no_std]

pub mod fabric;
pub mod intelligence;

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
    pub console_health: HealthState,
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
#[inline(never)]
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
            health: facts.console_health,
            detail: u64::from(facts.console_health == HealthState::Healthy),
            capabilities: if facts.console_health == HealthState::Healthy {
                CapabilitySet::of(&[Capability::Console, Capability::Observe])
            } else {
                CapabilitySet::EMPTY
            },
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
    /// AGT-01: the operator's desired state is stopped;
    /// the agent never overrides operator intent.
    OperatorIntent,
    /// AGT-01: the per-service agent restart budget for
    /// this boot is exhausted.
    AgentBudget,
    /// AGT-01: the per-service agent restart cooldown
    /// has not elapsed yet.
    Cooldown,
    /// AGT-01: a dependency of the service is not
    /// running, so a restart would be refused.
    DependencyDown,
    /// INT-01 (ADR-131): episodic memory shows this
    /// restart remedy already failed for the same
    /// service and cause; escalate to the operator
    /// instead of repeating it.
    RemedyFailed,
}

impl DenialReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StaleEpoch => "stale-epoch",
            Self::NonceMismatch => "nonce-mismatch",
            Self::RuleDeny => "rule-deny",
            Self::NoRule => "no-rule",
            Self::OperatorIntent => "operator-intent",
            Self::AgentBudget => "agent-budget",
            Self::Cooldown => "cooldown",
            Self::DependencyDown => "dependency-down",
            Self::RemedyFailed => "remedy-failed",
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
    /// FIX-AGT-03 (ADR-125): the work was spawned but
    /// its health confirmation (start ack or heartbeat)
    /// has not arrived yet. Spawn success alone is
    /// never `Completed`.
    AwaitingConfirmation,
    /// FIX-AGT-03: confirmation did not arrive inside
    /// the bounded window; the task failed closed even
    /// if the spawned process is still running.
    TimedOut,
}

impl TaskState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Denied => "denied",
            Self::AwaitingConfirmation => "awaiting-confirmation",
            Self::TimedOut => "timed-out",
        }
    }
}

/// Per-run evidence manifest: what ran, against which
/// service incarnation, under which policy, how it was
/// decided and how it ended, plus the real
/// accepted/rejected/dropped/error counters at
/// finalization. FIX-AGT-04 (ADR-125): `manifest_hash`
/// is `content_hash` over the canonical encoding of
/// every other field (see `sealed`), so two different
/// operations never share a manifest identity merely
/// because they share an outcome class. It is content
/// naming, not a signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvidenceManifest {
    pub run_id: u64,
    pub task_id: u64,
    pub service_id: u64,
    /// Generation of the diagnosed incarnation.
    pub generation: u64,
    /// Pid of the spawned incarnation, 0 when none ran.
    pub pid: u64,
    pub previous_state: WorkloadState,
    pub final_state: WorkloadState,
    /// Diagnosed failure class (`none` when not a failure).
    pub cause: &'static str,
    /// Decision/outcome class, e.g. `denied`,
    /// `restart-confirmed`, `restart-timed-out`.
    pub decision: &'static str,
    pub denial_reason: Option<DenialReason>,
    pub started_tick: u64,
    pub completed_tick: u64,
    pub policy_epoch: u64,
    pub policy_hash: [u8; 32],
    pub accepted: u64,
    pub rejected: u64,
    pub dropped: u64,
    pub errors: u64,
    pub manifest_hash: [u8; 32],
}

impl EvidenceManifest {
    /// Canonical encoding of every field except
    /// `manifest_hash` itself: fixed-width little-endian
    /// integers, length-prefixed strings, explicit
    /// discriminants. Bounded; the static cause/decision
    /// vocabularies fit with wide margin.
    #[inline(never)]
    fn encode(&self, out: &mut [u8; 384]) -> usize {
        struct Writer<'a> {
            out: &'a mut [u8; 384],
            len: usize,
        }
        impl Writer<'_> {
            fn bytes(&mut self, bytes: &[u8]) {
                for &byte in bytes {
                    if self.len < self.out.len() {
                        self.out[self.len] = byte;
                        self.len += 1;
                    }
                }
            }
            fn u64(&mut self, value: u64) {
                self.bytes(&value.to_le_bytes());
            }
            fn text(&mut self, text: &str) {
                self.u64(text.len() as u64);
                self.bytes(text.as_bytes());
            }
        }
        let mut writer = Writer { out, len: 0 };
        writer.bytes(b"zyros-evidence-v2");
        writer.u64(self.run_id);
        writer.u64(self.task_id);
        writer.u64(self.service_id);
        writer.u64(self.generation);
        writer.u64(self.pid);
        writer.u64(self.previous_state as u64);
        writer.u64(self.final_state as u64);
        writer.text(self.cause);
        writer.text(self.decision);
        writer.u64(match self.denial_reason {
            None => u64::MAX,
            Some(reason) => reason as u64,
        });
        writer.u64(self.started_tick);
        writer.u64(self.completed_tick);
        writer.u64(self.policy_epoch);
        writer.bytes(&self.policy_hash);
        writer.u64(self.accepted);
        writer.u64(self.rejected);
        writer.u64(self.dropped);
        writer.u64(self.errors);
        writer.len
    }

    /// The manifest with `manifest_hash` computed over
    /// its real contents. Callers build the manifest
    /// with a zero hash and seal it at finalization.
    #[inline(never)]
    pub fn sealed(mut self) -> Self {
        let mut buffer = [0u8; 384];
        let len = self.encode(&mut buffer);
        self.manifest_hash = content_hash(&buffer[..len]);
        self
    }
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

/// AGT-01 (ADR-120): the first real agent. One bounded
/// job on the native node: observe health/device/status,
/// diagnose a stopped or degraded service, and restart
/// it only inside policy. The decision logic here is
/// pure and host-tested; the kernel agent cycle supplies
/// live observations, executes an allowed restart
/// through the supervisor spawn machinery, and records
/// every diagnosis/decision/action in the audit log.
/// Bounds are part of policy, not tuning: at most
/// `AGENT_MAX_RESTARTS_PER_SERVICE` agent restarts per
/// service per boot, at least
/// `AGENT_RESTART_COOLDOWN_TICKS` apart, never against
/// operator desired state, never for validation-only
/// services, never while a dependency is down.
pub const AGENT_CYCLE_TICKS: u64 = 128;
pub const AGENT_MAX_RESTARTS_PER_SERVICE: u64 = 2;
pub const AGENT_RESTART_COOLDOWN_TICKS: u64 = 512;
/// The agent policy epoch/nonce presented by the kernel
/// agent cycle. A future policy update increments the
/// epoch; a stale presenter is denied by
/// `evaluate_policy` before any rule is consulted.
pub const AGENT_POLICY_EPOCH: u64 = 1;
pub const AGENT_POLICY_NONCE: u64 = 0xa67_0001;

/// FNV-1a content hash for policy/evidence identity.
/// This names the exact policy that decided; it is not
/// a cryptographic signature and claims nothing more.
pub const fn content_hash(bytes: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    let mut lane = 0usize;
    while lane < 4 {
        let mut value: u64 = 0xcbf2_9ce4_8422_2325 ^ (lane as u64).wrapping_mul(0x9e37_79b9);
        let mut index = 0usize;
        while index < bytes.len() {
            value ^= bytes[index] as u64;
            value = value.wrapping_mul(0x0000_0100_0000_01b3);
            index += 1;
        }
        let mut byte = 0usize;
        while byte < 8 {
            hash[lane * 8 + byte] = (value >> (byte * 8)) as u8;
            byte += 1;
        }
        lane += 1;
    }
    hash
}

/// The AGT-01 agent policy: observe and service-control
/// are allowed inside the bounds above; spawn, storage
/// write, network and power are denied (no rule, fail
/// closed). The agent has no ambient authority beyond
/// restarting a supervised service it diagnosed.
#[inline(never)]
pub fn agent_policy() -> Policy {
    let mut policy = Policy::empty(
        AGENT_POLICY_EPOCH,
        AGENT_POLICY_NONCE,
        content_hash(b"zyros-agent-policy-v1 observe+service-control"),
    );
    let _ = policy.add_rule(PolicyRule {
        capability: Capability::Observe,
        allow: true,
    });
    let _ = policy.add_rule(PolicyRule {
        capability: Capability::ServiceControl,
        allow: true,
    });
    let _ = policy.add_rule(PolicyRule {
        capability: Capability::Power,
        allow: false,
    });
    policy
}

/// One live service observation for the agent cycle:
/// supervisor state plus the intent/failure facts the
/// device inventory alone does not carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceObservation {
    pub id: u64,
    pub name: &'static str,
    pub state: WorkloadState,
    pub desired_running: bool,
    pub validation_only: bool,
    pub generation: u64,
    pub restarts: u64,
    /// Last termination class name (`none` before any).
    pub last_failure: &'static str,
    /// Whether that class was a failure.
    pub failure: bool,
    /// Dependency mask over service ids.
    pub depends_on: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentAction {
    /// Nothing to do: healthy, already recovering
    /// (backoff), or a transient state.
    None,
    /// Policy allows restarting this service now.
    Restart,
    /// A restart was considered and refused, with
    /// provenance naming the deciding policy.
    Denied(DenialProvenance),
}

impl AgentAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Restart => "restart",
            Self::Denied(_) => "denied",
        }
    }
}

/// The agent's diagnosis for one service: identity,
/// state, failure cause, health and the policy-gated
/// action, or `service_id == 0` when every operational
/// service is healthy/recovering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Diagnosis {
    pub service_id: u64,
    pub name: &'static str,
    pub state: WorkloadState,
    pub cause: &'static str,
    pub health: HealthState,
    pub generation: u64,
    pub action: AgentAction,
}

/// FIX-AGT-02 (ADR-125): structured dedup key. The
/// kernel records/audits a diagnosis only when this
/// changes, so a steady state never spams the log or
/// the audit ring -- but a changed failure cause,
/// health, generation or deciding policy (the full
/// denial provenance, epoch and hash included) is a
/// new diagnosis and is recorded. The previous packed
/// `u64` key omitted cause and health, so a cause
/// change at the same generation was silently deduped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagnosisKey {
    pub service_id: u64,
    pub generation: u64,
    pub state: WorkloadState,
    pub health: HealthState,
    pub cause: &'static str,
    pub action: AgentAction,
}

impl Diagnosis {
    pub const fn healthy() -> Self {
        Self {
            service_id: 0,
            name: "none",
            state: WorkloadState::Running,
            cause: "none",
            health: HealthState::Healthy,
            generation: 0,
            action: AgentAction::None,
        }
    }
    pub const fn key(self) -> DiagnosisKey {
        DiagnosisKey {
            service_id: self.service_id,
            generation: self.generation,
            state: self.state,
            health: self.health,
            cause: self.cause,
            action: self.action,
        }
    }
}

fn denial(policy: &Policy, reason: DenialReason) -> AgentAction {
    AgentAction::Denied(DenialProvenance {
        reason,
        capability: Capability::ServiceControl,
        policy_epoch: policy.epoch,
        policy_hash: policy.hash,
        presented_epoch: AGENT_POLICY_EPOCH,
    })
}

/// FIX-AGT-01 (ADR-125): one cycle's full diagnosis.
/// `primary` is the diagnosis the agent acts on;
/// `skipped` holds every other denied diagnosis found
/// in the same cycle, in table order, so the kernel
/// can audit each refusal once instead of a denied
/// service silently blocking recovery of the rest.
pub const MAX_SKIPPED_DIAGNOSES: usize = MAX_WORKLOADS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CycleDiagnosis {
    pub primary: Diagnosis,
    pub skipped: [Option<Diagnosis>; MAX_SKIPPED_DIAGNOSES],
    pub skipped_count: usize,
}

impl CycleDiagnosis {
    const fn new(primary: Diagnosis) -> Self {
        Self {
            primary,
            skipped: [None; MAX_SKIPPED_DIAGNOSES],
            skipped_count: 0,
        }
    }
    fn skip(&mut self, diagnosis: Diagnosis) {
        if self.skipped_count < MAX_SKIPPED_DIAGNOSES {
            self.skipped[self.skipped_count] = Some(diagnosis);
            self.skipped_count += 1;
        }
    }
}

/// Diagnose one agent cycle. Priority: (1) desired-
/// running services that are Failed, or Stopped after
/// a failure -- restart candidates, policy-gated by
/// budget/cooldown/dependency and `evaluate_policy`;
/// (2) started services the operator stopped --
/// diagnosed, restart denied by operator intent;
/// (3) a degraded service (backoff/stopping) -- the
/// supervisor already owns recovery, agent waits;
/// (4) healthy. Validation-only and never-started
/// services are never diagnosed operationally.
///
/// FIX-AGT-01: every candidate is evaluated. The
/// primary is the first candidate policy *allows*
/// (at most one restart per cycle; the next allowed
/// candidate is primary next cycle, and a repeatedly
/// failing service exhausts its budget/cooldown and
/// stops blocking the table). Denied candidates and
/// operator-stopped services are returned as
/// `skipped` for audit; only when nothing is allowed
/// does the first denied diagnosis become primary.
// #[inline(never)]: keep diagnosis/evidence frames
// out of the kernel dispatcher/boot call chain
// (32 KiB bootstrap-stack headroom gate).
#[inline(never)]
pub fn diagnose_cycle(
    observations: &[ServiceObservation],
    policy: &Policy,
    agent_restarts: &[u64],
    last_agent_restart_tick: &[u64],
    now: u64,
) -> CycleDiagnosis {
    let operational = |obs: &ServiceObservation| !obs.validation_only && obs.generation > 0;
    let mut allowed: Option<Diagnosis> = None;
    let mut denied = CycleDiagnosis::new(Diagnosis::healthy());
    // (1) Restart candidates: evaluate all, skip denied.
    for obs in observations.iter().filter(|obs| operational(obs)) {
        let candidate = obs.desired_running
            && (obs.state == WorkloadState::Failed
                || (obs.state == WorkloadState::Stopped && obs.failure));
        if !candidate {
            continue;
        }
        let restarts = agent_restarts.get(obs.id as usize).copied().unwrap_or(0);
        let last = last_agent_restart_tick
            .get(obs.id as usize)
            .copied()
            .unwrap_or(0);
        let dependency_down = observations.iter().any(|dep| {
            obs.depends_on & (1u64 << dep.id) != 0 && dep.state != WorkloadState::Running
        });
        let action = if restarts >= AGENT_MAX_RESTARTS_PER_SERVICE {
            denial(policy, DenialReason::AgentBudget)
        } else if last != 0 && now.saturating_sub(last) < AGENT_RESTART_COOLDOWN_TICKS {
            denial(policy, DenialReason::Cooldown)
        } else if dependency_down {
            denial(policy, DenialReason::DependencyDown)
        } else {
            match evaluate_policy(
                policy,
                AGENT_POLICY_EPOCH,
                AGENT_POLICY_NONCE,
                Capability::ServiceControl,
            ) {
                PolicyDecision::Allow => AgentAction::Restart,
                PolicyDecision::Deny(provenance) => AgentAction::Denied(provenance),
            }
        };
        let diagnosis = Diagnosis {
            service_id: obs.id,
            name: obs.name,
            state: obs.state,
            cause: obs.last_failure,
            health: obs.state.health(),
            generation: obs.generation,
            action,
        };
        if action == AgentAction::Restart {
            if allowed.is_none() {
                allowed = Some(diagnosis);
            }
            // A second allowed candidate is not skipped:
            // it stays a candidate and is primary next
            // cycle, after this cycle's one restart.
        } else {
            denied.skip(diagnosis);
        }
    }
    // (2) Operator-stopped: diagnose, never override.
    let mut operator_stopped = CycleDiagnosis::new(Diagnosis::healthy());
    for obs in observations.iter().filter(|obs| operational(obs)) {
        if !obs.desired_running && obs.state == WorkloadState::Stopped {
            operator_stopped.skip(Diagnosis {
                service_id: obs.id,
                name: obs.name,
                state: obs.state,
                cause: obs.last_failure,
                health: HealthState::Stopped,
                generation: obs.generation,
                action: denial(policy, DenialReason::OperatorIntent),
            });
        }
    }
    if let Some(primary) = allowed {
        let mut cycle = CycleDiagnosis::new(primary);
        for skipped in denied.skipped[..denied.skipped_count].iter().flatten() {
            cycle.skip(*skipped);
        }
        for skipped in operator_stopped.skipped[..operator_stopped.skipped_count]
            .iter()
            .flatten()
        {
            cycle.skip(*skipped);
        }
        return cycle;
    }
    if denied.skipped_count > 0 {
        let mut cycle = CycleDiagnosis::new(denied.skipped[0].unwrap());
        for skipped in denied.skipped[1..denied.skipped_count].iter().flatten() {
            cycle.skip(*skipped);
        }
        for skipped in operator_stopped.skipped[..operator_stopped.skipped_count]
            .iter()
            .flatten()
        {
            cycle.skip(*skipped);
        }
        return cycle;
    }
    if operator_stopped.skipped_count > 0 {
        let mut cycle = CycleDiagnosis::new(operator_stopped.skipped[0].unwrap());
        for skipped in operator_stopped.skipped[1..operator_stopped.skipped_count]
            .iter()
            .flatten()
        {
            cycle.skip(*skipped);
        }
        return cycle;
    }
    // (3) Degraded but supervisor-owned recovery.
    for obs in observations.iter().filter(|obs| operational(obs)) {
        if matches!(obs.state, WorkloadState::Backoff | WorkloadState::Stopping) {
            return CycleDiagnosis::new(Diagnosis {
                service_id: obs.id,
                name: obs.name,
                state: obs.state,
                cause: obs.last_failure,
                health: HealthState::Degraded,
                generation: obs.generation,
                action: AgentAction::None,
            });
        }
    }
    CycleDiagnosis::new(Diagnosis::healthy())
}

/// Primary diagnosis of one cycle; see
/// `diagnose_cycle` for the skipped denials.
#[inline(never)]
pub fn diagnose(
    observations: &[ServiceObservation],
    policy: &Policy,
    agent_restarts: &[u64],
    last_agent_restart_tick: &[u64],
    now: u64,
) -> Diagnosis {
    diagnose_cycle(
        observations,
        policy,
        agent_restarts,
        last_agent_restart_tick,
        now,
    )
    .primary
}

/// FIX-AGT-03 (ADR-125): bounded health-confirmation
/// window for an agent restart. The start ack (net/
/// kill) or first heartbeat (ok) normally lands within
/// a few ticks of spawn; 512 ticks is the same bound
/// as the restart cooldown and far above observed ack
/// latency, while still failing closed promptly.
pub const AGENT_CONFIRM_TIMEOUT_TICKS: u64 = 512;

/// A spawned agent restart awaiting health
/// confirmation. Pure state machine, host-tested; the
/// kernel owns the ack/heartbeat hooks and the audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingConfirmation {
    pub task_id: u64,
    pub service_id: u64,
    pub pid: u64,
    /// Generation of the diagnosed (failed) incarnation.
    pub generation: u64,
    pub previous_state: WorkloadState,
    pub cause: &'static str,
    /// Tick the restart was queued (diagnosis tick).
    pub queued_tick: u64,
    /// Tick the spawn committed; the window runs
    /// from here, not from queueing.
    pub started_tick: u64,
    pub deadline_tick: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmationOutcome {
    /// Ack/heartbeat from the spawned pid in window.
    Confirmed,
    /// Window elapsed with no confirmation.
    TimedOut,
    /// The spawned incarnation exited/was stopped
    /// before confirming.
    Failed,
}

impl PendingConfirmation {
    pub fn new(
        task_id: u64,
        diagnosis: &Diagnosis,
        pid: u64,
        queued_tick: u64,
        started_tick: u64,
    ) -> Self {
        Self {
            task_id,
            service_id: diagnosis.service_id,
            pid,
            generation: diagnosis.generation,
            previous_state: diagnosis.state,
            cause: diagnosis.cause,
            queued_tick,
            started_tick,
            deadline_tick: started_tick.saturating_add(AGENT_CONFIRM_TIMEOUT_TICKS),
        }
    }
    pub const fn expired(&self, now: u64) -> bool {
        now >= self.deadline_tick
    }
    /// A confirmation signal from `pid` at `now`:
    /// `Some(Confirmed)` only for the spawned pid
    /// inside the window; a late signal is
    /// `Some(TimedOut)` (the task already failed
    /// closed), a foreign pid is `None` (not ours).
    pub const fn confirm(&self, pid: u64, now: u64) -> Option<ConfirmationOutcome> {
        if pid != self.pid {
            None
        } else if self.expired(now) {
            Some(ConfirmationOutcome::TimedOut)
        } else {
            Some(ConfirmationOutcome::Confirmed)
        }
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
            console_health: HealthState::Healthy,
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
    fn unavailable_serial_has_no_console_authority() {
        for state in [HealthState::Absent, HealthState::Failed] {
            let mut data = facts();
            data.console_health = state;
            let inventory = native_inventory(&data);
            assert_eq!(inventory.validate(), Ok(()));
            let console = inventory.devices[3].unwrap();
            assert_eq!(console.health, state);
            assert_eq!(console.detail, 0);
            assert_eq!(console.capabilities, CapabilitySet::EMPTY);
            assert!(!line(&inventory).contains("com1:healthy"));
        }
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
                task_id: 1,
                service_id: 4,
                generation: 3,
                pid: 0,
                previous_state: WorkloadState::Failed,
                final_state: WorkloadState::Failed,
                cause: "killed",
                decision: "denied",
                denial_reason: Some(DenialReason::StaleEpoch),
                started_tick: 100,
                completed_tick: 100,
                policy_epoch: 7,
                policy_hash: [9u8; 32],
                accepted: 0,
                rejected: 1,
                dropped: 0,
                errors: 0,
                manifest_hash: [0u8; 32],
            }
            .sealed(),
        };
        assert_eq!(result.state.as_str(), "denied");
        assert_eq!(result.evidence.rejected, 1);
        assert_ne!(result.evidence.manifest_hash, [0u8; 32]);
    }
    fn obs(
        id: u64,
        name: &'static str,
        state: WorkloadState,
        desired: bool,
        failure: bool,
    ) -> ServiceObservation {
        ServiceObservation {
            id,
            name,
            state,
            desired_running: desired,
            validation_only: false,
            generation: 1,
            restarts: 0,
            last_failure: if failure { "killed" } else { "operator-stop" },
            failure,
            depends_on: 0,
        }
    }

    #[test]
    fn agent_restarts_failed_desired_service_within_policy() {
        let policy = agent_policy();
        let services = [
            obs(2, "ok", WorkloadState::Running, true, false),
            obs(4, "net", WorkloadState::Failed, true, true),
        ];
        let diagnosis = diagnose(&services, &policy, &[0; 8], &[0; 8], 10_000);
        assert_eq!(diagnosis.service_id, 4);
        assert_eq!(diagnosis.action, AgentAction::Restart);
        assert_eq!(diagnosis.health, HealthState::Failed);
        // Power stays denied even though restart is allowed.
        match evaluate_policy(
            &policy,
            AGENT_POLICY_EPOCH,
            AGENT_POLICY_NONCE,
            Capability::Power,
        ) {
            PolicyDecision::Deny(denial) => {
                assert_eq!(denial.reason, DenialReason::RuleDeny)
            }
            other => panic!("expected power denial, got {other:?}"),
        }
    }

    #[test]
    fn agent_never_overrides_operator_stop() {
        let policy = agent_policy();
        let services = [obs(4, "net", WorkloadState::Stopped, false, false)];
        let diagnosis = diagnose(&services, &policy, &[0; 8], &[0; 8], 10_000);
        assert_eq!(diagnosis.service_id, 4);
        match diagnosis.action {
            AgentAction::Denied(denial) => {
                assert_eq!(denial.reason, DenialReason::OperatorIntent);
                assert_eq!(denial.policy_epoch, AGENT_POLICY_EPOCH);
                assert_eq!(denial.policy_hash, policy.hash);
            }
            other => panic!("expected operator-intent denial, got {other:?}"),
        }
    }

    #[test]
    fn agent_budget_cooldown_and_dependency_bound_restarts() {
        let policy = agent_policy();
        let services = [obs(4, "net", WorkloadState::Failed, true, true)];
        let mut restarts = [0u64; 8];
        restarts[4] = AGENT_MAX_RESTARTS_PER_SERVICE;
        match diagnose(&services, &policy, &restarts, &[0; 8], 10_000).action {
            AgentAction::Denied(denial) => {
                assert_eq!(denial.reason, DenialReason::AgentBudget)
            }
            other => panic!("expected budget denial, got {other:?}"),
        }
        let mut last = [0u64; 8];
        last[4] = 9_900;
        match diagnose(&services, &policy, &[0; 8], &last, 10_000).action {
            AgentAction::Denied(denial) => {
                assert_eq!(denial.reason, DenialReason::Cooldown)
            }
            other => panic!("expected cooldown denial, got {other:?}"),
        }
        let mut dependent = obs(5, "kill", WorkloadState::Failed, true, true);
        dependent.depends_on = 1 << 4;
        let services = [
            obs(4, "net", WorkloadState::Stopped, false, false),
            dependent,
        ];
        let diagnosis = diagnose(&services, &policy, &[0; 8], &[0; 8], 10_000);
        assert_eq!(diagnosis.service_id, 5);
        match diagnosis.action {
            AgentAction::Denied(denial) => {
                assert_eq!(denial.reason, DenialReason::DependencyDown)
            }
            other => panic!("expected dependency denial, got {other:?}"),
        }
    }

    #[test]
    fn agent_healthy_and_degraded_and_validation_only() {
        let policy = agent_policy();
        let healthy = [obs(2, "ok", WorkloadState::Running, true, false)];
        assert_eq!(
            diagnose(&healthy, &policy, &[0; 8], &[0; 8], 10_000),
            Diagnosis::healthy()
        );
        let degraded = [obs(4, "net", WorkloadState::Backoff, true, true)];
        let diagnosis = diagnose(&degraded, &policy, &[0; 8], &[0; 8], 10_000);
        assert_eq!(diagnosis.health, HealthState::Degraded);
        assert_eq!(diagnosis.action, AgentAction::None);
        let mut validation = obs(1, "fault", WorkloadState::Failed, true, true);
        validation.validation_only = true;
        assert_eq!(
            diagnose(&[validation], &policy, &[0; 8], &[0; 8], 10_000),
            Diagnosis::healthy()
        );
    }

    #[test]
    fn agent_skips_budget_exhausted_service() {
        // FIX-AGT-01 regression (external review): ok is
        // Failed with its agent budget exhausted, net is
        // Failed and recoverable. The denied service
        // must not block net's recovery, and its denial
        // is reported as skipped for audit.
        let policy = agent_policy();
        let services = [
            obs(2, "ok", WorkloadState::Failed, true, true),
            obs(4, "net", WorkloadState::Failed, true, true),
        ];
        let mut restarts = [0u64; 8];
        restarts[2] = AGENT_MAX_RESTARTS_PER_SERVICE;
        for now in [10_000, 20_000, 30_000] {
            let cycle = diagnose_cycle(&services, &policy, &restarts, &[0; 8], now);
            assert_eq!(cycle.primary.service_id, 4);
            assert_eq!(cycle.primary.action, AgentAction::Restart);
            assert_eq!(cycle.skipped_count, 1);
            let skipped = cycle.skipped[0].unwrap();
            assert_eq!(skipped.service_id, 2);
            match skipped.action {
                AgentAction::Denied(denial) => {
                    assert_eq!(denial.reason, DenialReason::AgentBudget)
                }
                other => panic!("expected budget denial, got {other:?}"),
            }
        }
    }

    #[test]
    fn agent_skips_service_in_cooldown() {
        let policy = agent_policy();
        let services = [
            obs(2, "ok", WorkloadState::Failed, true, true),
            obs(4, "net", WorkloadState::Failed, true, true),
        ];
        let mut last = [0u64; 8];
        last[2] = 9_900;
        let cycle = diagnose_cycle(&services, &policy, &[0; 8], &last, 10_000);
        assert_eq!(cycle.primary.service_id, 4);
        assert_eq!(cycle.primary.action, AgentAction::Restart);
        assert_eq!(cycle.skipped_count, 1);
        match cycle.skipped[0].unwrap().action {
            AgentAction::Denied(denial) => {
                assert_eq!(denial.reason, DenialReason::Cooldown)
            }
            other => panic!("expected cooldown denial, got {other:?}"),
        }
    }

    #[test]
    fn agent_recovers_independent_failed_service() {
        // An operator-stopped service and a dependency-
        // blocked service are skipped, not blocking.
        let policy = agent_policy();
        let mut dependent = obs(5, "kill", WorkloadState::Failed, true, true);
        dependent.depends_on = 1 << 4;
        let services = [
            obs(2, "ok", WorkloadState::Failed, true, true),
            obs(4, "net", WorkloadState::Stopped, false, false),
            dependent,
        ];
        let cycle = diagnose_cycle(&services, &policy, &[0; 8], &[0; 8], 10_000);
        assert_eq!(cycle.primary.service_id, 2);
        assert_eq!(cycle.primary.action, AgentAction::Restart);
        assert_eq!(cycle.skipped_count, 2);
        let reasons: [DenialReason; 2] =
            core::array::from_fn(|index| match cycle.skipped[index].unwrap().action {
                AgentAction::Denied(denial) => denial.reason,
                other => panic!("expected denial, got {other:?}"),
            });
        assert_eq!(
            reasons,
            [DenialReason::DependencyDown, DenialReason::OperatorIntent]
        );
        // Nothing allowed: first denied is primary, the
        // rest are still reported skipped.
        let mut restarts = [0u64; 8];
        restarts[2] = AGENT_MAX_RESTARTS_PER_SERVICE;
        let cycle = diagnose_cycle(&services, &policy, &restarts, &[0; 8], 10_000);
        assert_eq!(cycle.primary.service_id, 2);
        assert_eq!(cycle.skipped_count, 2);
    }

    #[test]
    fn agent_multiple_failures_one_restart_per_cycle() {
        // Two allowed candidates: first is primary, the
        // second is neither restarted nor denied this
        // cycle; it is primary once the first recovers.
        let policy = agent_policy();
        let services = [
            obs(2, "ok", WorkloadState::Failed, true, true),
            obs(4, "net", WorkloadState::Failed, true, true),
        ];
        let cycle = diagnose_cycle(&services, &policy, &[0; 8], &[0; 8], 10_000);
        assert_eq!(cycle.primary.service_id, 2);
        assert_eq!(cycle.skipped_count, 0);
        let recovered = [
            obs(2, "ok", WorkloadState::Running, true, false),
            obs(4, "net", WorkloadState::Failed, true, true),
        ];
        let cycle = diagnose_cycle(&recovered, &policy, &[0; 8], &[0; 8], 10_128);
        assert_eq!(cycle.primary.service_id, 4);
        assert_eq!(cycle.primary.action, AgentAction::Restart);
    }

    #[test]
    fn diagnosis_key_tracks_cause_health_and_policy() {
        // FIX-AGT-02 regression: same service/state/
        // generation, changed cause -> different key.
        let policy = agent_policy();
        let killed = obs(4, "net", WorkloadState::Failed, true, true);
        let mut timed_out = killed;
        timed_out.last_failure = "timeout";
        let first = diagnose(&[killed], &policy, &[0; 8], &[0; 8], 10_000);
        let second = diagnose(&[timed_out], &policy, &[0; 8], &[0; 8], 10_000);
        assert_ne!(first.key(), second.key());
        assert_eq!(first.key().cause, "killed");
        assert_eq!(second.key().cause, "timeout");
        // Health and generation are key fields too.
        let mut changed = first;
        changed.health = HealthState::Degraded;
        assert_ne!(first.key(), changed.key());
        changed = first;
        changed.generation += 1;
        assert_ne!(first.key(), changed.key());
        // A denial under a different policy epoch/hash
        // is a new diagnosis, not a duplicate.
        let mut restarts = [0u64; 8];
        restarts[4] = AGENT_MAX_RESTARTS_PER_SERVICE;
        let denied = diagnose(&[killed], &policy, &restarts, &[0; 8], 10_000);
        let mut newer = policy;
        newer.epoch += 1;
        let denied_newer = diagnose(&[killed], &newer, &restarts, &[0; 8], 10_000);
        assert_ne!(denied.key(), denied_newer.key());
        // Identical diagnosis dedups exactly.
        assert_eq!(
            first.key(),
            diagnose(&[killed], &policy, &[0; 8], &[0; 8], 20_000).key()
        );
    }

    #[test]
    fn confirmation_only_after_ack_inside_window() {
        // FIX-AGT-03: spawn alone never completes; the
        // spawned pid's ack/heartbeat inside the window
        // confirms, a foreign pid does not, and a late
        // signal finds the task already timed out.
        let policy = agent_policy();
        let diagnosis = diagnose(
            &[obs(4, "net", WorkloadState::Failed, true, true)],
            &policy,
            &[0; 8],
            &[0; 8],
            10_000,
        );
        let pending = PendingConfirmation::new(7, &diagnosis, 42, 9_900, 10_000);
        assert_eq!(pending.service_id, 4);
        assert_eq!(pending.deadline_tick, 10_000 + AGENT_CONFIRM_TIMEOUT_TICKS);
        assert!(!pending.expired(10_100));
        assert_eq!(pending.confirm(41, 10_100), None);
        assert_eq!(
            pending.confirm(42, 10_100),
            Some(ConfirmationOutcome::Confirmed)
        );
        assert!(pending.expired(pending.deadline_tick));
        assert_eq!(
            pending.confirm(42, pending.deadline_tick),
            Some(ConfirmationOutcome::TimedOut)
        );
        assert_eq!(
            TaskState::AwaitingConfirmation.as_str(),
            "awaiting-confirmation"
        );
        assert_eq!(TaskState::TimedOut.as_str(), "timed-out");
    }

    #[test]
    fn evidence_manifest_hash_covers_real_contents() {
        // FIX-AGT-04: identical operations seal
        // identically; any real difference (service,
        // cause, ticks, outcome, counters) changes the
        // hash, and no hash equals a constant-string
        // hash of the outcome class.
        let base = EvidenceManifest {
            run_id: 9,
            task_id: 3,
            service_id: 4,
            generation: 2,
            pid: 42,
            previous_state: WorkloadState::Failed,
            final_state: WorkloadState::Running,
            cause: "killed",
            decision: "restart-confirmed",
            denial_reason: None,
            started_tick: 10_000,
            completed_tick: 10_050,
            policy_epoch: AGENT_POLICY_EPOCH,
            policy_hash: agent_policy().hash,
            accepted: 1,
            rejected: 0,
            dropped: 0,
            errors: 0,
            manifest_hash: [0u8; 32],
        };
        let sealed = base.sealed();
        assert_eq!(sealed.manifest_hash, base.sealed().manifest_hash);
        assert_ne!(sealed.manifest_hash, content_hash(b"zyros-agent-restarted"));
        assert_ne!(sealed.manifest_hash, content_hash(b"zyros-agent-denied"));
        let mut other = base;
        other.service_id = 2;
        assert_ne!(sealed.manifest_hash, other.sealed().manifest_hash);
        other = base;
        other.cause = "timeout";
        assert_ne!(sealed.manifest_hash, other.sealed().manifest_hash);
        other = base;
        other.completed_tick += 1;
        assert_ne!(sealed.manifest_hash, other.sealed().manifest_hash);
        other = base;
        other.decision = "restart-timed-out";
        other.final_state = WorkloadState::Failed;
        assert_ne!(sealed.manifest_hash, other.sealed().manifest_hash);
        other = base;
        other.errors = 1;
        assert_ne!(sealed.manifest_hash, other.sealed().manifest_hash);
        other = base;
        other.pid = 43;
        assert_ne!(sealed.manifest_hash, other.sealed().manifest_hash);
    }
}
