// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-05/SVC-01 service supervision model and static service table (ARCH-01 split of `process.rs`; behavior unchanged).
//!
//! Declared from `src/process.rs` with `#[path]` and
//! re-exported at the process root, so the standalone
//! `MODEL=src/process.rs` host steps and every caller
//! path (`crate::process::...`) are unchanged.
use super::*;

/// NV-05 service supervision (ADR-090). Init is the supervisor:
/// it drives spawn/wait/sleep(backoff) from its script, while
/// this pure model owns the static service table and decides
/// legality and exact accounting, so policy, restart budget
/// and backoff are host-testable and enforced by the guest
/// before any frame claim. Health is exit watch (wait status)
/// for `faultsvc`/`oncesvc` and heartbeat IPC plus exit watch
/// for `oksvc`. A failure is a kill or a non-zero exit status.
/// Exceeding the restart budget on failure marks the service
/// `failed` (classed record, node stays up); exhausting it on
/// a clean exit, or policy `never`, marks it `stopped`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartPolicy {
    Never,
    OnFailure,
    // Retained policy: no current table entry uses it
    // (SVC-01 made oksvc on-failure), but the supervisor
    // model keeps the restart-always semantics for
    // future services and host tests.
    #[allow(dead_code)]
    Always,
}

impl RestartPolicy {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::OnFailure => "on-failure",
            Self::Always => "always",
        }
    }

    /// Whether a termination of this class may restart at all
    /// (budget and backoff are checked separately).
    pub const fn allows(self, failure: bool) -> bool {
        match self {
            Self::Never => false,
            Self::OnFailure => failure,
            Self::Always => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Idle,
    Running,
    Backoff,
    Stopped,
    Failed,
    /// AD-08: operator stop/restart requested; the
    /// service is still running and the termination
    /// decision is already recorded in `desired_running`.
    Stopping,
}

impl ServiceState {
    #[allow(dead_code)]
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

    pub const fn code(self) -> u64 {
        match self {
            Self::Idle => 0,
            Self::Running => 1,
            Self::Backoff => 2,
            Self::Stopped => 3,
            Self::Failed => 4,
            Self::Stopping => 5,
        }
    }
}

/// AD-08 (ADR-106): why a service run ended, recorded
/// exactly and reported in `[RT-SVC-EXIT]`. The class
/// decides nothing by itself -- restart policy, budget
/// and operator intent decide the action -- but every
/// termination is named, so a clean operator stop is
/// never confused with a failure and a missing
/// heartbeat is never confused with a clean exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureClass {
    None,
    CleanExit,
    NonZeroExit,
    Killed,
    HeartbeatMissing,
    OperatorStop,
    OperatorRestart,
}

impl FailureClass {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::CleanExit => "clean-exit",
            Self::NonZeroExit => "nonzero-exit",
            Self::Killed => "killed",
            Self::HeartbeatMissing => "heartbeat-missing",
            Self::OperatorStop => "operator-stop",
            Self::OperatorRestart => "operator-restart",
        }
    }

    /// Whether this class counts as a failure for restart
    /// policy. Operator intent never does.
    pub const fn is_failure(self) -> bool {
        matches!(
            self,
            Self::NonZeroExit | Self::Killed | Self::HeartbeatMissing
        )
    }
}

/// AD-08: one operator lifecycle operation, as carried
/// by `svc_control` and the `svc ... net` commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceControlOp {
    Start,
    Stop,
    Restart,
}

impl ServiceControlOp {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }

    pub const fn from_code(code: u64) -> Option<Self> {
        match code {
            SVC_CONTROL_START => Some(Self::Start),
            SVC_CONTROL_STOP => Some(Self::Stop),
            SVC_CONTROL_RESTART => Some(Self::Restart),
            _ => None,
        }
    }
}

/// One static service-table entry: name, image, grants the
/// spawn must carry, restart policy, restart budget, backoff
/// in ticks between a termination and the next start, and the
/// health channel (`heartbeat` services must send one
/// heartbeat message per run before exiting).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceDef {
    pub id: u64,
    pub name: &'static str,
    /// REL-02 (ADR-127): short operator name, the single
    /// registry source for status/device/agent lines.
    pub short_name: &'static str,
    /// REL-02: start-ack tag sent to init (0 = none;
    /// heartbeat services confirm by heartbeat instead).
    pub ack_tag: u8,
    pub image: u64,
    pub grants: u64,
    pub policy: RestartPolicy,
    pub max_restarts: u64,
    pub backoff_ticks: u64,
    pub heartbeat: bool,
    /// PERF-02 (ADR-100): validation-only services
    /// (faultsvc/oksvc/oncesvc) exist to prove supervision
    /// semantics in the demo; operational boots never
    /// start them and they never block a later service's
    /// first start.
    pub validation_only: bool,
    /// PERF-11 (ADR-105): per-service frame quota. A
    /// supervised spawn whose exact frame claim exceeds
    /// this is refused `-ENOMEM` (class `quota`) before
    /// any frame is claimed, tighter than the global
    /// `PROCESS_FRAME_QUOTA` where the service is small.
    pub frame_quota: u64,
    /// PERF-11 (ADR-105): per-service IPC quota: the most
    /// messages this service may hold queued across all
    /// channels at once. Sends beyond it are `-EAGAIN`
    /// (class `quota`), counted separately from a full
    /// channel queue.
    pub ipc_quota: u64,
    /// AD-08 (ADR-106): dependency mask over service ids
    /// (bit `id` set = depends on that service). A start
    /// is refused `dependency` unless every dependency
    /// is Running; an operator stop is refused while a
    /// dependent is Running/Stopping, so services stop
    /// in reverse dependency order. Table order remains
    /// the first-start order.
    pub depends_on: u64,
    /// AD-08: heartbeat deadline in ticks for heartbeat
    /// services (0 = the caller's progress window). A
    /// running heartbeat service silent for this long is
    /// stalled, however busy the rest of the node is.
    pub heartbeat_window_ticks: u64,
    /// RES-01 (ADR-110): CPU budget in ticks per
    /// `quotas::CPU_WINDOW_TICKS` window. Exhaustion
    /// throttles dispatch until the window resets; it
    /// never kills the service. Init and the console
    /// service are not in this table and are critical
    /// (exempt) by `ServiceKey::is_critical`.
    pub cpu_budget_ticks: u64,
    /// SVC-01 (ADR-111): cap for the exponential restart
    /// backoff. The effective backoff before restart
    /// `n + 1` is `min(backoff_ticks << n,
    /// max_backoff_ticks)` where `n` is the restart
    /// count at termination, so a repeatedly failing
    /// service backs off geometrically to this bound
    /// instead of restarting at a fixed rate forever.
    pub max_backoff_ticks: u64,
    /// SVC-01 (ADR-111): graceful-stop deadline in
    /// ticks. An operator stop/restart arms it; a
    /// service still `Stopping` when it expires is
    /// escalated to a kill by the dispatcher
    /// (`[RT-SVC-STOP-TIMEOUT]`), so no service can
    /// wedge shutdown by ignoring its clean stop.
    pub stop_timeout_ticks: u64,
}

/// SVC-01 (ADR-111): oksvc heartbeat period in ticks.
/// The userspace program sends one heartbeat, sleeps
/// this long, and repeats; the table heartbeat window
/// is four periods, so one late or coalesced beat
/// never trips the stall deadline, and a demo/serial
/// boot shorter than one period sees exactly the boot
/// heartbeat.
pub const HEARTBEAT_PERIOD_TICKS: u64 = 1024;

/// SVC-01: effective restart backoff for a termination
/// whose restart count is `restarts`: exponential in
/// the restart count, capped at `max_backoff_ticks`.
/// The shift is clamped before shifting, so a large
/// restart count saturates at the cap instead of
/// overflowing.
pub const fn effective_backoff_ticks(def: &ServiceDef, restarts: u64) -> u64 {
    if def.backoff_ticks == 0 || def.max_backoff_ticks == 0 {
        return 0;
    }
    let shift = if restarts > 16 { 16 } else { restarts };
    let scaled = def.backoff_ticks << shift;
    if scaled > def.max_backoff_ticks {
        def.max_backoff_ticks
    } else {
        scaled
    }
}

/// The static service table, in start order. First starts must
/// follow this order; restarts of an earlier service do not
/// block a later service's first start once it has started.
/// `faultsvc` is the fault-injection demo: the fault image
/// dies with status 270 every run, is restarted twice after a
/// exponential backoff (4, then 8 ticks), then marked
/// failed. `oksvc` is the production heartbeat service
/// (SVC-01): it beats every `HEARTBEAT_PERIOD_TICKS`
/// and stays running until stopped, in every scenario.
/// `oncesvc` proves `never`: one run, no restart.
/// `netsvc` (NW-03) is the supervised ring-3 net service:
/// on-failure, one restart, 2-tick backoff, holding the
/// single `GRANT_NET` frame-pipe grant plus the channel-3
/// request receiver and channel-1 reply sender. It starts
/// in the supervised phase and stays running for operator
/// `net status`/`ping`; `kill net` terminates it, the
/// supervisor restarts it with a clean ARP cache, and the
/// shutdown path stops it cleanly over IPC. `killsvc`
/// (NV-08) is the operator-kill demo service: the waiter
/// image under supervision (on-failure, one restart,
/// 2-tick backoff), so `kill` terminates it, the supervisor
/// restarts it, and a second kill exhausts the budget.
pub const SERVICE_TABLE: [ServiceDef; 5] = [
    ServiceDef {
        id: 1,
        name: "faultsvc",
        short_name: "fault",
        ack_tag: 0,
        image: IMAGE_FAULT,
        grants: 0,
        policy: RestartPolicy::OnFailure,
        max_restarts: 2,
        backoff_ticks: 4,
        heartbeat: false,
        validation_only: true,
        frame_quota: 10,
        ipc_quota: 0,
        depends_on: 0,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 32,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 2,
        name: "oksvc",
        short_name: "ok",
        ack_tag: 0,
        image: IMAGE_SVC_OK,
        grants: grant_send(CHAN_CONSOLE_IN),
        // SVC-01 (ADR-111): oksvc is the production
        // heartbeat service, not a validation fixture:
        // it starts in every scenario, beats once per
        // HEARTBEAT_PERIOD_TICKS, and restarts on
        // failure (a clean exit is itself a failure
        // for a heartbeat service that must not exit).
        policy: RestartPolicy::OnFailure,
        max_restarts: 3,
        backoff_ticks: 2,
        heartbeat: true,
        validation_only: false,
        frame_quota: 16,
        ipc_quota: 1,
        depends_on: 0,
        heartbeat_window_ticks: 4 * HEARTBEAT_PERIOD_TICKS,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 16,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 3,
        name: "oncesvc",
        short_name: "once",
        ack_tag: 0,
        image: IMAGE_EXIT7,
        grants: 0,
        policy: RestartPolicy::Never,
        max_restarts: 0,
        backoff_ticks: 0,
        heartbeat: false,
        validation_only: true,
        frame_quota: 10,
        ipc_quota: 0,
        depends_on: 0,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 0,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 4,
        name: "netsvc",
        short_name: "net",
        ack_tag: 0xd0,
        image: IMAGE_NET,
        grants: grant_send(CHAN_CONSOLE_IN) | grant_recv(CHAN_PONG) | GRANT_NET,
        policy: RestartPolicy::OnFailure,
        max_restarts: 1,
        backoff_ticks: 2,
        heartbeat: false,
        validation_only: false,
        // NET-01: Rust ELF image (multi-page), like oksvc.
        // NET-02 TCP grew it to 8 segment pages
        // (claim 17); NET-03 DHCP/DNS grew it to 11
        // segment pages: claim 20 frames.
        frame_quota: 20,
        ipc_quota: 4,
        depends_on: 0,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 192,
        max_backoff_ticks: 16,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 5,
        name: "killsvc",
        short_name: "kill",
        ack_tag: 0xc0,
        image: IMAGE_WAITER,
        grants: grant_send(CHAN_CONSOLE_IN) | grant_recv(CHAN_PING),
        policy: RestartPolicy::OnFailure,
        max_restarts: 1,
        backoff_ticks: 2,
        heartbeat: false,
        validation_only: false,
        frame_quota: 10,
        ipc_quota: 2,
        // Operator-phase services run with the net
        // service up: killsvc depends on netsvc (id 4).
        depends_on: 1 << 4,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 16,
        stop_timeout_ticks: 64,
    },
];

/// Why a supervised start was refused. Each class maps to one
/// errno at the guest boundary and one `[RT-SVC-REJECT]`
/// record; refused starts claim no frames and change nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceError {
    /// Unknown service id, or image/grants differ from table.
    NoEnt,
    /// A lower-order service has never started.
    Order,
    /// Service is already running.
    Busy,
    /// Backoff has not elapsed yet.
    Backoff,
    /// Policy `never` (or clean stop) forbids another start.
    Policy,
    /// Restart budget exhausted on failure (`failed` state).
    Budget,
    /// PERF-11 (ADR-105): frame claim above the service's
    /// per-service frame quota.
    Quota,
    /// AD-08: a dependency is not running, or a
    /// dependent is still running on operator stop.
    Dependency,
    /// AD-08: operator stop/restart of a service that
    /// is not running.
    NotRunning,
}

impl ServiceError {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoEnt => "noent",
            Self::Order => "start-order",
            Self::Busy => "busy",
            Self::Backoff => "backoff",
            Self::Policy => "policy-never",
            Self::Budget => "budget-exhausted",
            Self::Quota => "quota",
            Self::Dependency => "dependency",
            Self::NotRunning => "not-running",
        }
    }
}

/// What a termination decided: restart after backoff, clean
/// stop, or failed (budget exhausted on failure).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    Restart,
    Stopped,
    Failed,
}

impl ServiceAction {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ServiceRuntime {
    state: ServiceState,
    pid: u64,
    starts: u64,
    restarts: u64,
    heartbeats: u64,
    last_status: u64,
    ready_tick: u64,
    started_tick: u64,
    /// PERF-04 (ADR-102): last tick this service made
    /// observable progress (start, heartbeat or
    /// termination). Only heartbeat services are
    /// stall-checked against it; see `Supervisor::stalled`.
    last_progress_tick: u64,
    /// AD-08: operator desired state. True after a
    /// manual start/restart, false after a manual stop;
    /// decides the termination action from `Stopping`.
    desired_running: bool,
    /// AD-08: heartbeat count when the current run
    /// started; a heartbeat service that exits without
    /// beating this run is `heartbeat-missing`.
    heartbeats_at_start: u64,
    /// AD-08: class of the most recent termination.
    last_failure: FailureClass,
    /// AD-08: operator control operations accepted.
    control_ops: u64,
    /// SVC-01: graceful-stop deadline tick while
    /// `Stopping` (0 = no stop in flight).
    stop_deadline_tick: u64,
    /// SVC-01: the stop deadline already escalated to
    /// a kill for this stop; escalation fires once.
    stop_escalated: bool,
    /// REC-01 (ADR-115): the progress watchdog found
    /// this heartbeat service stalled and a stall kill
    /// is in flight; the termination class is
    /// `heartbeat-missing`, never a plain kill.
    stall_pending: bool,
    /// REC-01: kernel-owned auto-restart is armed for
    /// this heartbeat service (failure termination in
    /// the operational scenario): the guest reaps the
    /// zombie and respawns after backoff without init,
    /// whose tracked pid then lags one incarnation
    /// (its wait accepts -ECHILD). Operator intent
    /// (start/stop/restart control) disarms it.
    auto_restart: bool,
    /// REC-01: zombie pid awaiting kernel reap after a
    /// heartbeat-service failure (0 = none). Set with
    /// `auto_restart`, and also when the budget is
    /// exhausted (`Failed`), so no zombie leaks.
    zombie_pid: u64,
}

impl ServiceRuntime {
    const fn new() -> Self {
        Self {
            state: ServiceState::Idle,
            pid: 0,
            starts: 0,
            restarts: 0,
            heartbeats: 0,
            last_status: 0,
            ready_tick: 0,
            started_tick: 0,
            last_progress_tick: 0,
            desired_running: false,
            heartbeats_at_start: 0,
            last_failure: FailureClass::None,
            control_ops: 0,
            stop_deadline_tick: 0,
            stop_escalated: false,
            stall_pending: false,
            auto_restart: false,
            zombie_pid: 0,
        }
    }
}

/// Supervisor accounting over `SERVICE_TABLE`. The guest calls
/// `check_start` before claiming frames, `commit_start` once
/// the child pid exists, `heartbeat` on a heartbeat message
/// from the running pid, and `terminate` on exit/kill.
pub struct Supervisor {
    /// Scenario class (ADR-100): validation starts every
    /// table service in order; operational refuses
    /// validation-only services outright.
    validation: bool,
    services: [ServiceRuntime; SERVICE_TABLE.len()],
    starts: u64,
    restarts: u64,
    rejects: u64,
    status_queries: u64,
}

impl Default for Supervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl Supervisor {
    pub const fn new() -> Self {
        Self::for_scenario(true)
    }

    pub const fn for_scenario(validation: bool) -> Self {
        Self {
            validation,
            services: [ServiceRuntime::new(); SERVICE_TABLE.len()],
            starts: 0,
            restarts: 0,
            rejects: 0,
            status_queries: 0,
        }
    }

    pub fn def(id: u64) -> Option<ServiceDef> {
        SERVICE_TABLE.iter().copied().find(|def| def.id == id)
    }

    fn slot(id: u64) -> Option<usize> {
        SERVICE_TABLE.iter().position(|def| def.id == id)
    }

    pub fn state(&self, id: u64) -> Option<ServiceState> {
        Self::slot(id).map(|slot| self.services[slot].state)
    }

    pub fn starts(&self) -> u64 {
        self.starts
    }

    pub fn restarts(&self) -> u64 {
        self.restarts
    }

    pub fn rejects(&self) -> u64 {
        self.rejects
    }

    pub fn status_queries(&self) -> u64 {
        self.status_queries
    }

    pub fn heartbeats(&self) -> u64 {
        self.services.iter().map(|svc| svc.heartbeats).sum()
    }

    pub fn failed(&self) -> u64 {
        self.services
            .iter()
            .filter(|svc| svc.state == ServiceState::Failed)
            .count() as u64
    }

    #[allow(dead_code)]
    pub fn stopped(&self) -> u64 {
        self.services
            .iter()
            .filter(|svc| svc.state == ServiceState::Stopped)
            .count() as u64
    }

    /// Validate a supervised spawn of `id` with the exact table
    /// image/grants at tick `now`, without mutating. Start
    /// order, policy, budget and backoff are all decided here.
    pub fn check_start(
        &self,
        id: u64,
        image: u64,
        grants: u64,
        now: u64,
    ) -> Result<ServiceDef, ServiceError> {
        let def = Self::def(id).ok_or(ServiceError::NoEnt)?;
        if image != def.image || grants != def.grants {
            return Err(ServiceError::NoEnt);
        }
        if def.validation_only && !self.validation {
            return Err(ServiceError::Policy);
        }
        let slot = Self::slot(id).ok_or(ServiceError::NoEnt)?;
        let runtime = self.services[slot];
        match runtime.state {
            ServiceState::Idle => {
                // First starts follow table order.
                // Operationally, validation-only services
                // stay Idle forever and never block netsvc
                // or killsvc (ADR-100).
                if SERVICE_TABLE[..slot]
                    .iter()
                    .zip(&self.services[..slot])
                    .any(|(def, svc)| {
                        svc.state == ServiceState::Idle && (self.validation || !def.validation_only)
                    })
                {
                    return Err(ServiceError::Order);
                }
            }
            ServiceState::Running => return Err(ServiceError::Busy),
            ServiceState::Backoff => {
                if now < runtime.ready_tick {
                    return Err(ServiceError::Backoff);
                }
            }
            ServiceState::Stopped => return Err(ServiceError::Policy),
            ServiceState::Failed => return Err(ServiceError::Budget),
            ServiceState::Stopping => return Err(ServiceError::Busy),
        }
        // AD-08 dependency order: every dependency must
        // be Running for a start (first or restart).
        for (dep_def, dep_svc) in SERVICE_TABLE.iter().zip(self.services.iter()) {
            if def.depends_on & (1u64 << dep_def.id) != 0 && dep_svc.state != ServiceState::Running
            {
                return Err(ServiceError::Dependency);
            }
        }
        Ok(def)
    }

    /// PERF-11 (ADR-105): frame-quota gate for a supervised
    /// spawn claiming exactly `frames` Buddy frames. The
    /// guest computes the exact claim (blob or ELF page
    /// plan) and asks here before claiming any frame; an
    /// over-quota claim is refused and claims nothing.
    pub fn check_frame_quota(&self, id: u64, frames: u64) -> Result<(), ServiceError> {
        let def = Self::def(id).ok_or(ServiceError::NoEnt)?;
        if frames > def.frame_quota || frames > PROCESS_FRAME_QUOTA {
            return Err(ServiceError::Quota);
        }
        Ok(())
    }

    /// Record a refused start (exact reject accounting).
    pub fn note_reject(&mut self) {
        self.rejects += 1;
    }

    /// Commit a start whose child pid now exists. Returns the
    /// restart count for this start (0 for the first start).
    pub fn commit_start(&mut self, id: u64, pid: u64, now: u64) -> Result<u64, ServiceError> {
        let slot = Self::slot(id).ok_or(ServiceError::NoEnt)?;
        let runtime = &mut self.services[slot];
        if !matches!(runtime.state, ServiceState::Idle | ServiceState::Backoff) {
            return Err(ServiceError::Busy);
        }
        if runtime.starts > 0 {
            runtime.restarts += 1;
            self.restarts += 1;
        }
        runtime.starts += 1;
        self.starts += 1;
        runtime.state = ServiceState::Running;
        runtime.pid = pid;
        runtime.started_tick = now;
        runtime.last_progress_tick = now;
        runtime.heartbeats_at_start = runtime.heartbeats;
        runtime.stop_deadline_tick = 0;
        runtime.stop_escalated = false;
        // REC-01: a committed start (init or kernel
        // auto-respawn) disarms stall/auto state and
        // records that the service is wanted running;
        // only operator stop clears that desire.
        runtime.stall_pending = false;
        runtime.auto_restart = false;
        runtime.zombie_pid = 0;
        runtime.desired_running = true;
        Ok(runtime.restarts)
    }

    /// Service id currently running as `pid`, if any.
    pub fn service_of_pid(&self, pid: u64) -> Option<u64> {
        SERVICE_TABLE
            .iter()
            .zip(self.services.iter())
            .find(|(_, svc)| {
                matches!(svc.state, ServiceState::Running | ServiceState::Stopping)
                    && svc.pid == pid
            })
            .map(|(def, _)| def.id)
    }

    /// RES-01 (ADR-110): current generation of a service
    /// (its start count; 0 before the first start, 1 for
    /// the first run, incremented by every restart).
    pub fn generation(&self, id: u64) -> u64 {
        Self::slot(id).map_or(0, |slot| self.services[slot].starts)
    }

    /// RES-01: stable (service, generation) identity of
    /// the service currently running as `pid`, if any.
    /// IPC and CPU accounting key on this, never the pid.
    pub fn service_key_of_pid(&self, pid: u64) -> Option<ServiceKey> {
        let id = self.service_of_pid(pid)?;
        Some(ServiceKey::new(id, self.generation(id)))
    }

    /// One heartbeat message from the running service pid.
    /// Returns (service id, heartbeat count for that service).
    pub fn heartbeat(&mut self, pid: u64, now: u64) -> Option<(u64, u64)> {
        let id = self.service_of_pid(pid)?;
        let def = Self::def(id)?;
        if !def.heartbeat {
            return None;
        }
        let slot = Self::slot(id)?;
        self.services[slot].heartbeats += 1;
        self.services[slot].last_progress_tick = now;
        Some((id, self.services[slot].heartbeats))
    }

    /// Last progress tick of one service (PERF-04).
    pub fn last_progress_tick(&self, id: u64) -> Option<u64> {
        Self::slot(id).map(|slot| self.services[slot].last_progress_tick)
    }

    /// A running heartbeat service that has made no
    /// progress (start/heartbeat) for `window` ticks
    /// (PERF-04, ADR-102), however busy the rest of the
    /// node is: dispatch progress elsewhere must not mask
    /// a wedged service. Only heartbeat services are
    /// reported — they promise a heartbeat per run, so
    /// silence is meaningful. Non-heartbeat services
    /// (netsvc parked in `net_recv`, killsvc/the console
    /// service blocked on IPC) legitimately block for
    /// unbounded external waits and are never reported;
    /// their wedges are bounded by the progress watchdog
    /// and the storage I/O deadlines instead. SVC-01
    /// makes oksvc that production heartbeat service,
    /// so this deadline is operationally armed: a
    /// heartbeat service silent for its window is a
    /// wedged node component, not an idle one.
    pub fn stalled(&self, now: u64, window: u64) -> Option<u64> {
        SERVICE_TABLE
            .iter()
            .zip(self.services.iter())
            .find(|(def, svc)| {
                // AD-08: the service's own heartbeat
                // deadline wins over the caller's window.
                let window = if def.heartbeat_window_ticks > 0 {
                    def.heartbeat_window_ticks
                } else {
                    window
                };
                def.heartbeat
                    && svc.state == ServiceState::Running
                    && now.saturating_sub(svc.last_progress_tick) >= window
            })
            .map(|(def, _)| def.id)
    }

    /// REC-01 (ADR-115): record a stall verdict for a
    /// running heartbeat service and return the pid to
    /// kill, exactly once per stall. `None` when the
    /// service is not a running heartbeat service or a
    /// stall kill is already in flight, so the watchdog
    /// can consult this every pass without double-kill.
    /// The termination that lands is classed
    /// `heartbeat-missing` and arms kernel auto-restart
    /// (operational scenario) under the ordinary
    /// policy/budget/backoff decision.
    pub fn note_stall(&mut self, id: u64) -> Option<u64> {
        let def = Self::def(id)?;
        if !def.heartbeat {
            return None;
        }
        let slot = Self::slot(id)?;
        let runtime = &mut self.services[slot];
        if runtime.state != ServiceState::Running || runtime.stall_pending {
            return None;
        }
        runtime.stall_pending = true;
        Some(runtime.pid)
    }

    /// REC-01: zombie pid the kernel must reap now for
    /// service `id` (heartbeat-service failure in the
    /// operational scenario), if any. Reaping is not
    /// gated on the backoff: the slot frees immediately
    /// and init's stale tracked pid then waits -ECHILD.
    pub fn zombie_pid(&self, id: u64) -> u64 {
        Self::slot(id).map_or(0, |slot| self.services[slot].zombie_pid)
    }

    /// REC-01: the kernel reaped the zombie; clear it
    /// so the reap fires exactly once.
    pub fn note_zombie_reaped(&mut self, id: u64) {
        if let Some(slot) = Self::slot(id) {
            self.services[slot].zombie_pid = 0;
        }
    }

    /// REC-01: first heartbeat service whose kernel
    /// auto-restart is due at `now` (failure Backoff,
    /// backoff elapsed, operator still wants it
    /// running, dependencies up), as its table entry.
    /// The guest respawns it through the pending-spawn
    /// machinery; `commit_start` disarms the flag, so
    /// each failure respawns at most once.
    pub fn auto_restart_due(&self, now: u64) -> Option<ServiceDef> {
        SERVICE_TABLE
            .iter()
            .zip(self.services.iter())
            .find(|(def, svc)| {
                def.heartbeat
                    && svc.auto_restart
                    && svc.state == ServiceState::Backoff
                    && svc.desired_running
                    && now >= svc.ready_tick
                    && SERVICE_TABLE
                        .iter()
                        .zip(self.services.iter())
                        .all(|(dep_def, dep_svc)| {
                            def.depends_on & (1u64 << dep_def.id) == 0
                                || dep_svc.state == ServiceState::Running
                        })
            })
            .map(|(def, _)| *def)
    }

    /// REC-01: a kernel auto-respawn was refused after
    /// the claim check (memory exhaustion / quota):
    /// mark the service `Failed` and disarm, so the
    /// dispatcher does not retry every pass. The node
    /// stays up; an operator `svc start` recovers it
    /// (manual start resets the budget, AD-08).
    pub fn note_auto_spawn_refused(&mut self, id: u64, now: u64) {
        if let Some(slot) = Self::slot(id) {
            let runtime = &mut self.services[slot];
            runtime.auto_restart = false;
            runtime.state = ServiceState::Failed;
            runtime.ready_tick = now;
        }
    }

    /// AGT-01 (ADR-120): pid of the current incarnation
    /// (0 when not running/stopping), so init can resync
    /// its tracked pids after an agent restart.
    #[allow(dead_code)]
    pub fn pid(&self, id: u64) -> u64 {
        Self::slot(id).map_or(0, |slot| self.services[slot].pid)
    }

    /// AD-08: operator desired state of one service.
    pub fn desired_running(&self, id: u64) -> Option<bool> {
        Self::slot(id).map(|slot| self.services[slot].desired_running)
    }

    /// AD-08: class of the most recent termination.
    pub fn last_failure(&self, id: u64) -> Option<FailureClass> {
        Self::slot(id).map(|slot| self.services[slot].last_failure)
    }

    /// AD-08: accepted operator control operations,
    /// summed over the table (exact accounting).
    pub fn control_ops(&self) -> u64 {
        self.services.iter().map(|svc| svc.control_ops).sum()
    }

    /// SVC-01 graceful-stop escalation: the first
    /// service still `Stopping` at or past its stop
    /// deadline, as `(service id, pid, timeout ticks)`.
    /// Marks the stop escalated, so each stop fires
    /// exactly once; the guest kills the pid through
    /// the existing kill machinery and the termination
    /// class stays operator-stop/operator-restart.
    pub fn stop_escalation(&mut self, now: u64) -> Option<(u64, u64, u64)> {
        for (def, svc) in SERVICE_TABLE.iter().zip(self.services.iter_mut()) {
            if svc.state == ServiceState::Stopping
                && !svc.stop_escalated
                && svc.stop_deadline_tick != 0
                && now >= svc.stop_deadline_tick
            {
                svc.stop_escalated = true;
                return Some((def.id, svc.pid, def.stop_timeout_ticks));
            }
        }
        None
    }

    /// SVC-01 shutdown order: every service exactly
    /// once, dependents before their dependencies
    /// (reverse dependency order), ties broken by
    /// reverse table order. Generic over the table:
    /// repeatedly take the latest remaining service
    /// that no remaining service depends on. The
    /// power path records this order and init stops
    /// the running services in it before `SYS_POWER`.
    pub fn shutdown_order() -> [u64; SERVICE_TABLE.len()] {
        let mut order = [0u64; SERVICE_TABLE.len()];
        let mut remaining = [true; SERVICE_TABLE.len()];
        for slot in order.iter_mut() {
            let mut pick = None;
            for index in (0..SERVICE_TABLE.len()).rev() {
                if !remaining[index] {
                    continue;
                }
                let id = SERVICE_TABLE[index].id;
                let blocked = SERVICE_TABLE
                    .iter()
                    .zip(remaining.iter())
                    .any(|(def, &left)| left && def.depends_on & (1u64 << id) != 0);
                if !blocked {
                    pick = Some(index);
                    break;
                }
            }
            // The table is acyclic by construction; a
            // cycle would leave no pick, so fall back to
            // the latest remaining service rather than
            // dropping one from the shutdown sequence.
            let index = pick.unwrap_or_else(|| {
                (0..SERVICE_TABLE.len())
                    .rev()
                    .find(|&index| remaining[index])
                    .unwrap_or(0)
            });
            remaining[index] = false;
            *slot = SERVICE_TABLE[index].id;
        }
        order
    }

    /// AD-08 operator lifecycle control. Validates and
    /// records the intent; init executes it (spawn for
    /// start, clean stop for stop/restart, then spawn
    /// again for restart). A manual start resets the
    /// restart budget: the operator, not the policy,
    /// decided this service runs again. Returns the
    /// state the service is in after the intent is
    /// recorded (`Stopping` until the termination lands,
    /// `Idle` ready for the manual spawn).
    pub fn control(
        &mut self,
        id: u64,
        op: ServiceControlOp,
        now: u64,
    ) -> Result<ServiceState, ServiceError> {
        let def = Self::def(id).ok_or(ServiceError::NoEnt)?;
        if def.validation_only && !self.validation {
            return Err(ServiceError::Policy);
        }
        let slot = Self::slot(id).ok_or(ServiceError::NoEnt)?;
        match op {
            ServiceControlOp::Start => {
                match self.services[slot].state {
                    ServiceState::Running | ServiceState::Stopping => {
                        return Err(ServiceError::Busy)
                    }
                    ServiceState::Idle
                    | ServiceState::Backoff
                    | ServiceState::Stopped
                    | ServiceState::Failed => {}
                }
                // Dependencies must be up before the
                // manual spawn is authorized.
                for (dep_def, dep_svc) in SERVICE_TABLE.iter().zip(self.services.iter()) {
                    if def.depends_on & (1u64 << dep_def.id) != 0
                        && dep_svc.state != ServiceState::Running
                    {
                        return Err(ServiceError::Dependency);
                    }
                }
                let runtime = &mut self.services[slot];
                runtime.state = ServiceState::Idle;
                runtime.restarts = 0;
                runtime.ready_tick = 0;
                runtime.desired_running = true;
                runtime.stop_deadline_tick = 0;
                runtime.stop_escalated = false;
                // REC-01: manual start takes lifecycle
                // ownership back from kernel auto-restart.
                runtime.auto_restart = false;
                runtime.control_ops += 1;
                Ok(ServiceState::Idle)
            }
            ServiceControlOp::Stop | ServiceControlOp::Restart => {
                // REC-01: operator intent during a
                // kernel auto-restart Backoff wins over
                // the pending respawn. Stop parks the
                // service Stopped; restart hands the
                // respawn back to init (which waits,
                // sleeps the backoff and spawns). The
                // zombie was already kernel-reaped, so
                // init's wait answers -ECHILD.
                if self.services[slot].state == ServiceState::Backoff
                    && self.services[slot].auto_restart
                {
                    let runtime = &mut self.services[slot];
                    runtime.auto_restart = false;
                    runtime.control_ops += 1;
                    if op == ServiceControlOp::Stop {
                        runtime.state = ServiceState::Stopped;
                        runtime.desired_running = false;
                        return Ok(ServiceState::Stopped);
                    }
                    runtime.desired_running = true;
                    runtime.restarts = 0;
                    return Ok(ServiceState::Backoff);
                }
                if self.services[slot].state != ServiceState::Running {
                    return Err(ServiceError::NotRunning);
                }
                // Reverse dependency order (SVC-01
                // extends AD-08 from stop to restart):
                // refuse while a dependent still runs,
                // so a dependency is never bounced out
                // from under a live dependent either.
                for (other_def, other_svc) in SERVICE_TABLE.iter().zip(self.services.iter()) {
                    if other_def.depends_on & (1u64 << id) != 0
                        && matches!(
                            other_svc.state,
                            ServiceState::Running | ServiceState::Stopping
                        )
                    {
                        return Err(ServiceError::Dependency);
                    }
                }
                let runtime = &mut self.services[slot];
                runtime.state = ServiceState::Stopping;
                runtime.desired_running = op == ServiceControlOp::Restart;
                // SVC-01: arm the graceful-stop deadline.
                // The dispatcher escalates to a kill if
                // the service is still Stopping then.
                runtime.stop_deadline_tick = now + def.stop_timeout_ticks;
                runtime.stop_escalated = false;
                if op == ServiceControlOp::Restart {
                    // Manual restart resets the budget;
                    // the restart itself is counted by
                    // commit_start as usual.
                    runtime.restarts = 0;
                }
                runtime.control_ops += 1;
                Ok(ServiceState::Stopping)
            }
        }
    }

    /// Termination of a running service at tick `now`: decide
    /// restart (backoff from `now`), stopped or failed, and
    /// record the exact status. `None` when `pid` is not a
    /// running supervised service.
    pub fn terminate(
        &mut self,
        pid: u64,
        status: u64,
        killed: bool,
        now: u64,
    ) -> Option<(ServiceDef, ServiceAction, u64, u64)> {
        let id = self.service_of_pid(pid)?;
        let def = Self::def(id)?;
        let slot = Self::slot(id)?;
        let runtime = &mut self.services[slot];
        // AD-08 failure classes: operator intent first
        // (a requested stop/restart is never a failure),
        // then heartbeat obligation, then kill/exit.
        let class = if runtime.stall_pending {
            // REC-01: watchdog stall kill, classed by
            // the missed heartbeat, not the kill itself.
            FailureClass::HeartbeatMissing
        } else if runtime.state == ServiceState::Stopping {
            if runtime.desired_running {
                FailureClass::OperatorRestart
            } else {
                FailureClass::OperatorStop
            }
        } else if killed {
            FailureClass::Killed
        } else if def.heartbeat && runtime.heartbeats == runtime.heartbeats_at_start {
            // Health policy: a heartbeat service must
            // beat once per run, even on a clean exit.
            FailureClass::HeartbeatMissing
        } else if status != 0 {
            FailureClass::NonZeroExit
        } else {
            FailureClass::CleanExit
        };
        let failure = class.is_failure();
        runtime.stall_pending = false;
        runtime.last_failure = class;
        runtime.last_status = status;
        runtime.last_progress_tick = now;
        runtime.pid = 0;
        runtime.stop_deadline_tick = 0;
        runtime.stop_escalated = false;
        let action = if class == FailureClass::OperatorStop {
            runtime.state = ServiceState::Stopped;
            runtime.ready_tick = now;
            ServiceAction::Stopped
        } else if class == FailureClass::OperatorRestart {
            // Manual restart reset the restart count in
            // `control`, so the effective backoff is the
            // base backoff, never the exponential tail.
            runtime.state = ServiceState::Backoff;
            runtime.ready_tick = now + effective_backoff_ticks(&def, runtime.restarts);
            ServiceAction::Restart
        } else if def.policy.allows(failure) && runtime.restarts < def.max_restarts {
            runtime.state = ServiceState::Backoff;
            runtime.ready_tick = now + effective_backoff_ticks(&def, runtime.restarts);
            ServiceAction::Restart
        } else if failure && def.policy.allows(failure) {
            runtime.state = ServiceState::Failed;
            runtime.ready_tick = now;
            ServiceAction::Failed
        } else {
            runtime.state = ServiceState::Stopped;
            runtime.ready_tick = now;
            ServiceAction::Stopped
        };
        // REC-01: heartbeat-service failure in the
        // operational scenario is kernel-recovered:
        // reap the zombie immediately and, when the
        // policy decision is Restart, respawn after
        // backoff without init. Validation keeps the
        // init-driven lifecycle exactly (demo pins),
        // and non-heartbeat services keep theirs
        // (ack/clean-stop channels init owns).
        runtime.auto_restart =
            !self.validation && def.heartbeat && failure && action == ServiceAction::Restart;
        runtime.zombie_pid = if !self.validation && def.heartbeat && failure {
            pid
        } else {
            0
        };
        Some((def, action, runtime.restarts, runtime.ready_tick))
    }

    /// Packed `status` word for `svc_status`: state code in
    /// bits 0..8, restarts 8..16, starts 16..24, heartbeats
    /// 24..32, last status 32..64. Counts each query exactly.
    pub fn status_word(&mut self, id: u64) -> Option<u64> {
        let slot = Self::slot(id)?;
        self.status_queries += 1;
        let svc = self.services[slot];
        Some(
            svc.state.code()
                | svc.restarts << 8
                | svc.starts << 16
                | svc.heartbeats << 24
                | svc.last_status << 32,
        )
    }

    /// Health snapshot for one service (state, starts,
    /// restarts) without counting a status query; the
    /// NV-08 `health` data source.
    #[allow(dead_code)]
    pub fn service_health(&self, id: u64) -> Option<(ServiceState, u64, u64)> {
        let slot = Self::slot(id)?;
        let svc = self.services[slot];
        Some((svc.state, svc.starts, svc.restarts))
    }

    /// FIX-08 (ADR-113): live status snapshot for one
    /// service (state, restarts, last termination class)
    /// for the dynamic `status` line; no query counting.
    #[allow(dead_code)]
    pub fn service_snapshot(&self, id: u64) -> Option<(ServiceState, u64, FailureClass)> {
        let slot = Self::slot(id)?;
        let svc = self.services[slot];
        Some((svc.state, svc.restarts, svc.last_failure))
    }

    /// Exact end-of-script shape: every service terminal
    /// (stopped or failed), none running or in backoff.
    /// Optional services that never started have no resources to stop.
    pub fn quiescent(&self) -> bool {
        self.services.iter().all(|s| {
            matches!(
                s.state,
                ServiceState::Idle | ServiceState::Stopped | ServiceState::Failed
            )
        })
    }

    pub fn all_terminal(&self) -> bool {
        self.services
            .iter()
            .all(|svc| matches!(svc.state, ServiceState::Stopped | ServiceState::Failed))
    }
}
