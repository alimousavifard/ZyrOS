// SPDX-License-Identifier: MIT OR Apache-2.0
//! AGT-01 (ADR-120): the first real agent on the native
//! node. Operational scenario only (validation/demo
//! accounting stays exact): every `AGENT_CYCLE_TICKS`
//! the dispatcher runs one agent cycle -- observe the
//! device-model inventory plus supervisor health/status,
//! diagnose the most important stopped/degraded service
//! with the pure device-model decision logic, and, only
//! inside policy (budget, cooldown, dependency,
//! operator intent, `evaluate_policy`), restart it
//! through the supervisor control + pending-spawn
//! machinery. Every diagnosis change, denial, allowed
//! restart and completion is recorded `[RT-AGENT]` and
//! appended to the bounded audit log with denial
//! provenance and a per-run evidence manifest. The
//! agent has no other authority: no power, no spawn of
//! arbitrary images, no storage/network access.

use super::*;
use core::cell::UnsafeCell;
use zyros_device_model::{
    agent_policy, content_hash, diagnose, native_inventory, AgentAction, AuditKind, AuditLog,
    Diagnosis, EvidenceManifest, ExecutionResult, HealthState, Inventory, NativeFacts,
    ServiceObservation, TaskState, WorkloadState, AGENT_CYCLE_TICKS,
};

/// Short operator names in supervisor table order,
/// matching the status/device lines.
const SHORT_NAMES: [&str; 5] = ["fault", "ok", "once", "net", "kill"];

struct AgentState {
    cycles: u64,
    last_cycle_tick: u64,
    last_key: u64,
    last_diagnosis: Diagnosis,
    audit: AuditLog,
    agent_restarts: [u64; 8],
    last_restart_tick: [u64; 8],
    actions: u64,
    denials: u64,
    next_task_id: u64,
    last_result: Option<ExecutionResult>,
    /// Service whose agent restart spawn is in flight;
    /// its start ack is kernel-consumed (init did not
    /// spawn it, so the ack must not poison init's
    /// inbox), exactly like a heartbeat send.
    expect_ack_service: u64,
    ack_pid: u64,
    ack_tag: u8,
}

impl AgentState {
    const fn new() -> Self {
        Self {
            cycles: 0,
            last_cycle_tick: 0,
            last_key: u64::MAX,
            last_diagnosis: Diagnosis::healthy(),
            audit: AuditLog::new(),
            agent_restarts: [0; 8],
            last_restart_tick: [0; 8],
            actions: 0,
            denials: 0,
            next_task_id: 1,
            last_result: None,
            expect_ack_service: 0,
            ack_pid: 0,
            ack_tag: 0,
        }
    }
}

struct AgentCell(UnsafeCell<AgentState>);
// SAFETY: single BSP; the agent cycle, spawn commit and
// ack consumption all run serialized in the dispatcher /
// syscall path with IF clear, like the NET-01 RX ring.
unsafe impl Sync for AgentCell {}
static AGENT: AgentCell = AgentCell(UnsafeCell::new(AgentState::new()));

fn agent_state() -> &'static mut AgentState {
    // SAFETY: see AgentCell note; no borrow escapes.
    unsafe { &mut *AGENT.0.get() }
}

/// Build the native inventory from live kernel state.
/// Shared by the D-01 `device` line and the agent cycle
/// observation, so both report identical facts.
pub(super) fn native_inventory_of(context: &UnifiedContext) -> Inventory {
    let mut services = [(0u64, "", WorkloadState::Idle, 0u64, 0u64); 5];
    for (index, svc) in services.iter_mut().enumerate() {
        let (state, starts, restarts) = context
            .supervisor
            .service_health(index as u64 + 1)
            .unwrap_or_else(|| fail("node-device", index as u64));
        *svc = (
            index as u64 + 1,
            SHORT_NAMES[index],
            match state {
                crate::process::ServiceState::Idle => WorkloadState::Idle,
                crate::process::ServiceState::Running => WorkloadState::Running,
                crate::process::ServiceState::Backoff => WorkloadState::Backoff,
                crate::process::ServiceState::Stopped => WorkloadState::Stopped,
                crate::process::ServiceState::Failed => WorkloadState::Failed,
                crate::process::ServiceState::Stopping => WorkloadState::Stopping,
            },
            starts,
            restarts,
        );
    }
    native_inventory(&NativeFacts {
        node_id: context.store.record.node_id,
        boot_count: context.store.record.boot_count,
        uptime_ticks: exceptions::userpreempt::tick_cell(),
        ram_frames: context.ram_frames,
        storage_present: context.store_dev.present(),
        storage_health: match context.store.mount_state {
            crate::storage::MountState::Fresh | crate::storage::MountState::Healthy => {
                HealthState::Healthy
            }
            crate::storage::MountState::Degraded | crate::storage::MountState::ReadOnly => {
                HealthState::Degraded
            }
            crate::storage::MountState::Corrupt
            | crate::storage::MountState::UnsupportedVersion => HealthState::Failed,
            crate::storage::MountState::Absent => HealthState::Absent,
        },
        storage_writable: context.store.mount_state.writable(),
        net_present: context.net_dev.present(),
        net_link_up: context.net_dev.link.up(),
        services,
    })
}

fn observations(context: &UnifiedContext) -> [ServiceObservation; 5] {
    let mut out = [ServiceObservation {
        id: 0,
        name: "none",
        state: WorkloadState::Idle,
        desired_running: false,
        validation_only: true,
        generation: 0,
        restarts: 0,
        last_failure: "none",
        failure: false,
        depends_on: 0,
    }; 5];
    for (index, obs) in out.iter_mut().enumerate() {
        let id = index as u64 + 1;
        let def = Supervisor::def(id).unwrap_or_else(|| fail("agent-def", id));
        let (state, restarts, last) = context
            .supervisor
            .service_snapshot(id)
            .unwrap_or_else(|| fail("agent-status", id));
        *obs = ServiceObservation {
            id,
            name: SHORT_NAMES[index],
            state: match state {
                crate::process::ServiceState::Idle => WorkloadState::Idle,
                crate::process::ServiceState::Running => WorkloadState::Running,
                crate::process::ServiceState::Backoff => WorkloadState::Backoff,
                crate::process::ServiceState::Stopped => WorkloadState::Stopped,
                crate::process::ServiceState::Failed => WorkloadState::Failed,
                crate::process::ServiceState::Stopping => WorkloadState::Stopping,
            },
            desired_running: context.supervisor.desired_running(id) == Some(true),
            validation_only: def.validation_only,
            generation: context.supervisor.generation(id),
            restarts,
            last_failure: last.as_str(),
            failure: last.is_failure(),
            depends_on: def.depends_on,
        };
    }
    out
}

fn record_agent(
    state: &AgentState,
    diagnosis: &Diagnosis,
    node_health: HealthState,
    detail: &str,
    tick: u64,
) {
    serial::write_str("[RT-AGENT] cycle=");
    serial::write_dec_u64(state.cycles);
    serial::write_str(" diag=");
    serial::write_str(diagnosis.name);
    serial::write_str(":");
    serial::write_str(diagnosis.state.as_str());
    serial::write_str("/");
    serial::write_str(diagnosis.cause);
    serial::write_str(" health=");
    serial::write_str(diagnosis.health.as_str());
    serial::write_str(" node=");
    serial::write_str(node_health.as_str());
    serial::write_str(" action=");
    serial::write_str(diagnosis.action.as_str());
    if let AgentAction::Denied(denial) = diagnosis.action {
        serial::write_str(" reason=");
        serial::write_str(denial.reason.as_str());
        serial::write_str(" policy_epoch=");
        serial::write_dec_u64(denial.policy_epoch);
    }
    serial::write_str(" detail=");
    serial::write_str(detail);
    serial::write_str(" audit=");
    serial::write_dec_u64(state.audit.written);
    serial::write_str(" tick=");
    serial::write_dec_u64(tick);
    serial::write_str("\r\n");
}

/// One agent cycle, run on dispatcher passes in the
/// operational scenario. A busy pending slot defers the
/// cycle (one spawn/reap operation at a time, as with
/// REC-01 auto-restart); a steady diagnosis is neither
/// recorded nor audited again.
pub(super) fn agent_check(context: &mut UnifiedContext) {
    if !context.production || context.validation || context.pending.is_some() {
        return;
    }
    let now = exceptions::userpreempt::tick_cell();
    let state = agent_state();
    if now < AGENT_CYCLE_TICKS || now.saturating_sub(state.last_cycle_tick) < AGENT_CYCLE_TICKS {
        return;
    }
    state.last_cycle_tick = now;
    state.cycles += 1;
    // Observe: device inventory (identity/devices/
    // workloads) plus supervisor health/status facts.
    let inventory = native_inventory_of(context);
    let node_health = inventory.rolled_up_health();
    let observed = observations(context);
    let policy = agent_policy();
    let diagnosis = diagnose(
        &observed,
        &policy,
        &state.agent_restarts,
        &state.last_restart_tick,
        now,
    );
    let generation = if diagnosis.service_id == 0 {
        0
    } else {
        context.supervisor.generation(diagnosis.service_id)
    };
    let key = diagnosis.key(generation);
    if key == state.last_key {
        return;
    }
    state.last_key = key;
    state.last_diagnosis = diagnosis;
    if diagnosis.service_id != 0 {
        state
            .audit
            .push(now, AuditKind::HealthChanged, diagnosis.service_id, None);
    }
    match diagnosis.action {
        AgentAction::None => {
            if diagnosis.service_id != 0 {
                record_agent(state, &diagnosis, node_health, "observe", now);
            }
        }
        AgentAction::Denied(denial) => {
            state.denials += 1;
            state.audit.push(
                now,
                AuditKind::PolicyDenied,
                diagnosis.service_id,
                Some(denial),
            );
            let task_id = state.next_task_id;
            state.next_task_id += 1;
            state.last_result = Some(ExecutionResult {
                task_id,
                state: TaskState::Denied,
                exit_code: -1,
                denial: Some(denial),
                evidence: EvidenceManifest {
                    run_id: state.cycles,
                    policy_epoch: policy.epoch,
                    policy_hash: policy.hash,
                    accepted: state.actions,
                    rejected: state.denials,
                    dropped: 0,
                    errors: 0,
                    manifest_hash: content_hash(b"zyros-agent-denied"),
                },
            });
            record_agent(state, &diagnosis, node_health, "denied", now);
        }
        AgentAction::Restart => {
            let id = diagnosis.service_id;
            let def = Supervisor::def(id).unwrap_or_else(|| fail("agent-def", id));
            match context.supervisor.control(id, ServiceControlOp::Start, now) {
                Ok(_) => {
                    state.audit.push(now, AuditKind::PolicyAllowed, id, None);
                    state.agent_restarts[id as usize] += 1;
                    state.last_restart_tick[id as usize] = now;
                    state.actions += 1;
                    state.expect_ack_service = id;
                    record_agent(state, &diagnosis, node_health, "restart-queued", now);
                    context.pending = Some(Pending::Spawn {
                        image: def.image,
                        grants: def.grants,
                        service: id,
                        auto: true,
                    });
                }
                Err(error) => {
                    state.audit.push(now, AuditKind::TaskFailed, id, None);
                    record_agent(state, &diagnosis, node_health, error.as_str(), now);
                }
            }
        }
    }
}

/// A kernel auto-spawn committed. When it is the agent's
/// restart, record completion with its evidence
/// manifest and arm ack consumption for services that
/// ack their start to init (net/kill); oksvc's heartbeat
/// is already kernel-consumed.
pub(super) fn agent_note_spawn_committed(service: u64, pid: u64) {
    let state = agent_state();
    if state.expect_ack_service != service || service == 0 {
        return;
    }
    let now = exceptions::userpreempt::tick_cell();
    let policy = agent_policy();
    let task_id = state.next_task_id;
    state.next_task_id += 1;
    state.last_result = Some(ExecutionResult {
        task_id,
        state: TaskState::Completed,
        exit_code: 0,
        denial: None,
        evidence: EvidenceManifest {
            run_id: state.cycles,
            policy_epoch: policy.epoch,
            policy_hash: policy.hash,
            accepted: state.actions,
            rejected: state.denials,
            dropped: 0,
            errors: 0,
            manifest_hash: content_hash(b"zyros-agent-restarted"),
        },
    });
    state
        .audit
        .push(now, AuditKind::TaskCompleted, service, None);
    state.ack_pid = pid;
    state.ack_tag = match service {
        4 => 0xd0,
        5 => 0xc0,
        _ => 0,
    };
    if state.ack_tag == 0 {
        state.expect_ack_service = 0;
        state.ack_pid = 0;
    }
    serial::write_str("[RT-AGENT] action=restarted svc=");
    serial::write_dec_u64(service);
    serial::write_str(" name=");
    serial::write_str(SHORT_NAMES[(service - 1) as usize]);
    serial::write_str(" pid=");
    serial::write_dec_u64(pid);
    serial::write_str(" audit=");
    serial::write_dec_u64(state.audit.written);
    serial::write_str(" tick=");
    serial::write_dec_u64(now);
    serial::write_str("\r\n");
}

/// A kernel auto-spawn was refused. When it was the
/// agent's restart, audit the failure; the supervisor
/// already marked the service Failed and the agent
/// budget/cooldown bound any retry.
pub(super) fn agent_note_spawn_refused(service: u64) {
    let state = agent_state();
    if state.expect_ack_service != service || service == 0 {
        return;
    }
    state.expect_ack_service = 0;
    state.ack_pid = 0;
    state.ack_tag = 0;
    let now = exceptions::userpreempt::tick_cell();
    state.audit.push(now, AuditKind::TaskFailed, service, None);
    serial::write_str("[RT-AGENT] action=restart-refused svc=");
    serial::write_dec_u64(service);
    serial::write_str(" audit=");
    serial::write_dec_u64(state.audit.written);
    serial::write_str(" tick=");
    serial::write_dec_u64(now);
    serial::write_str("\r\n");
}

/// Consume the start ack of an agent-restarted service:
/// init did not spawn this incarnation and must not
/// read the ack as operator input or a later reply.
pub(super) fn agent_ack_consume(pid: u64, tag: u8) -> bool {
    let state = agent_state();
    if state.ack_pid != 0 && state.ack_pid == pid && state.ack_tag == tag {
        state.ack_pid = 0;
        state.ack_tag = 0;
        state.expect_ack_service = 0;
        return true;
    }
    false
}

/// Format the operator `agent` line into the 256-byte
/// node frame, including tracked service pids so init
/// can resync after an agent restart.
pub(super) fn format_agent_line(
    context: &UnifiedContext,
    out: &mut [u8; NODE_LINE_BYTES],
) -> usize {
    struct Line<'a> {
        out: &'a mut [u8; NODE_LINE_BYTES],
        len: usize,
    }
    impl Line<'_> {
        fn push(&mut self, bytes: &[u8]) {
            for &byte in bytes {
                if self.len < NODE_LINE_BYTES {
                    self.out[self.len] = byte;
                    self.len += 1;
                }
            }
        }
        fn dec(&mut self, value: u64) {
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
    }
    let state = agent_state();
    let diagnosis = state.last_diagnosis;
    let mut line = Line { out, len: 0 };
    line.push(b"agent: cycles=");
    line.dec(state.cycles);
    line.push(b" diag=");
    line.push(diagnosis.name.as_bytes());
    line.push(b":");
    line.push(diagnosis.state.as_str().as_bytes());
    line.push(b"/");
    line.push(diagnosis.cause.as_bytes());
    line.push(b" act=");
    line.push(diagnosis.action.as_str().as_bytes());
    if let AgentAction::Denied(denial) = diagnosis.action {
        line.push(b":");
        line.push(denial.reason.as_str().as_bytes());
    }
    line.push(b" audit=");
    line.dec(state.audit.written);
    line.push(b" last=");
    match state.audit.latest() {
        Some(event) => {
            line.push(event.kind.as_str().as_bytes());
            line.push(b"/");
            line.dec(event.seq);
        }
        None => line.push(b"none/0"),
    }
    line.push(b" restarts=");
    line.dec(state.actions);
    line.push(b" ok=");
    line.dec(context.supervisor.pid(2));
    line.push(b" net=");
    line.dec(context.supervisor.pid(4));
    line.push(b" kill=");
    line.dec(context.supervisor.pid(5));
    line.push(b"\n");
    line.len
}
