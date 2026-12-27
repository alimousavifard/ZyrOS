# ADR-111: Complete service lifecycle (SVC-01)

Status: SVC-01 accepted: merged to `main` as
`b688f8a` (34 profiles, version `0.2.0`). RES-01 is
accepted: merged to `main` as `36098f6`. This package
was based on `36098f6` and bundled that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-110
status line).

## Context

AD-08 (ADR-106) gave the supervisor a lifecycle:
desired state, `svc_control` (syscall 19, init-only),
operator `svc start|stop|restart net`, dependency
start/stop checks, failure classes and a heartbeat
obligation. Three gaps remained. oksvc, the heartbeat
service, was validation-only: it beat once and exited
0, twice, and never ran in production, so the stall
deadline was never armed operationally. A stop intent
had no deadline: a service that ignored its clean-stop
channel stayed `Stopping` forever. Restart backoff was
a fixed table value, operator commands covered only
netsvc, and shutdown order was a hardcoded reverse
table list in `SYS_POWER`.

## Decision 1: production heartbeat service

oksvc is now the production heartbeat service:
`validation_only=false`, policy `on-failure`,
`max_restarts=3`, base backoff 2 capped at 16,
heartbeat-supervised. The Rust userspace program
(image 8, PERF-10/AD-07) verifies its entry identity
once, then loops: send `[0xb0, pid]` on channel 1,
sleep `HEARTBEAT_PERIOD_TICKS=1024`, repeat. It never
exits 0; a failed send exits 95, a misload 94. The
supervisor heartbeat window is four periods (4096
ticks), so the stall deadline is armed in every
scenario and fires only after four missed periods.
The period/window pair is pinned across the userspace
and kernel constants by a source-audit test
(`tests/test_service_lifecycle.py`).

Heartbeat sends from a heartbeat service are
kernel-consumed: the dispatcher records the heartbeat
and returns the full length without queueing the
message to init (no IPC quota charge, since nothing
is queued). A heartbeat-tagged send from a
non-heartbeat service keeps the STB-02 contained +
delivered path, so a spurious beat is still visible
and counted, never silently swallowed.

Init spawns oksvc before netsvc in production (table
order) and once in the demo supervised phase, leaving
it running; the demo sleeps 64 ticks after the spawn
so the boot heartbeat lands before the exact status
words pin `heartbeats=1`. A boot shorter than one
period sees exactly one beat, which keeps the demo
pins deterministic. The stall check keeps its
existing semantics: a stalled heartbeat service is a
classed halt (`fail()`), not an automatic restart;
that is documented, not widened, in this package.

## Decision 2: graceful-stop timeout and escalation

Each service definition gains `stop_timeout_ticks`
(64 for all five services: comfortably above netsvc's
clean-stop latency, small enough to prove in tests).
`Supervisor::control(op, id, now)` records a stop
deadline when a service enters `Stopping`;
`Supervisor::stop_escalation(now)` fires exactly once
per stop when the deadline passes. The dispatcher
checks escalations on every dispatch pass in both
scenarios, records
`[RT-SVC-STOP-TIMEOUT] svc=.. name=.. pid=..
timeout_ticks=64 class=stop-timeout action=kill`,
and kills the pid through the existing operator-kill
machinery (`mode=stop-timeout`; blocked targets die
immediately, ready targets via `kill_pending`; a
wait-blocked init wakes with status 265). The
termination class stays `operator-stop` /
`operator-restart`: escalation changes the mechanism,
not the recorded intent. Two new `svc-stop-timeout`
halt sites (service domain) cover the impossible
slot-missing case; the error-classification audit
counts move 722 -> 724 sites, 143 -> 144 classes.

oksvc and killsvc have no clean-stop channel, so
their graceful stop is deadline-then-kill by design;
that is the live escalation proof in the demo
(shutdown) and the serial sequence (stop, restart,
shutdown). Netsvc's clean stop is preferred and
normally lands well inside the deadline; escalation
is its backstop. Escalation applies only to services
in `Stopping`: a service that never received a stop
intent is not escalated by this mechanism.

## Decision 3: restart backoff policy

Backoff is exponential with a per-service cap:
`ready = now + min(backoff_ticks << min(restarts,16),
max_backoff_ticks)`, zero when base or cap is zero.
`max_backoff_ticks` is 32 for faultsvc, 16 for
oksvc/netsvc/killsvc, 0 for oncesvc. The exponent is
the restart count at termination; a manual start or
restart resets the budget (AD-08), so an
operator-restart termination waits the base backoff,
while a later failure's exponent includes the manual
respawn. Both behaviours are pinned by host tests,
including the cap at huge restart counts.
`[RT-SVC-START]` appends `max_backoff_ticks=..` and
`stop_timeout_ticks=..` after `tick=..` (append-only
record change; checker regexes updated).

Init sleeps cover the new waits: faultsvc's second
restart now waits 8 ticks (was 4), so the supervised
loop sleeps 4 then 8; the operator fault start sleeps
16 between runs, covering the manual-start backoffs
8 then 16. First-restart backoffs elsewhere are
unchanged base values.

## Decision 4: dependency order enforcement

Restart is now refused with class `dependency`
(errno 16) while a dependent is `Running` or
`Stopping`, exactly like stop. The existing checks
stay: a dependent may start only while its dependency
is `Running`, and a dependency may not stop under a
running dependent. The serial proof starts killsvc,
then shows `svc stop net` and `svc restart net` both
refused classed while killsvc runs, then stops
killsvc and proceeds.

## Decision 5: operator commands for all services

`svc start|stop|restart <fault|ok|once|net|kill>`
parses for every service. Net keeps codes 14/15/16
and its exact AD-08 replies; fault/ok/once/kill take
17..28 in blocks of three. The generic
`OperatorCommand::SvcControl { op, service }` replaces
the net-only variants. Init's generic handler decodes
the code, records the `svc_control` intent first
(classed record either way), then executes: ok spawn
image 8 / stop by escalation wait; kill spawn image 9
with ack check / stop by escalation wait; once spawn
image 1 wait 7; fault three runs wait 270. Non-net
success replies `svc: ok`, refusals `svc: error`.
Fault/once execution is validation-only: in
production `svc_control` refuses them classed (the
serial proof shows `svc stop fault` refused) and init
never spawns them. Their stop/restart execution paths
are unreachable by construction (init always waits
their runs, so they are never running at the operator
phase) and fail closed if somehow reached. Init
tracks running flags/pids for ok and kill alongside
net, updated by every operator start/stop/restart.

The init blob stays one code page: the generic
handler, jump-table dispatch, reply-by-index,
shared spawn/wait/fault-loop/stop-one subroutines and
`rep movsb` template copies factor the new code
without removing any check. Measured: demo blob
4,071 B (25 B spare), production blob 2,845 B.

## Decision 6: shutdown order

`Supervisor::shutdown_order()` computes a generic
reverse-dependency order (dependents before
dependencies, reverse-table tie-break); for the
current table it is `[5,4,3,2,1]`, pinned by a host
test asserting killsvc precedes netsvc. `SYS_POWER`
records its `[RT-POWER-STOP]` steps from this order
instead of a hardcoded list; the quiescence gate is
unchanged. Init's shutdown/reboot path stops tracked
running services in that order before `SYS_POWER`:
killsvc (escalation wait), netsvc (clean stop, or
escalation), oksvc (escalation wait), each recording
its `svc_control` stop intent first so the deadline
is armed. A refused stop skips the wait and the
`SYS_POWER` quiescence gate fails closed if the
service is actually non-terminal (for example a
service that failed into `Backoff` while init was
parked in opcmd; the operator recovers it with
`svc start`).

## Accounting deltas (demo)

oksvc runs once and is stopped at shutdown, so the
demo script totals move by derived deltas, verified
against a live absent-NIC capture and replayed
present-NIC by the checker fixtures: children
32 -> 31, exits 37 -> 36, svc starts 10 -> 9,
restarts 5 -> 4, heartbeats 2 -> 1, ELF loads 5 -> 4,
child exits 25 -> 23, child kills 7 -> 8, operator
kills 3 -> 4, IPC send/recv 95/135 -> 93/133
(heartbeat sends are kernel-consumed, never queued),
init syscalls 169 -> 167, total syscalls 533/487 ->
528/482, resumes+wait+ipc+net 500/454 -> 496/450
(present 357/19/94/26, absent 317/20/113/0),
`[RT-` records 583/537 -> 575/529, console bytes
893/887 -> 896/890 (help line gains `svc`, health
line shortens by one), sleep requested 126 -> 192
(init 46 -> 112), pids after oksvc shift by one
(netsvc 28, operator ELF 29, killsvc 30/31, netsvc
restart 32). The dispatch identity counts sleep
switches (live sleeps 14 + oksvc's one period sleep);
`sleep_switches` joins the snapshot/evidence model
so operational boots with several oksvc incarnations
also satisfy it exactly. Dispatcher context
9,856 -> 9,928 B in the inventory manifest.

## Honest limits

- Stall handling still halts classed; automatic
  restart of a stalled heartbeat service is deferred.
- Automatic respawn while init is parked in opcmd is
  not implemented for a spontaneously failing
  long-running service: the supervisor records the
  restart decision and backoff, but init respawns only
  in its explicit handlers; the operator drives
  recovery with `svc start`/`svc restart`.
- The `status` reply is a static boot-state template,
  as before, not a live per-service query; the
  `health` line is dynamic.
- Fault/once operator execution is validation-only;
  production parses and classed-refuses them.
- Escalation covers only `Stopping` services.
- Present-NIC demo remains the locally known watchdog
  class and is not claimed locally; exact-commit CI
  (34 profiles) is the acceptance gate.

## Evidence (local, this package)

- Host model tests: process 59, unified 29 (plus the
  full MODEL matrix in verification).
- No-NIC validation demo: both boots terminal=clean,
  one heartbeat, shutdown escalation record, checker
  replay OK on the captured logs.
- Serial production: oksvc heartbeat at boot,
  stop/start/restart ok with escalations, fault stop
  refused, kill start, net stop/restart dependency
  refusals, kill stop, status/health, 80-help burst,
  clean shutdown in shutdown order.
- Diagnostic shutdown/reboot controls pass with
  oksvc running operationally.
