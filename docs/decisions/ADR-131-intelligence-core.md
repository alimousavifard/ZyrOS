# ADR-131: Intelligence Core foundation — planner, memory, tool registry (INT-01)

Status: proposed (local; acceptance after exact-commit CI)

## Context

AGT-01 (ADR-120) gave the node a real but narrow
agent: observe, diagnose, restart one service inside
policy, audit. FIX-AGT-01..04 (ADR-125) made its
decisions correct and confirmed. What it lacked is
the Intelligence Core shape the product vision
requires: an explicit goal, a plan composed of
registered tools, memory of what was tried, and a
policy gate that authorizes the whole plan before
any side effect. Without that shape, every future
capability (a model proposing actions, Fabric
workloads, operator goals) would bolt onto ad-hoc
agent code. NET-03 (ADR-130, accepted `dec5443`)
completed the network configuration set; INT-01 is
the next quality-and-completion step, on the
intelligence pillar rather than the kernel pillar.

## Decision

- New pure module
  `crates/zyros-device-model/src/intelligence.rs`
  (allocation-free, `no_std`, host-tested):
  - `Goal::MaintainNodeHealth` — the one INT-01
    goal; new goals append and plan through the
    same registry and gate.
  - Tool registry: six registered tools
    (`observe-inventory`, `diagnose-service`,
    `restart-service`, `confirm-health`,
    `record-evidence`, `report-operator`), each
    with capability, side-effect flag and
    confirmation requirement. Only
    `restart-service` mutates the node, and it
    requires independent confirmation.
  - Planner: `plan_for(diagnosis, memory)` is a
    pure function producing a bounded plan
    (max 6 steps; the restart plan is
    observe -> diagnose -> restart -> confirm ->
    record-evidence) with a stable rationale class
    (`healthy`, `supervisor-recovering`,
    `policy-denied`, `first-remedy`,
    `recurrence-after-success`,
    `remedy-already-failed`).
  - Plan validation: registered tools only, at
    most one side-effecting step, never first,
    confirmation immediately after a
    confirmation-requiring tool, evidence last,
    `Execute` iff exactly one side effect.
  - Atomic policy preflight: `authorize_plan`
    evaluates every step's capability against the
    agent policy before anything runs, so a plan
    can never partially execute and then hit a
    denial at its side effect.
  - Episodic memory: bounded 32-event ring
    (diagnosed/denied/restart-queued/confirmed/
    failed/escalated, service + cause + tick),
    loss visible via `written`, like the audit
    ring. In-memory only; persistence is a later,
    separately reviewed step.
- Memory changes behavior, quality first: if a
  restart remedy already failed (timed out or
  unconfirmed) for the same service and cause, the
  planner escalates — observe/report/evidence only,
  denial reason `remedy-failed` (appended
  `DenialReason::RemedyFailed`) with provenance —
  instead of repeating a proven-ineffective remedy.
  A recurrence after a confirmed remedy is allowed
  and named `recurrence-after-success`. Budget,
  cooldown, dependency and operator-intent bounds
  from AGT-01/FIX-AGT are unchanged.
- Kernel integration (`unified_guest/agent.rs`):
  every new diagnosis is planned before acting;
  the restart branch executes only an authorized
  `Execute` plan through the existing supervisor
  control + pending-spawn + ack/heartbeat
  confirmation machinery. Denials, queueing,
  confirmation, failure and escalation are recorded
  in episodic memory. `[RT-AGENT]` records gain
  `plan=<decision>/<steps> why=<rationale> mem=<n>`;
  the operator `agent` line gains
  `plan=<decision>/<steps>:<rationale> mem=<n>
  tools=6`. No ABI change (v0.20), no new operator
  command, no new authority: the agent still cannot
  power, spawn arbitrary images, or touch
  storage/network.
- AGENT static grows 3256 -> 4664 bytes (memory
  ring + last plan); `docs/resource-workspaces.json`
  updated. Stack headroom measured in the guest
  proof log.

## Honest limits

- This is a deterministic planner, not a language
  model: no model gateway, no learned behavior, no
  natural-language goals. A future model proposes
  into this registry/memory/gate; it never bypasses
  them. That integration is a later package.
- One goal, one side-effecting tool, one pending
  confirmation (unchanged). Memory and audit are
  in-memory only and reset on reboot.
- Escalation surfaces to the operator line and
  audit; there is no operator approval flow yet to
  override an escalation in-band (restarting the
  service manually with `svc start` remains the
  operator's path, and operator intent still wins).

## Verification

- Device-model host tests: 27 unit (9 new INT-01:
  registry shape, healthy/restart/denied plans,
  failed-remedy escalation, recurrence naming,
  memory bound/loss visibility, atomic preflight
  denial, invalid-plan rejection) + 3 fabric-udp.
- Guest proof `scripts/test_agent_guest.py`
  extended: operator-intent denial plans
  `observe/4 why=policy-denied`; autonomous restart
  plans `execute/5 why=first-remedy`, completes
  only after ack confirmation, operator line shows
  `plan=... mem=3 tools=6`; clean shutdown.
- Cross-layer contract test pins planner/memory/
  registry across model and kernel layers.
