# ADR-115: Error recovery completion (REC-01)

Status: REC-01 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). TEST-01..03 is
accepted: merged to `main` as `656fe29`. This package
is based on `656fe29` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-114
status line).

## Context

STB-02 (ADR-109) gave every failure a domain and one
recovery action, and contained four sites. The audit
still showed recoverable failures halting the node: a
stalled heartbeat service was a retained halt
(`svc-stalled`), a device write/flush failure or I/O
deadline expiry halted instead of degrading, a refused
first console line halted, a second blocking net-recv
waiter halted, and a second deferred operator kill
halted. Operator-input, user-process and resource-limit
errors were already classed replies/refusals (FIX-05..08,
RES-01, SVC-01); REC-01 completes the remaining
service/device/storage recovery paths where containment
is provably safe. Kernel-invariant halts stay halts.

## Decision 1: stall auto-restart (heartbeat services)

In the operational scenario, a heartbeat service whose
window expires is no longer a retained halt. The
progress watchdog records `[RT-SVC-STALLED] retained=0
action=restart` plus an `[RT-CONTAINED]` record and
kills the incarnation with failure class
`heartbeat-missing`. The supervisor policy/budget/
backoff decides Restart vs Failed exactly as for an
exit failure: budget exhausted leaves the service
Failed with the node up. The kernel reaps the zombie
itself (`[RT-SVC-AUTO-REAP]`, counted as a wait on
init's behalf so `wait_ok == reaps` identities hold)
and respawns after backoff through the existing
pending-spawn machinery (`[RT-SVC-AUTO-RESTART]`,
`spawn=auto`), without writing init's return register.
A refused auto-respawn marks the service Failed,
records containment, and operator `svc start` recovers
it. Operator intent during auto-restart Backoff wins:
`svc stop` parks Stopped and disarms auto-restart,
`svc restart` disarms it and hands respawn back to
init, manual start disarms it. Init's tracked pid may
lag one incarnation after a kernel respawn, so init
`wait_slot` accepts `-ECHILD` (already kernel-reaped)
in addition to status 265.

Scope is deliberately narrow: only heartbeat services
(oksvc today) in the operational scenario. oksvc has
no ack/clean-stop channel, so kernel-owned recovery
cannot race init lifecycle tracking; netsvc/killsvc
stay init-owned because their ack/clean-stop channels
would race a kernel respawn. Validation/demo lifecycle
is unchanged, preserving the demo pins. There is no
operator stall-injection command yet, so the stall
path is host-model proven (supervisor tests: arm,
budget exhaustion, operator override) and implemented
in the dispatcher, but not yet guest-injected; that
gap is stated, not hidden.

## Decision 2: storage/device I/O degradation

A device error completion, a submit refusal, or an I/O
deadline expiry on a storage request is contained, not
a halt. The head request is abandoned and counted
(`RequestQueue.abandoned`), never completed; the
last-good record is not advanced, so a failed write or
flush is never acknowledged and never becomes the
served note/identity; the DMA bounce frame is not
recycled under a possibly-live transfer. A writable
mount degrades to `ReadOnly` (`[RT-STORE-IO-FAIL]
mount=read-only`, `[RT-CONTAINED]
action=readonly-recovery`); last-good identity/note
keep serving reads and later appends refuse classed
at the mount (`-EPERM`, `mount=read-only`). Recovery
mounts keep their exact Corrupt/UnsupportedVersion
state: a device error never weakens the FIX-02 rule
that corrupt/unsupported storage never auto-replaces
identity. Init wakes with `-EIO` (device/submit/flush
failure) or `-ETIMEDOUT` (deadline expiry); the
existing init note-error path replies `note: error`
and keeps serving. A failed stop-flush still completes
the power stop, recorded degraded
(`class=power-stop-degraded`), so shutdown cannot
wedge on a dead device. Boot-time storage
append/init/audit/DMA halts are retained: bootstrap
has no operator yet to degrade for.

Guest proof: `scripts/test_storage_failures.py` now
asserts contained semantics under blkdebug injection
for both write and flush failure: `note: error`,
mount read-only, last-good empty note still served,
clean shutdown, `store_io_failures=1`, no `[RT-FAIL]`,
no false `[RT-STORE-WRITE]` success record, and the
rejected write leaves the target sector blank.

## Decision 3: remaining contained sites

- First console-line IPC refusal: drop one line,
  classed `console-line`, reject-request, instead of
  halting.
- Second blocking `net_recv` waiter: refuse `-EBUSY`,
  classed `net-recv-park`; the parked waiter keeps
  its wait.
- Second deferred operator kill while one is already
  pending: refuse `-EAGAIN`, classed `kill`. The
  `kill` domain remains Process/terminate-process;
  the contained action taken is the narrower
  reject-request.

Retained halts include invariant/state/accounting/
audit/auth failures, net deliver/wake parked-waiter
state, child slot/state/transition, svc stop-timeout
slot/pending-kill state, boot device/storage setup,
progress-watchdog no-progress, and the tick cap. The
classification audit now pins 722 literal fail sites
in 140 classes and asserts the contained classes no
longer halt.

## Decision 4: ABI append and evidence

ABI appends `EIO = 5` as v0.14 (append-only; crate
`0.14.0`, SDK `Error` is a generic errno wrapper so
no SDK variant change). `store_io_failures` joins
`ProdSnapshot`, `RuntimeEvidence`, the `[RT-RESULT]`
record (after `store_requests`) and the Python
runtime-gate field list. Exact clean/recovery storage
shapes require `store_io_failures == 0`; the degraded
shape requires failures > 0 with bounded
flush/request accounting, and the demo exact-counter
verifier accepts the exact degraded demo shape
(io_failures 1, writes <= 1, flushes 2, submitted
20..=21, note uncommitted) only under fault
injection. No `[RT-PERF]` field was added; contained
events remain auditable through `[RT-CONTAINED]
count=`. Dispatcher context grows 9920 -> 9976 bytes
(supervisor stall/auto/zombie state, storage
io-failure and abandoned counters), registered in the
resource-workspace manifest.

## Consequences and honest limits

- A stalled oksvc recovers without operator action;
  a dead storage device degrades the node to
  read-only instead of halting it. Both were retained
  halts before REC-01.
- Stall auto-restart is not yet guest-injected (no
  operator injection path); auto-respawn refusal,
  budget exhaustion and operator override are
  host-model proven. Storage containment is
  guest-proven for write and flush failure.
- Non-heartbeat service auto-restart remains
  init-owned; boot storage setup halts remain.
- Exact-commit CI (34 profiles) is the gate; local
  evidence is recorded in STATUS.
