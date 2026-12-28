# ADR-125: Agent reliability fixes — skip denied, dedup key, confirmed completion, real evidence (FIX-AGT-01..04)

Status: FIX-AGT-01..04 accepted on main
`818bc3c` after exact-commit CI green (PR #69).

## Context

External review of `7d56429` (0.4.0) reproduced
three agent defects and found a fourth by code
inspection. First, `diagnose()` returned the first
restart candidate even when policy denied it, so a
budget-exhausted service blocked agent recovery of
every other failed service indefinitely. Second,
`Diagnosis::key()` packed service/state/action/
generation into a `u64` and omitted the failure
cause and health, so a cause change at the same
generation was silently deduped out of the log and
audit. Third, `agent_note_spawn_committed()` recorded
`TaskState::Completed` at spawn, before the service
proved it was actually up. Fourth, evidence manifest
hashes were `content_hash` of constant outcome
strings (`zyros-agent-denied` /
`zyros-agent-restarted`) with hard-zero
dropped/errors, so the manifest named the outcome
class, not the operation.

## Decision

### FIX-AGT-01: skip denied, recover allowed

- `diagnose_cycle()` evaluates every restart
  candidate. The primary diagnosis is the first
  candidate policy allows (at most one restart per
  cycle; a second allowed candidate is primary next
  cycle, and a repeatedly failing service exhausts
  budget/cooldown and stops blocking the table, so
  no rotation state is needed). Denied candidates
  and operator-stopped services are returned as
  `skipped` (bounded by `MAX_SKIPPED_DIAGNOSES`) and
  the kernel audits each once per diagnosis key
  (`detail=denied-skipped`), pruning keys that clear
  so a recurring denial is audited again. Only when
  nothing is allowed does the first denied diagnosis
  become primary, preserving the previous operator
  surface. `diagnose()` remains as the primary-only
  wrapper.

### FIX-AGT-02: structured diagnosis key

- `Diagnosis` carries its `generation`, and
  `Diagnosis::key()` returns a `DiagnosisKey` struct:
  service, generation, state, health, cause and the
  full action including denial provenance (reason,
  policy epoch and hash). A changed cause, health or
  deciding policy is a new diagnosis and is recorded;
  an identical diagnosis still dedups exactly.

### FIX-AGT-03: completion only after confirmation

- Task states append `AwaitingConfirmation` and
  `TimedOut`. A queued restart is `Running`, a
  committed spawn is `AwaitingConfirmation`, and
  `Completed` is recorded only when the spawned
  incarnation confirms: start ack for net/kill
  (kernel-consumed as before) or first heartbeat for
  ok (hooked in `record_svc_heartbeat`), from the
  spawned pid inside `AGENT_CONFIRM_TIMEOUT_TICKS`
  (512 ticks from spawn commit; pure
  `PendingConfirmation` state machine in the device
  model, host-tested).
- Timeout, spawn refusal, control refusal and
  exit/stop before confirmation finalize the task
  `TimedOut`/`Failed` with evidence and an audit
  `TaskFailed`; the agent never kills the service
  for timing out, only the recorded outcome fails
  closed. The ack arm stays up after a timeout so a
  late ack is consumed and counted dropped, never
  queued to init. Confirmation resolution runs on
  every dispatcher pass, not only agent cycles.

### FIX-AGT-04: evidence manifest over real data

- `EvidenceManifest` records run/task/service ids,
  diagnosed generation, spawned pid, previous and
  final state, cause, decision class, denial reason,
  started/completed ticks, policy epoch/hash and the
  live accepted/rejected/dropped/errors counters
  (dropped includes audit-ring overwrites and late
  acks; errors counts control/spawn refusals,
  timeouts and unconfirmed exits). `sealed()` sets
  `manifest_hash` to `content_hash` over the
  canonical encoding of every other field. Skipped
  denials carry provenance in the audit log; the
  manifest-bearing result remains the primary task.
  The hash is content naming, not a signature.

### Records and operator surface

- New `[RT-AGENT]` records: `detail=denied-skipped`,
  `action=restart-spawned` (awaiting confirmation),
  `action=restart-timed-out`,
  `action=restart-unconfirmed`, `action=late-ack`.
  `action=restarted` now means ack/heartbeat
  confirmed. The operator `agent` line appends
  `task=<state> errors=<n>` after the pid fields init
  resync parses. Agent static state grows
  1920 -> 3112 bytes (structured keys, skipped-key
  set, pending confirmation, wider manifest);
  registry updated.

## Verification

- Device-model host tests: skip budget-exhausted,
  skip cooldown, independent recovery with
  dependency/operator skips, one restart per cycle,
  key tracks cause/health/generation/policy,
  confirmation window (foreign pid, late signal),
  manifest hash sensitivity to every real field.
- Guest proof `scripts/test_agent_guest.py` requires
  `restart-spawned` before ack-confirmed `restarted`
  and `task=completed` on the operator line.
- Exact-commit CI (34 profiles) is the gate; the
  guest proof is local/manual until CI wiring.

## Limits

- One pending confirmation at a time (one agent
  restart in flight, as before); a late ack from an
  incarnation replaced before it acked can still
  reach init if a newer restart re-armed the ack
  slot with a different pid.
- Confirmation proves the service started and
  acked/beat once, not that it stays healthy; stall
  detection remains the supervisor heartbeat window.
- Audit/manifest remain in-memory; no persistence,
  planner, model or tool registry is added.
