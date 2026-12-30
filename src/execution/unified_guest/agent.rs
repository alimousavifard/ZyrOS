// SPDX-License-Identifier: MIT OR Apache-2.0
//! AGT-01 (ADR-120): the first real agent on the native
//! node. Operational scenario only (validation/demo
//! accounting stays exact): every `AGENT_CYCLE_TICKS`
//! the dispatcher runs one agent cycle -- observe the
//! device-model inventory plus supervisor health/status,
//! diagnose stopped/degraded services with the pure
//! device-model decision logic, and, only inside policy
//! (budget, cooldown, dependency, operator intent,
//! `evaluate_policy`), restart one through the
//! supervisor control + pending-spawn machinery. Every
//! diagnosis change, denial, allowed restart and
//! completion is recorded `[RT-AGENT]` and appended to
//! the bounded audit log with denial provenance and a
//! per-run evidence manifest. The agent has no other
//! authority: no power, no spawn of arbitrary images,
//! no storage/network access.
//!
//! FIX-AGT-01..04 (ADR-125): a denied candidate no
//! longer blocks recovery of other services (skipped
//! denials are audited once per diagnosis key); the
//! dedup key covers cause/health/policy; a restart is
//! `Completed` only after the spawned incarnation's
//! start ack (net/kill) or first heartbeat (ok) inside
//! `AGENT_CONFIRM_TIMEOUT_TICKS` -- spawn alone is
//! `AwaitingConfirmation`, timeout/exit fails closed;
//! evidence manifests seal the real operation fields
//! and counters, never a constant outcome string.
//!
//! INT-01 (ADR-131): every new diagnosis is planned
//! through the Intelligence Core (goal -> bounded
//! registry-tool plan -> atomic policy preflight)
//! before execution, and outcomes are recorded in
//! bounded episodic memory. A restart remedy that
//! already failed for the same service+cause is
//! escalated to the operator, never repeated.

use super::*;
use core::cell::UnsafeCell;
use zyros_device_model::intelligence::{
    authorize_plan, plan_for, AgentMemory, MemoryKind, Plan, PlanDecision, TOOL_REGISTRY,
};
use zyros_device_model::{
    agent_policy, diagnose_cycle, native_inventory, AgentAction, AuditKind, AuditLog,
    ConfirmationOutcome, DenialProvenance, DenialReason, Diagnosis, DiagnosisKey, EvidenceManifest,
    ExecutionResult, HealthState, Inventory, NativeFacts, PendingConfirmation, ServiceObservation,
    TaskState, WorkloadState, AGENT_CYCLE_TICKS, MAX_AUDIT_EVENTS, MAX_SKIPPED_DIAGNOSES,
};

/// REL-01 (ADR-127): one independent ack arm per agent
/// restart operation. Arms survive confirmation timeout
/// and later restarts, so a late ack is matched to its
/// own incarnation (pid+tag) and consumed as dropped,
/// never mistaken for a newer operation's ack or queued
/// to init. Bounded; the oldest arm is evicted first.
#[derive(Clone, Copy)]
struct AckArm {
    service: u64,
    pid: u64,
    tag: u8,
    task_id: u64,
}
const MAX_ACK_ARMS: usize = 4;

/// Facts of one agent task, carried from queueing
/// through spawn commit to confirmation so the final
/// evidence manifest names the real operation.
#[derive(Clone, Copy)]
struct TaskFacts {
    task_id: u64,
    run_id: u64,
    diagnosis: Diagnosis,
    started_tick: u64,
}

struct AgentState {
    cycles: u64,
    last_cycle_tick: u64,
    last_key: Option<DiagnosisKey>,
    /// Keys of skipped denials already audited; pruned
    /// to the current cycle's skipped set so a denial
    /// that clears and recurs is audited again.
    recorded_skipped: [Option<DiagnosisKey>; MAX_SKIPPED_DIAGNOSES],
    last_diagnosis: Diagnosis,
    audit: AuditLog,
    agent_restarts: [u64; 8],
    last_restart_tick: [u64; 8],
    actions: u64,
    denials: u64,
    errors: u64,
    dropped: u64,
    next_task_id: u64,
    last_result: Option<ExecutionResult>,
    /// Service whose agent restart spawn is in flight;
    /// its start ack is kernel-consumed (init did not
    /// spawn it, so the ack must not poison init's
    /// inbox), exactly like a heartbeat send. The ack
    /// arm stays up after a confirmation timeout so a
    /// late ack is consumed and counted dropped.
    expect_ack_service: u64,
    ack_arms: [Option<AckArm>; MAX_ACK_ARMS],
    /// Restart queued, spawn not yet committed.
    queued_task: Option<TaskFacts>,
    /// Spawn committed, health not yet confirmed.
    pending: Option<PendingConfirmation>,
    pending_run_id: u64,
    /// INT-01 episodic memory and latest plan.
    memory: AgentMemory,
    last_plan: Option<Plan>,
}

impl AgentState {
    const fn new() -> Self {
        Self {
            cycles: 0,
            last_cycle_tick: 0,
            last_key: None,
            recorded_skipped: [None; MAX_SKIPPED_DIAGNOSES],
            last_diagnosis: Diagnosis::healthy(),
            audit: AuditLog::new(),
            agent_restarts: [0; 8],
            last_restart_tick: [0; 8],
            actions: 0,
            denials: 0,
            errors: 0,
            dropped: 0,
            next_task_id: 1,
            last_result: None,
            expect_ack_service: 0,
            ack_arms: [None; MAX_ACK_ARMS],
            queued_task: None,
            pending: None,
            pending_run_id: 0,
            memory: AgentMemory::new(),
            last_plan: None,
        }
    }

    /// FIX-AGT-04: evidence over the real operation:
    /// task/service/generation/pid, previous and final
    /// state, cause, decision, denial, ticks, policy
    /// and the live counters (dropped includes audit
    /// ring overwrites, so loss is never hidden).
    #[inline(never)]
    fn manifest(
        &self,
        facts: &TaskFacts,
        pid: u64,
        final_state: WorkloadState,
        decision: &'static str,
        denial: Option<DenialProvenance>,
        completed_tick: u64,
    ) -> EvidenceManifest {
        let policy = agent_policy();
        EvidenceManifest {
            run_id: facts.run_id,
            task_id: facts.task_id,
            service_id: facts.diagnosis.service_id,
            generation: facts.diagnosis.generation,
            pid,
            previous_state: facts.diagnosis.state,
            final_state,
            cause: facts.diagnosis.cause,
            decision,
            denial_reason: denial.map(|denial| denial.reason),
            started_tick: facts.started_tick,
            completed_tick,
            policy_epoch: policy.epoch,
            policy_hash: policy.hash,
            accepted: self.actions,
            rejected: self.denials,
            dropped: self
                .dropped
                .saturating_add(self.audit.written.saturating_sub(MAX_AUDIT_EVENTS as u64)),
            errors: self.errors,
            manifest_hash: [0u8; 32],
        }
        .sealed()
    }

    #[inline(never)]
    fn set_result(
        &mut self,
        facts: &TaskFacts,
        state: TaskState,
        exit_code: i64,
        denial: Option<DenialProvenance>,
        pid: u64,
        final_state: WorkloadState,
        decision: &'static str,
        completed_tick: u64,
    ) {
        let evidence = self.manifest(facts, pid, final_state, decision, denial, completed_tick);
        self.last_result = Some(ExecutionResult {
            task_id: facts.task_id,
            state,
            exit_code,
            denial,
            evidence,
        });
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

// FIX-AGT stack gate: agent entry points are
// #[inline(never)] so their frames stay out of the
// dispatcher/boot call chain; inlining them dropped
// bootstrap-stack headroom below the 32 KiB gate in
// the unified-sched profile.
/// Build the native inventory from live kernel state.
/// Shared by the D-01 `device` line and the agent cycle
/// observation, so both report identical facts.
#[inline(never)]
pub(super) fn native_inventory_of(context: &UnifiedContext) -> Inventory {
    let mut services = [(0u64, "", WorkloadState::Idle, 0u64, 0u64); 5];
    for (index, svc) in services.iter_mut().enumerate() {
        let (state, starts, restarts) = context
            .supervisor
            .service_health(index as u64 + 1)
            .unwrap_or_else(|| fail("node-device", index as u64));
        *svc = (
            index as u64 + 1,
            crate::process::SERVICE_TABLE[index].short_name,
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
        console_health: match serial::fault() {
            None => HealthState::Healthy,
            Some(serial::Fault::FloatingBus) => HealthState::Absent,
            Some(serial::Fault::TxTimeout) => HealthState::Failed,
        },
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

#[inline(never)]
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
            name: crate::process::SERVICE_TABLE[index].short_name,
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

#[inline(never)]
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
    if let Some(plan) = state.last_plan {
        serial::write_str(" plan=");
        serial::write_str(plan.decision.as_str());
        serial::write_str("/");
        serial::write_dec_u64(plan.step_count as u64);
        serial::write_str(" why=");
        serial::write_str(plan.rationale.as_str());
        serial::write_str(" mem=");
        serial::write_dec_u64(state.memory.written);
    }
    serial::write_str(" detail=");
    serial::write_str(detail);
    serial::write_str(" audit=");
    serial::write_dec_u64(state.audit.written);
    serial::write_str(" tick=");
    serial::write_dec_u64(tick);
    serial::write_str("\r\n");
}

fn workload_state(state: crate::process::ServiceState) -> WorkloadState {
    match state {
        crate::process::ServiceState::Idle => WorkloadState::Idle,
        crate::process::ServiceState::Running => WorkloadState::Running,
        crate::process::ServiceState::Backoff => WorkloadState::Backoff,
        crate::process::ServiceState::Stopped => WorkloadState::Stopped,
        crate::process::ServiceState::Failed => WorkloadState::Failed,
        crate::process::ServiceState::Stopping => WorkloadState::Stopping,
    }
}

fn record_restart_line(action: &str, service: u64, pid: u64, audit: u64, tick: u64) {
    serial::write_str("[RT-AGENT] action=");
    serial::write_str(action);
    serial::write_str(" svc=");
    serial::write_dec_u64(service);
    serial::write_str(" name=");
    serial::write_str(crate::process::SERVICE_TABLE[(service - 1) as usize].short_name);
    serial::write_str(" pid=");
    serial::write_dec_u64(pid);
    serial::write_str(" audit=");
    serial::write_dec_u64(audit);
    serial::write_str(" tick=");
    serial::write_dec_u64(tick);
    serial::write_str("\r\n");
}

/// Finalize the pending confirmation with an outcome.
/// `Completed` is recorded only here, on ack/heartbeat
/// confirmation; timeout and exit-before-confirm fail
/// closed with real evidence either way.
#[inline(never)]
fn finalize_pending(
    state: &mut AgentState,
    pending: PendingConfirmation,
    outcome: ConfirmationOutcome,
    final_state: WorkloadState,
    now: u64,
) {
    let facts = TaskFacts {
        task_id: pending.task_id,
        run_id: state.pending_run_id,
        diagnosis: Diagnosis {
            service_id: pending.service_id,
            name: crate::process::SERVICE_TABLE[(pending.service_id - 1) as usize].short_name,
            state: pending.previous_state,
            cause: pending.cause,
            health: pending.previous_state.health(),
            generation: pending.generation,
            action: AgentAction::Restart,
        },
        started_tick: pending.queued_tick,
    };
    state.memory.record(
        now,
        match outcome {
            ConfirmationOutcome::Confirmed => MemoryKind::RestartConfirmed,
            _ => MemoryKind::RestartFailed,
        },
        pending.service_id,
        pending.cause,
    );
    match outcome {
        ConfirmationOutcome::Confirmed => {
            state.set_result(
                &facts,
                TaskState::Completed,
                0,
                None,
                pending.pid,
                WorkloadState::Running,
                "restart-confirmed",
                now,
            );
            state
                .audit
                .push(now, AuditKind::TaskCompleted, pending.service_id, None);
            record_restart_line(
                "restarted",
                pending.service_id,
                pending.pid,
                state.audit.written,
                now,
            );
        }
        ConfirmationOutcome::TimedOut => {
            state.errors += 1;
            state.set_result(
                &facts,
                TaskState::TimedOut,
                -1,
                None,
                pending.pid,
                final_state,
                "restart-timed-out",
                now,
            );
            state
                .audit
                .push(now, AuditKind::TaskFailed, pending.service_id, None);
            record_restart_line(
                "restart-timed-out",
                pending.service_id,
                pending.pid,
                state.audit.written,
                now,
            );
        }
        ConfirmationOutcome::Failed => {
            state.errors += 1;
            state.set_result(
                &facts,
                TaskState::Failed,
                -1,
                None,
                pending.pid,
                final_state,
                "restart-unconfirmed",
                now,
            );
            state
                .audit
                .push(now, AuditKind::TaskFailed, pending.service_id, None);
            record_restart_line(
                "restart-unconfirmed",
                pending.service_id,
                pending.pid,
                state.audit.written,
                now,
            );
        }
    }
}

/// FIX-AGT-03: resolve a pending confirmation on
/// every dispatcher pass (not only agent cycles): the
/// spawned incarnation exiting/stopping before its
/// ack/heartbeat fails the task, and the bounded
/// window expiring times it out. The service itself
/// is never killed by the agent; only the task's
/// recorded outcome fails closed.
#[inline(never)]
fn resolve_confirmation(context: &UnifiedContext, now: u64) {
    let state = agent_state();
    let Some(pending) = state.pending else {
        return;
    };
    let (svc_state, _, _) = context
        .supervisor
        .service_snapshot(pending.service_id)
        .unwrap_or_else(|| fail("agent-status", pending.service_id));
    let running = svc_state == crate::process::ServiceState::Running
        && context.supervisor.pid(pending.service_id) == pending.pid;
    if !running {
        state.pending = None;
        state.expect_ack_service = 0;
        // REL-01: drop only this operation's arm; other
        // operations' late-ack arms stay armed.
        for arm in state.ack_arms.iter_mut() {
            if arm.map(|a| a.task_id) == Some(pending.task_id) {
                *arm = None;
            }
        }
        finalize_pending(
            state,
            pending,
            ConfirmationOutcome::Failed,
            workload_state(svc_state),
            now,
        );
    } else if pending.expired(now) {
        state.pending = None;
        // Keep the ack arm up: a late ack is consumed
        // and counted dropped, never queued to init.
        finalize_pending(
            state,
            pending,
            ConfirmationOutcome::TimedOut,
            WorkloadState::Running,
            now,
        );
    }
}

/// One agent cycle, run on dispatcher passes in the
/// operational scenario. A busy pending slot defers
/// the diagnosis cycle (one spawn/reap operation at a
/// time, as with REC-01 auto-restart); confirmation
/// resolution runs regardless. A steady primary
/// diagnosis is neither recorded nor audited again,
/// but newly skipped denials are audited even then.
#[inline(never)]
pub(super) fn agent_check(context: &mut UnifiedContext) {
    if !context.production || context.validation {
        return;
    }
    let now = exceptions::userpreempt::tick_cell();
    resolve_confirmation(context, now);
    if context.pending.is_some() || agent_state().pending.is_some() {
        // One agent restart in flight: a new diagnosis
        // cycle waits for confirmation resolution (at
        // most AGENT_CONFIRM_TIMEOUT_TICKS) so a second
        // spawn can never overwrite the pending task.
        return;
    }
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
    let cycle = diagnose_cycle(
        &observed,
        &policy,
        &state.agent_restarts,
        &state.last_restart_tick,
        now,
    );
    // FIX-AGT-01: audit skipped denials once per key.
    // Prune keys no longer skipped so a denial that
    // clears and later recurs is audited again.
    let skipped = &cycle.skipped[..cycle.skipped_count];
    for slot in state.recorded_skipped.iter_mut() {
        if let Some(key) = *slot {
            if !skipped.iter().flatten().any(|diag| diag.key() == key) {
                *slot = None;
            }
        }
    }
    for diagnosis in skipped.iter().flatten() {
        let key = diagnosis.key();
        if state.last_key == Some(key)
            || state
                .recorded_skipped
                .iter()
                .flatten()
                .any(|seen| *seen == key)
        {
            continue;
        }
        if let AgentAction::Denied(denial) = diagnosis.action {
            state.denials += 1;
            state.audit.push(
                now,
                AuditKind::PolicyDenied,
                diagnosis.service_id,
                Some(denial),
            );
            record_agent(state, diagnosis, node_health, "denied-skipped", now);
        }
        if let Some(slot) = state
            .recorded_skipped
            .iter_mut()
            .find(|slot| slot.is_none())
        {
            *slot = Some(key);
        }
    }
    let diagnosis = cycle.primary;
    // INT-01: plan before acting. The plan is a pure
    // function of diagnosis + episodic memory; the
    // restart branch below executes only an authorized
    // Execute plan and escalates a failed remedy.
    let plan = plan_for(&diagnosis, &state.memory);
    state.last_plan = Some(plan);
    let key = diagnosis.key();
    if state.last_key == Some(key) {
        return;
    }
    state.last_key = Some(key);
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
            state.memory.record(
                now,
                MemoryKind::Denied,
                diagnosis.service_id,
                diagnosis.cause,
            );
            state.denials += 1;
            state.audit.push(
                now,
                AuditKind::PolicyDenied,
                diagnosis.service_id,
                Some(denial),
            );
            // Remember the key as recorded: if an
            // allowed service later makes this denial a
            // skipped one, it is not audited twice.
            if let Some(slot) = state
                .recorded_skipped
                .iter_mut()
                .find(|slot| slot.is_none())
            {
                *slot = Some(key);
            }
            let task_id = state.next_task_id;
            state.next_task_id += 1;
            let facts = TaskFacts {
                task_id,
                run_id: state.cycles,
                diagnosis,
                started_tick: now,
            };
            state.set_result(
                &facts,
                TaskState::Denied,
                -1,
                Some(denial),
                0,
                diagnosis.state,
                "denied",
                now,
            );
            record_agent(state, &diagnosis, node_health, "denied", now);
        }
        AgentAction::Restart => {
            let id = diagnosis.service_id;
            // INT-01 gate: escalate a remedy memory shows
            // already failed, and atomically preflight
            // every plan step against policy before the
            // side effect. Either refusal is a recorded
            // denial with provenance, never a restart.
            let gate_denial = if plan.decision == PlanDecision::Escalated {
                Some(DenialProvenance {
                    reason: DenialReason::RemedyFailed,
                    capability: zyros_device_model::Capability::ServiceControl,
                    policy_epoch: policy.epoch,
                    policy_hash: policy.hash,
                    presented_epoch: zyros_device_model::AGENT_POLICY_EPOCH,
                })
            } else {
                authorize_plan(&plan, &policy).err()
            };
            if let Some(denial) = gate_denial {
                state.memory.record(
                    now,
                    if denial.reason == DenialReason::RemedyFailed {
                        MemoryKind::Escalated
                    } else {
                        MemoryKind::Denied
                    },
                    id,
                    diagnosis.cause,
                );
                state.denials += 1;
                state
                    .audit
                    .push(now, AuditKind::PolicyDenied, id, Some(denial));
                let task_id = state.next_task_id;
                state.next_task_id += 1;
                let facts = TaskFacts {
                    task_id,
                    run_id: state.cycles,
                    diagnosis,
                    started_tick: now,
                };
                state.set_result(
                    &facts,
                    TaskState::Denied,
                    -1,
                    Some(denial),
                    0,
                    diagnosis.state,
                    if denial.reason == DenialReason::RemedyFailed {
                        "escalated-remedy-failed"
                    } else {
                        "plan-denied"
                    },
                    now,
                );
                record_agent(
                    state,
                    &diagnosis,
                    node_health,
                    if denial.reason == DenialReason::RemedyFailed {
                        "escalated"
                    } else {
                        "plan-denied"
                    },
                    now,
                );
                return;
            }
            let def = Supervisor::def(id).unwrap_or_else(|| fail("agent-def", id));
            match context.supervisor.control(id, ServiceControlOp::Start, now) {
                Ok(_) => {
                    state.audit.push(now, AuditKind::PolicyAllowed, id, None);
                    state.agent_restarts[id as usize] += 1;
                    state.last_restart_tick[id as usize] = now;
                    state.actions += 1;
                    state.expect_ack_service = id;
                    let task_id = state.next_task_id;
                    state.next_task_id += 1;
                    let facts = TaskFacts {
                        task_id,
                        run_id: state.cycles,
                        diagnosis,
                        started_tick: now,
                    };
                    state
                        .memory
                        .record(now, MemoryKind::RestartQueued, id, diagnosis.cause);
                    state.queued_task = Some(facts);
                    state.set_result(
                        &facts,
                        TaskState::Running,
                        0,
                        None,
                        0,
                        diagnosis.state,
                        "restart-queued",
                        0,
                    );
                    record_agent(state, &diagnosis, node_health, "restart-queued", now);
                    context.pending = Some(Pending::Spawn {
                        image: def.image,
                        grants: def.grants,
                        service: id,
                        auto: true,
                    });
                }
                Err(error) => {
                    state.errors += 1;
                    state.audit.push(now, AuditKind::TaskFailed, id, None);
                    let task_id = state.next_task_id;
                    state.next_task_id += 1;
                    let facts = TaskFacts {
                        task_id,
                        run_id: state.cycles,
                        diagnosis,
                        started_tick: now,
                    };
                    state.set_result(
                        &facts,
                        TaskState::Failed,
                        -1,
                        None,
                        0,
                        diagnosis.state,
                        "control-refused",
                        now,
                    );
                    record_agent(state, &diagnosis, node_health, error.as_str(), now);
                }
            }
        }
    }
}

/// A kernel auto-spawn committed. When it is the
/// agent's restart, the task becomes
/// `AwaitingConfirmation` (FIX-AGT-03: spawn success
/// is not recovery success) and ack consumption is
/// armed for services that ack their start to init
/// (net/kill); oksvc confirms by first heartbeat.
#[inline(never)]
pub(super) fn agent_note_spawn_committed(service: u64, pid: u64) {
    let state = agent_state();
    if state.expect_ack_service != service || service == 0 {
        return;
    }
    let Some(facts) = state.queued_task.take() else {
        return;
    };
    let now = exceptions::userpreempt::tick_cell();
    state.pending = Some(PendingConfirmation::new(
        facts.task_id,
        &facts.diagnosis,
        pid,
        facts.started_tick,
        now,
    ));
    state.pending_run_id = facts.run_id;
    state.set_result(
        &facts,
        TaskState::AwaitingConfirmation,
        0,
        None,
        pid,
        WorkloadState::Running,
        "restart-spawned",
        0,
    );
    // REL-02: ack tag from the central service registry.
    let ack_tag = Supervisor::def(service).map(|def| def.ack_tag).unwrap_or(0);
    if ack_tag == 0 {
        state.expect_ack_service = 0;
    } else {
        // REL-01: arm independently; evict oldest if full.
        let arm = AckArm {
            service,
            pid,
            tag: ack_tag,
            task_id: facts.task_id,
        };
        if let Some(slot) = state.ack_arms.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(arm);
        } else {
            state.ack_arms.rotate_left(1);
            state.ack_arms[MAX_ACK_ARMS - 1] = Some(arm);
        }
    }
    record_restart_line("restart-spawned", service, pid, state.audit.written, now);
}

/// A kernel auto-spawn was refused. When it was the
/// agent's restart, the task fails with evidence; the
/// supervisor already marked the service Failed and
/// the agent budget/cooldown bound any retry.
#[inline(never)]
pub(super) fn agent_note_spawn_refused(service: u64) {
    let state = agent_state();
    if state.expect_ack_service != service || service == 0 {
        return;
    }
    state.expect_ack_service = 0;
    let now = exceptions::userpreempt::tick_cell();
    state.errors += 1;
    if let Some(facts) = state.queued_task.take() {
        state.memory.record(
            now,
            MemoryKind::RestartFailed,
            service,
            facts.diagnosis.cause,
        );
        state.set_result(
            &facts,
            TaskState::Failed,
            -1,
            None,
            0,
            WorkloadState::Failed,
            "spawn-refused",
            now,
        );
    }
    state.audit.push(now, AuditKind::TaskFailed, service, None);
    record_restart_line("restart-refused", service, 0, state.audit.written, now);
}

/// Consume the start ack of an agent-restarted
/// service: init did not spawn this incarnation and
/// must not read the ack as operator input or a later
/// reply. The ack confirms the pending task
/// (FIX-AGT-03); a late ack after timeout is consumed
/// and counted dropped.
#[inline(never)]
pub(super) fn agent_ack_consume(pid: u64, tag: u8) -> bool {
    let state = agent_state();
    // REL-01: match this ack to its own operation's arm.
    let Some(slot) = state
        .ack_arms
        .iter()
        .position(|arm| arm.map(|a| a.pid == pid && a.tag == tag).unwrap_or(false))
    else {
        return false;
    };
    let arm = state.ack_arms[slot].take().unwrap();
    let service = arm.service;
    if state.expect_ack_service == service {
        state.expect_ack_service = 0;
    }
    // A late ack for an older task must not finalize a
    // newer pending confirmation.
    if state.pending.map(|p| p.task_id) != Some(arm.task_id) {
        state.dropped += 1;
        let now = exceptions::userpreempt::tick_cell();
        record_restart_line("late-ack", service, pid, state.audit.written, now);
        return true;
    }
    let now = exceptions::userpreempt::tick_cell();
    match state.pending.take() {
        Some(pending) => {
            let outcome = pending
                .confirm(pid, now)
                .unwrap_or(ConfirmationOutcome::Failed);
            if outcome == ConfirmationOutcome::TimedOut {
                state.dropped += 1;
            }
            finalize_pending(state, pending, outcome, WorkloadState::Running, now);
        }
        None => {
            state.dropped += 1;
            record_restart_line("late-ack", service, pid, state.audit.written, now);
        }
    }
    true
}

/// FIX-AGT-03: first heartbeat of an agent-restarted
/// heartbeat service (oksvc) confirms its pending
/// task, exactly like a start ack. Periodic beats
/// after confirmation (or after timeout) are ordinary
/// heartbeats and change nothing here.
#[inline(never)]
pub(super) fn agent_note_heartbeat(service: u64, pid: u64) {
    let state = agent_state();
    let Some(pending) = state.pending else {
        return;
    };
    if pending.service_id != service {
        return;
    }
    let now = exceptions::userpreempt::tick_cell();
    match pending.confirm(pid, now) {
        Some(outcome) => {
            state.pending = None;
            finalize_pending(state, pending, outcome, WorkloadState::Running, now);
        }
        None => {}
    }
}

/// Format the operator `agent` line into the 256-byte
/// node frame, including tracked service pids so init
/// can resync after an agent restart.
#[inline(never)]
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
    line.push(b" task=");
    match state.last_result {
        Some(result) => line.push(result.state.as_str().as_bytes()),
        None => line.push(b"none"),
    }
    line.push(b" errors=");
    line.dec(state.errors);
    // INT-01 operator visibility: latest plan shape,
    // episodic memory depth, registered tool count.
    line.push(b" plan=");
    match state.last_plan {
        Some(plan) => {
            line.push(plan.decision.as_str().as_bytes());
            line.push(b"/");
            line.dec(plan.step_count as u64);
            line.push(b":");
            line.push(plan.rationale.as_str().as_bytes());
        }
        None => line.push(b"none/0"),
    }
    line.push(b" mem=");
    line.dec(state.memory.written);
    line.push(b" tools=");
    line.dec(TOOL_REGISTRY.len() as u64);
    line.push(b"\n");
    line.len
}
