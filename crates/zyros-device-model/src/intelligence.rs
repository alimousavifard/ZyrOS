// SPDX-License-Identifier: MIT OR Apache-2.0
//! INT-01 (ADR-131): the Intelligence Core foundation.
//!
//! A deterministic, allocation-free planner over the
//! existing AGT-01 diagnosis: a goal becomes a bounded
//! plan of registered tools, every step is policy-
//! checked before any side effect runs (atomic
//! preflight), and a bounded episodic memory records
//! what was tried and how it ended so the planner does
//! not repeat a remedy that already failed for the
//! same service and cause. This is deliberately not a
//! language model and claims no learned behavior: the
//! planner is a pure function of (diagnosis, memory,
//! policy), host-tested exhaustively, and the kernel
//! agent executes only the one side-effecting tool
//! (`restart-service`) through the existing supervisor
//! machinery with ack/heartbeat confirmation.
//! A future model may propose goals/plans, but it will
//! propose them into this same registry, memory and
//! policy gate; it never bypasses them.

use crate::{
    evaluate_policy, AgentAction, Capability, DenialProvenance, DenialReason, Diagnosis, Policy,
    PolicyDecision, AGENT_POLICY_EPOCH, AGENT_POLICY_NONCE,
};

/// Bounded plan length. The longest INT-01 plan is
/// observe -> diagnose -> restart -> confirm ->
/// record-evidence (5 steps).
pub const MAX_PLAN_STEPS: usize = 6;
/// Bounded episodic memory: newest events overwrite
/// oldest, `written` makes the loss visible, exactly
/// like the audit ring.
pub const MAX_MEMORY_EVENTS: usize = 32;

/// What the agent is trying to achieve. INT-01 has one
/// goal; new goals append and must plan through the
/// same tool registry and policy gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// Keep desired-running services healthy inside
    /// policy bounds; report, never override, operator
    /// intent.
    MaintainNodeHealth,
}

impl Goal {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MaintainNodeHealth => "maintain-node-health",
        }
    }
}

/// Registered tools. Append-only: a tool id, once
/// published in a plan/audit record, never changes
/// meaning. Only `RestartService` has a side effect;
/// every other tool observes or records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolId {
    ObserveInventory,
    DiagnoseService,
    RestartService,
    ConfirmHealth,
    RecordEvidence,
    ReportOperator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolDescriptor {
    pub id: ToolId,
    pub name: &'static str,
    pub capability: Capability,
    /// True only for tools that mutate the node.
    pub side_effect: bool,
    /// True when completion requires independent
    /// confirmation (ack/heartbeat), not spawn success.
    pub requires_confirmation: bool,
}

/// The tool registry: the complete set of actions the
/// Intelligence Core may plan. A plan naming anything
/// else is invalid and never executes.
pub const TOOL_REGISTRY: [ToolDescriptor; 6] = [
    ToolDescriptor {
        id: ToolId::ObserveInventory,
        name: "observe-inventory",
        capability: Capability::Observe,
        side_effect: false,
        requires_confirmation: false,
    },
    ToolDescriptor {
        id: ToolId::DiagnoseService,
        name: "diagnose-service",
        capability: Capability::Observe,
        side_effect: false,
        requires_confirmation: false,
    },
    ToolDescriptor {
        id: ToolId::RestartService,
        name: "restart-service",
        capability: Capability::ServiceControl,
        side_effect: true,
        requires_confirmation: true,
    },
    ToolDescriptor {
        id: ToolId::ConfirmHealth,
        name: "confirm-health",
        capability: Capability::Observe,
        side_effect: false,
        requires_confirmation: false,
    },
    ToolDescriptor {
        id: ToolId::RecordEvidence,
        name: "record-evidence",
        capability: Capability::Observe,
        side_effect: false,
        requires_confirmation: false,
    },
    ToolDescriptor {
        id: ToolId::ReportOperator,
        name: "report-operator",
        capability: Capability::Observe,
        side_effect: false,
        requires_confirmation: false,
    },
];

pub fn tool_descriptor(id: ToolId) -> Option<ToolDescriptor> {
    TOOL_REGISTRY.iter().find(|tool| tool.id == id).copied()
}

/// One planned tool invocation. `service_id` is 0 for
/// node-wide tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub tool: ToolId,
    pub service_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanDecision {
    /// Policy allows every step; execute in order.
    Execute,
    /// Observe/report only: healthy, degraded under
    /// supervisor recovery, or a denied diagnosis.
    ObserveOnly,
    /// Memory shows this remedy already failed for the
    /// same service+cause; stop and surface to the
    /// operator instead of repeating it.
    Escalated,
}

impl PlanDecision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Execute => "execute",
            Self::ObserveOnly => "observe",
            Self::Escalated => "escalated",
        }
    }
}

/// Why the planner produced this plan: a stable,
/// auditable rationale class, never free text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanRationale {
    Healthy,
    SupervisorRecovering,
    PolicyDenied,
    FirstRemedy,
    /// A previous restart for the same cause was
    /// confirmed, and the service failed again.
    RecurrenceAfterSuccess,
    /// A previous restart for the same cause timed out
    /// or failed unconfirmed.
    RemedyAlreadyFailed,
}

impl PlanRationale {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::SupervisorRecovering => "supervisor-recovering",
            Self::PolicyDenied => "policy-denied",
            Self::FirstRemedy => "first-remedy",
            Self::RecurrenceAfterSuccess => "recurrence-after-success",
            Self::RemedyAlreadyFailed => "remedy-already-failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub goal: Goal,
    pub steps: [Option<PlanStep>; MAX_PLAN_STEPS],
    pub step_count: usize,
    pub decision: PlanDecision,
    pub rationale: PlanRationale,
    /// Service the plan acts on, 0 when node-wide.
    pub service_id: u64,
}

impl Plan {
    const fn new(goal: Goal, decision: PlanDecision, rationale: PlanRationale) -> Self {
        Self {
            goal,
            steps: [None; MAX_PLAN_STEPS],
            step_count: 0,
            decision,
            rationale,
            service_id: 0,
        }
    }
    fn push(&mut self, tool: ToolId, service_id: u64) {
        if self.step_count < MAX_PLAN_STEPS {
            self.steps[self.step_count] = Some(PlanStep { tool, service_id });
            self.step_count += 1;
        }
    }
    pub fn steps(&self) -> impl Iterator<Item = PlanStep> + '_ {
        self.steps[..self.step_count].iter().flatten().copied()
    }
    pub fn side_effect_steps(&self) -> usize {
        self.steps()
            .filter(|step| {
                tool_descriptor(step.tool)
                    .map(|tool| tool.side_effect)
                    .unwrap_or(false)
            })
            .count()
    }
}

/// Structural plan validity, checked before policy and
/// before execution: every step is a registered tool,
/// at most one side-effecting step, a side effect is
/// never first (observe/diagnose precede it), a
/// confirmation-requiring tool is immediately followed
/// by `confirm-health`, and evidence recording, when
/// present, is last. An invalid plan never executes,
/// whoever proposed it.
pub fn validate_plan(plan: &Plan) -> bool {
    if plan.step_count == 0 || plan.step_count > MAX_PLAN_STEPS {
        return false;
    }
    let mut side_effects = 0usize;
    for (index, step) in plan.steps().enumerate() {
        let Some(tool) = tool_descriptor(step.tool) else {
            return false;
        };
        if tool.side_effect {
            side_effects += 1;
            if index == 0 {
                return false;
            }
        }
        if tool.requires_confirmation {
            let next = plan.steps.get(index + 1).copied().flatten();
            if next.map(|step| step.tool) != Some(ToolId::ConfirmHealth) {
                return false;
            }
        }
        if step.tool == ToolId::RecordEvidence && index + 1 != plan.step_count {
            return false;
        }
    }
    side_effects <= 1
        && (plan.decision != PlanDecision::Execute || side_effects == 1)
        && (plan.decision == PlanDecision::Execute || side_effects == 0)
}

/// Atomic policy preflight: every step's capability is
/// evaluated against the policy before any step runs,
/// so a plan can never partially execute and then hit
/// a denial at its side effect. Returns the first
/// denial with provenance.
pub fn authorize_plan(plan: &Plan, policy: &Policy) -> Result<(), DenialProvenance> {
    if !validate_plan(plan) {
        return Err(DenialProvenance {
            reason: DenialReason::NoRule,
            capability: Capability::ServiceControl,
            policy_epoch: policy.epoch,
            policy_hash: policy.hash,
            presented_epoch: AGENT_POLICY_EPOCH,
        });
    }
    for step in plan.steps() {
        let tool = tool_descriptor(step.tool).expect("validated plan");
        if let PolicyDecision::Deny(provenance) = evaluate_policy(
            policy,
            AGENT_POLICY_EPOCH,
            AGENT_POLICY_NONCE,
            tool.capability,
        ) {
            return Err(provenance);
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryKind {
    Diagnosed,
    Denied,
    RestartQueued,
    RestartConfirmed,
    RestartFailed,
    Escalated,
}

impl MemoryKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Diagnosed => "diagnosed",
            Self::Denied => "denied",
            Self::RestartQueued => "restart-queued",
            Self::RestartConfirmed => "restart-confirmed",
            Self::RestartFailed => "restart-failed",
            Self::Escalated => "escalated",
        }
    }
}

/// One episodic memory entry: what happened, to which
/// service, for which diagnosed cause, and when.
/// Causes are the supervisor's static failure-class
/// vocabulary, so entries stay allocation-free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryEvent {
    pub tick: u64,
    pub kind: MemoryKind,
    pub service_id: u64,
    pub cause: &'static str,
}

/// Bounded episodic memory for the agent. In-memory
/// only in INT-01 (a reboot starts empty, like the
/// audit log); persistence is a later, separately
/// reviewed step because remembered authority must
/// never outlive the policy that granted it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentMemory {
    pub events: [Option<MemoryEvent>; MAX_MEMORY_EVENTS],
    pub written: u64,
}

impl Default for AgentMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentMemory {
    pub const fn new() -> Self {
        Self {
            events: [None; MAX_MEMORY_EVENTS],
            written: 0,
        }
    }
    pub fn record(&mut self, tick: u64, kind: MemoryKind, service_id: u64, cause: &'static str) {
        let index = (self.written as usize) % MAX_MEMORY_EVENTS;
        self.events[index] = Some(MemoryEvent {
            tick,
            kind,
            service_id,
            cause,
        });
        self.written = self.written.saturating_add(1);
    }
    pub fn count(&self, kind: MemoryKind, service_id: u64, cause: &str) -> u64 {
        self.events
            .iter()
            .flatten()
            .filter(|event| {
                event.kind == kind && event.service_id == service_id && event.cause == cause
            })
            .count() as u64
    }
    /// True when a restart remedy for this exact
    /// service+cause already ended unconfirmed/timed
    /// out. Repeating a proven-ineffective remedy is
    /// escalated to the operator instead.
    pub fn remedy_failed(&self, service_id: u64, cause: &str) -> bool {
        self.count(MemoryKind::RestartFailed, service_id, cause) > 0
    }
    pub fn remedy_confirmed(&self, service_id: u64, cause: &str) -> bool {
        self.count(MemoryKind::RestartConfirmed, service_id, cause) > 0
    }
    pub fn latest(&self) -> Option<MemoryEvent> {
        if self.written == 0 {
            return None;
        }
        self.events[((self.written - 1) as usize) % MAX_MEMORY_EVENTS]
    }
}

/// The INT-01 planner: a pure function from the
/// AGT-01 diagnosis plus episodic memory to a bounded,
/// registry-only plan. It never widens authority: a
/// restart step appears only when diagnosis already
/// policy-allowed it and memory does not show the
/// remedy failing before; `authorize_plan` then
/// re-checks every step against policy before the
/// kernel executes anything.
#[inline(never)]
pub fn plan_for(diagnosis: &Diagnosis, memory: &AgentMemory) -> Plan {
    let mut plan = Plan::new(
        Goal::MaintainNodeHealth,
        PlanDecision::ObserveOnly,
        PlanRationale::Healthy,
    );
    plan.service_id = diagnosis.service_id;
    plan.push(ToolId::ObserveInventory, 0);
    if diagnosis.service_id == 0 {
        return plan;
    }
    plan.push(ToolId::DiagnoseService, diagnosis.service_id);
    match diagnosis.action {
        AgentAction::None => {
            plan.rationale = PlanRationale::SupervisorRecovering;
            plan.push(ToolId::ReportOperator, diagnosis.service_id);
        }
        AgentAction::Denied(_) => {
            plan.rationale = PlanRationale::PolicyDenied;
            plan.push(ToolId::ReportOperator, diagnosis.service_id);
            plan.push(ToolId::RecordEvidence, diagnosis.service_id);
        }
        AgentAction::Restart => {
            if memory.remedy_failed(diagnosis.service_id, diagnosis.cause) {
                plan.decision = PlanDecision::Escalated;
                plan.rationale = PlanRationale::RemedyAlreadyFailed;
                plan.push(ToolId::ReportOperator, diagnosis.service_id);
                plan.push(ToolId::RecordEvidence, diagnosis.service_id);
            } else {
                plan.decision = PlanDecision::Execute;
                plan.rationale = if memory.remedy_confirmed(diagnosis.service_id, diagnosis.cause) {
                    PlanRationale::RecurrenceAfterSuccess
                } else {
                    PlanRationale::FirstRemedy
                };
                plan.push(ToolId::RestartService, diagnosis.service_id);
                plan.push(ToolId::ConfirmHealth, diagnosis.service_id);
                plan.push(ToolId::RecordEvidence, diagnosis.service_id);
            }
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agent_policy, HealthState, WorkloadState};

    fn diagnosis(action: AgentAction) -> Diagnosis {
        Diagnosis {
            service_id: 4,
            name: "net",
            state: WorkloadState::Failed,
            cause: "killed",
            health: HealthState::Failed,
            generation: 2,
            action,
        }
    }

    #[test]
    fn registry_is_complete_and_single_side_effect() {
        assert_eq!(TOOL_REGISTRY.len(), 6);
        assert_eq!(
            TOOL_REGISTRY.iter().filter(|tool| tool.side_effect).count(),
            1
        );
        for tool in TOOL_REGISTRY {
            assert_eq!(tool_descriptor(tool.id), Some(tool));
            assert!(!tool.name.is_empty());
        }
        let restart = tool_descriptor(ToolId::RestartService).unwrap();
        assert_eq!(restart.capability, Capability::ServiceControl);
        assert!(restart.requires_confirmation);
    }

    #[test]
    fn healthy_plan_is_observe_only() {
        let plan = plan_for(&Diagnosis::healthy(), &AgentMemory::new());
        assert_eq!(plan.decision, PlanDecision::ObserveOnly);
        assert_eq!(plan.step_count, 1);
        assert_eq!(plan.side_effect_steps(), 0);
        assert!(validate_plan(&plan));
        assert!(authorize_plan(&plan, &agent_policy()).is_ok());
    }

    #[test]
    fn restart_plan_is_bounded_ordered_and_authorized() {
        let plan = plan_for(&diagnosis(AgentAction::Restart), &AgentMemory::new());
        assert_eq!(plan.decision, PlanDecision::Execute);
        assert_eq!(plan.rationale, PlanRationale::FirstRemedy);
        let tools: [ToolId; 5] = [
            ToolId::ObserveInventory,
            ToolId::DiagnoseService,
            ToolId::RestartService,
            ToolId::ConfirmHealth,
            ToolId::RecordEvidence,
        ];
        assert_eq!(plan.step_count, tools.len());
        for (step, tool) in plan.steps().zip(tools) {
            assert_eq!(step.tool, tool);
        }
        assert!(validate_plan(&plan));
        assert!(authorize_plan(&plan, &agent_policy()).is_ok());
    }

    #[test]
    fn denied_diagnosis_never_plans_a_side_effect() {
        let policy = agent_policy();
        let denied = crate::diagnose_cycle(&[], &policy, &[], &[], 0);
        assert_eq!(denied.primary.service_id, 0);
        let plan = plan_for(
            &diagnosis(AgentAction::Denied(DenialProvenance {
                reason: DenialReason::OperatorIntent,
                capability: Capability::ServiceControl,
                policy_epoch: policy.epoch,
                policy_hash: policy.hash,
                presented_epoch: AGENT_POLICY_EPOCH,
            })),
            &AgentMemory::new(),
        );
        assert_eq!(plan.decision, PlanDecision::ObserveOnly);
        assert_eq!(plan.rationale, PlanRationale::PolicyDenied);
        assert_eq!(plan.side_effect_steps(), 0);
        assert!(validate_plan(&plan));
    }

    #[test]
    fn failed_remedy_escalates_instead_of_repeating() {
        let mut memory = AgentMemory::new();
        memory.record(100, MemoryKind::RestartQueued, 4, "killed");
        memory.record(700, MemoryKind::RestartFailed, 4, "killed");
        let plan = plan_for(&diagnosis(AgentAction::Restart), &memory);
        assert_eq!(plan.decision, PlanDecision::Escalated);
        assert_eq!(plan.rationale, PlanRationale::RemedyAlreadyFailed);
        assert_eq!(plan.side_effect_steps(), 0);
        assert!(validate_plan(&plan));
        // A different cause is a different remedy.
        let mut other = diagnosis(AgentAction::Restart);
        other.cause = "timeout";
        assert_eq!(plan_for(&other, &memory).decision, PlanDecision::Execute);
    }

    #[test]
    fn confirmed_remedy_recurrence_is_named() {
        let mut memory = AgentMemory::new();
        memory.record(100, MemoryKind::RestartConfirmed, 4, "killed");
        let plan = plan_for(&diagnosis(AgentAction::Restart), &memory);
        assert_eq!(plan.decision, PlanDecision::Execute);
        assert_eq!(plan.rationale, PlanRationale::RecurrenceAfterSuccess);
    }

    #[test]
    fn memory_is_bounded_and_loss_is_visible() {
        let mut memory = AgentMemory::new();
        for tick in 0..(MAX_MEMORY_EVENTS as u64 + 5) {
            memory.record(tick, MemoryKind::Diagnosed, 4, "killed");
        }
        assert_eq!(memory.written, MAX_MEMORY_EVENTS as u64 + 5);
        assert_eq!(
            memory.count(MemoryKind::Diagnosed, 4, "killed"),
            MAX_MEMORY_EVENTS as u64
        );
        assert_eq!(
            memory.latest().map(|event| event.tick),
            Some(MAX_MEMORY_EVENTS as u64 + 4)
        );
    }

    #[test]
    fn authorize_plan_denies_atomically_without_service_control() {
        let plan = plan_for(&diagnosis(AgentAction::Restart), &AgentMemory::new());
        let mut policy = Policy::empty(
            AGENT_POLICY_EPOCH,
            AGENT_POLICY_NONCE,
            crate::content_hash(b"observe-only"),
        );
        policy
            .add_rule(crate::PolicyRule {
                capability: Capability::Observe,
                allow: true,
            })
            .unwrap();
        let denial = authorize_plan(&plan, &policy).unwrap_err();
        assert_eq!(denial.capability, Capability::ServiceControl);
        assert_eq!(denial.reason, DenialReason::NoRule);
    }

    #[test]
    fn invalid_plans_never_validate() {
        // Side effect first.
        let mut plan = Plan::new(
            Goal::MaintainNodeHealth,
            PlanDecision::Execute,
            PlanRationale::FirstRemedy,
        );
        plan.push(ToolId::RestartService, 4);
        plan.push(ToolId::ConfirmHealth, 4);
        assert!(!validate_plan(&plan));
        // Restart without confirmation.
        let mut plan = Plan::new(
            Goal::MaintainNodeHealth,
            PlanDecision::Execute,
            PlanRationale::FirstRemedy,
        );
        plan.push(ToolId::ObserveInventory, 0);
        plan.push(ToolId::RestartService, 4);
        plan.push(ToolId::RecordEvidence, 4);
        assert!(!validate_plan(&plan));
        // Execute with no side effect.
        let mut plan = Plan::new(
            Goal::MaintainNodeHealth,
            PlanDecision::Execute,
            PlanRationale::Healthy,
        );
        plan.push(ToolId::ObserveInventory, 0);
        assert!(!validate_plan(&plan));
    }
}
