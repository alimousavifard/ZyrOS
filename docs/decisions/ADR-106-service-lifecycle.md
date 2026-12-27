# ADR-106: Service lifecycle (AD-08)

Status: AD-08 accepted: merged to `main` as `c3e8767` (exact-commit CI green, 34 profiles)
(34 profiles, version stays `0.2.0`). PERF-10+11 is
accepted: merged to `main` as `4ac936f`. This package
is based on `4ac936f` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG).

## Context

Supervision (NV-05, ADR-090) decided restart policy,
budget and backoff, and PERF-04/11 added per-service
progress and quotas. But lifecycle was implicit: a
service was idle/running/backoff/stopped/failed with
no operator intent, no way for the operator to start,
stop or restart a service cleanly (`kill net` was the
only lever, and it is a kill), no dependency order
beyond table order, no named failure classes, and a
heartbeat service that exited cleanly without beating
counted as success. Shutdown assumed netsvc was
running and stopped it unconditionally.

## Decision

- **Explicit states and desired state**: `ServiceState`
  gains `Stopping` (code 5): operator stop/restart
  requested, service still running, decision recorded
  in the new per-service `desired_running`. The
  termination action follows the recorded intent, so
  a requested stop never restarts and a requested
  restart lands in `Backoff` for the respawn.
- **Operator control**: ABI v0.11 appends
  `svc_control(op, service_id)` (syscall 19, init-only;
  ops start/stop/restart). The supervisor model
  validates and records intent; init executes it with
  the existing spawn/wait/clean-stop machinery. A
  manual start resets the restart budget (the operator,
  not the policy, decided it runs again) and re-arms
  the spawn gate from `Stopped`/`Failed`. Refusals are
  classed (`busy`, `not-running`, `dependency`,
  `policy-never`, `noent`) and change nothing. Every
  outcome is a `[RT-SVC-CONTROL]` record.
- **Operator commands**: `svc start net`,
  `svc stop net`, `svc restart net` (command codes
  14/15/16) control netsvc, the persistent operational
  service, over the clean IPC stop (exit 0), not a
  kill. Replies are exact (`svc stop net: stopped`,
  `svc start net: running`, `svc restart net: running`,
  `svc: error` on refusal). The model control path is
  generic over the table; only netsvc is wired to
  operator commands because it is the only long-running
  operational service today.
- **Dependency order**: `ServiceDef::depends_on` is a
  mask over service ids. A start (first or restart) is
  refused `dependency` unless every dependency is
  Running; an operator stop is refused while a
  dependent is Running/Stopping, so services stop in
  reverse dependency order. killsvc depends on netsvc.
  Table order remains the first-start order.
- **Failure classes**: every termination records a
  `FailureClass` -- `clean-exit`, `nonzero-exit`,
  `killed`, `heartbeat-missing`, `operator-stop`,
  `operator-restart` -- reported as `failure_class=`
  in `[RT-SVC-EXIT]`. Operator intent is never a
  failure; the other three failure classes drive
  restart policy exactly as before.
- **Health/heartbeat policy**: a heartbeat service
  must beat once per run; a clean exit without a
  heartbeat this run is `heartbeat-missing`, a failure.
  `heartbeat_window_ticks` is the per-service stall
  deadline (oksvc 512), winning over the caller's
  progress window in `Supervisor::stalled`.
- **Clean shutdown**: init tracks whether netsvc is
  running and stops it before power only then; an
  operator-stopped netsvc shuts down cleanly with no
  double stop. The power path still records the
  reverse-order stop sequence and refuses while any
  supervised service is not terminal (now including
  `Stopping`).

## Consequences

- The init blob stays inside its one code page: the
  netsvc spawn/ack, sleep and svc-control sequences
  became shared subroutines (the demo blob initially
  overflowed at 4,362 bytes; the refactor also shrinks
  every pre-existing call site).
- Demo accounting is unchanged: the injected script
  carries no svc commands, and `[RT-SVC-EXIT]` only
  appends `failure_class=`.
- The serial production test now exercises the full
  lifecycle live: clean restart, ping again, stop,
  refused second stop, manual start, health, clean
  shutdown.

## Deferred, honestly

- Operator commands for services other than netsvc
  (the model and syscall are generic; init wiring is
  per-service work).
- A production heartbeat service: oksvc remains the
  only heartbeat service and is validation-only, so
  the stall deadline is armed but operationally inert.
- Graceful-stop timeouts: a service that ignores the
  clean stop is bounded by the progress watchdog, not
  by a per-service stop deadline yet.

## Evidence (local)

- Host model: `src/process.rs` standalone, 43 tests
  (4 new AD-08: stop/start/restart lifecycle,
  dependency order and reverse stop, heartbeat-missing
  class, exact command parsing).
- Serial production boot (QEMU 8.2.2): lifecycle
  sequence passes with exact replies and records
  (`failure_class=operator-restart`,
  `failure_class=operator-stop`, one refused control),
  clean shutdown.
- No-NIC validation demo boot passes
  (`test-qemu.sh` normal smoke).
- Exact-commit CI (34 profiles) remains the
  acceptance gate, including the present-NIC demo.
