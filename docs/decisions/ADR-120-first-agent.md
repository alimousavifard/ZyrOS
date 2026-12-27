# ADR-120: First real agent (AGT-01)

Status: AGT-01 implemented locally on `9fcaf51`
(0.3.0 release checkpoint); exact-commit CI is the
acceptance gate. D-01 is accepted (`ee9d121`, released
in 0.3.0 `9fcaf51`).

## Context

The 2026-12-27 external assessment put ZyrOS at about
32% of the agent-native product: kernel/runtime
infrastructure is ahead of intelligence, and no agent
yet checks service health, diagnoses a problem, acts
inside its permissions, and records the result. D-01
(ADR-119) supplied the vocabulary (Node/Device/Health/
Capability/Policy/Task/ExecutionResult/AuditEvent) with
policy/task/audit design-only. AGT-01 makes that layer
live for one bounded job on the one node that exists.

## Decision 1: one bounded agent job, policy-gated

The native agent observes, diagnoses, and may restart
one supervised service. Its authority is exactly
`Capability::Observe` + `Capability::ServiceControl`
inside these bounds, all enforced before any mutation:

- operational scenario only; validation/demo
  accounting stays exact and the agent never runs
  there;
- one cycle every 128 ticks, deferred while a
  spawn/reap operation is pending;
- restart candidates are desired-running services in
  `Failed`, or `Stopped` after a failure;
- never against operator intent: an operator-stopped
  service is diagnosed and the restart is denied
  (`operator-intent`);
- at most 2 agent restarts per service per boot, at
  least 512 ticks apart (`agent-budget` / `cooldown`);
- never while a dependency is down
  (`dependency-down`), never for validation-only
  services, never for never-started services;
- the pure `evaluate_policy` gate (epoch/nonce
  staleness before rules, fail-closed no-rule) decides
  the capability; power is rule-denied, spawn/storage/
  network have no rule and fail closed.

The decision logic (`diagnose`, `agent_policy`) is pure
in `zyros-device-model` and host-tested; the kernel
supplies live observations and executes an allowed
restart through supervisor `control(Start)` (budget
reset is the recorded intent) plus the existing
pending-spawn machinery as a kernel auto-spawn. The
restarted service's start ack is kernel-consumed like
a heartbeat, and init resyncs tracked service pids
from the agent line before lifecycle/power commands,
so kill/stop/shutdown never act on a stale pid.

## Decision 2: observation and audit

Each cycle observes the same native inventory the
`device` command reports (identity, devices, workload
states) plus supervisor health/status facts (desired
state, last failure class, generation, restarts).
Diagnosis priority: restart candidate, then
operator-stopped, then degraded (backoff/stopping,
supervisor-owned recovery, agent waits), then healthy.
A steady diagnosis is recorded once (dedup key), never
per cycle.

Every diagnosis change, denial, allowed restart and
completion emits `[RT-AGENT]` and appends to the
bounded 16-event audit log. Denials carry provenance
(reason, capability, policy epoch/hash, presented
epoch); completions and denials store an
`ExecutionResult` with a per-run evidence manifest
(run id = cycle, policy epoch/hash, accepted/rejected
counts, content hash). The operator `agent` command
(code 35, ABI v0.18 `NODE_OP_AGENT` selector 3, same
256-byte node frame) reports cycles, last
diagnosis/action, audit count/latest event, agent
restart count, and tracked service pids.

Attribution: the policy staleness guard, denial
provenance, and evidence-manifest ideas were flagged
during design review of a technical briefing shared
privately by Joshua Kleinsasser (Sovereign
Intelligence Protocol); see ADR-119. AGT-01 uses them
only in the generic form already recorded there -- no
SIP code, text, or specific mechanism -- and Joshua is
to be credited and asked before anything specific from
SIP is adopted when Fabric/policy work begins.

## Honest limits

- One native node in QEMU; no planner, no model, no
  memory/context, no tool registry, no multi-node
  Fabric, no managed/Linux agent. This is a bounded
  recovery agent, not Intelligence Core.
- The only action is restarting a supervised service
  inside the bounds above. No power, spawn, storage,
  or network authority.
- Audit is an in-memory bounded ring (16 events,
  sequence-visible overwrite), not persisted; the
  evidence hash is FNV-1a content naming, not a
  signature.
- Agent state is its own registered static workspace
  (`agent-state`, 1920 bytes); the dispatcher context
  size is unchanged.

## Evidence

Recorded in `docs/STATUS.md` with the exact local runs;
exact-commit CI (34 profiles) is the acceptance gate.
Guest proof: `scripts/test_agent_guest.py` (operator
stop denial, supervisor budget exhaustion, autonomous
policy-gated restart, audit, clean shutdown).
