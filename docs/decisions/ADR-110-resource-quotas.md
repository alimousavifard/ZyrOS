# ADR-110: Complete resource quotas (RES-01)

Status: RES-01 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). STB-01+02 is
accepted: merged to `main` as `ac7f0bd`. This package
is based on `ac7f0bd` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-109
status line).

## Context

PERF-11 (ADR-105) bounded two resources per service:
the exact frame claim at spawn and the number of IPC
messages a service may hold queued. The IPC accounting
was keyed by sender pid, so a restarted service (new
pid) started with a clean quota while its previous
generation's messages were still queued. Everything
else was bounded only globally or not at all: a service
could burn every tick, init could write the note in a
tight loop, netsvc could flood the frame pipe, init
could fill the process table with children, and kernel
logging was bounded by level (PERF-03) but not by rate.
RES-01 completes the quota set with one model, one
window discipline and classed refusals throughout.

## Decision: one model, fixed epoch windows

`src/quotas.rs` is the pure host model, declared from
`process.rs` with `#[path]` and re-exported (the
PERF-10 trackers pattern), so the existing
`MODEL=src/process.rs` host steps and the
timer-lifecycle inclusion cover it with no `ci.yml`
change. Every rate quota is a fixed epoch window
(`epoch = now / window_ticks`, 1 tick = 1 ms): usage
resets when the epoch changes, a request larger than
the whole limit always refuses, and admission is
all-or-nothing (a refusal consumes nothing except its
reject counter). Fixed windows admit at most twice the
limit across an epoch boundary; the limits below
already absorb that burst. Principals are stable
service identities (`ServiceKey`: service id +
supervisor generation), never pids: supervised
services use their table id, init (100) and the
console service (101) are the reserved critical
principals, unsupervised children key on their entity
slot (`1000 + slot`).

| quota | window | limit | refusal |
|---|---|---|---|
| CPU per service | 256 ticks | 128 ticks (netsvc 192) | throttle: no dispatch until window reset, never kill |
| IPC queued per service | — | table `ipc_quota` (unchanged values) | `-EAGAIN`, counted |
| Storage note writes | 1024 ticks | 32 requests and 2048 bytes | `-EAGAIN` `class=quota-storage` |
| Storage note reads | 1024 ticks | 128 requests | `-EAGAIN` `class=quota-storage` |
| Net packets, per direction | 256 ticks | 256 packets | TX `-EAGAIN`, RX classed drop, `class=quota-net` |
| Children per parent | — | 7 concurrent unreaped | `-EAGAIN` `class=quota-child`, zero frames |
| Kernel log records (overall) | 1024 ticks | 16384 non-Error records | drop + counter, Error never dropped |
| Console-service output | 1024 ticks | 4096 messages | drop + counter, full length reported |

Quota class strings (`quota-cpu`, `quota-storage`,
`quota-net`, `quota-child`, `quota-log`) classify as
the STB-02 `resource` domain (reject-request) by the
existing `quota-` prefix rule; no new `fail()` site is
added and the ADR-109 audit counts are unchanged.

## Decision: CPU budget throttles, never kills

The timer path charges each tick to the interrupted
user entity's principal. `ServiceDef::cpu_budget_ticks`
carries the per-service budget (128, netsvc 192
because it also runs the protocol stack for operator
ping/UDP bursts; unsupervised children get the 128
default). The dispatcher scans the ready queue in FIFO
order and dispatches the first eligible entity
(`UnifiedTable::dispatch_entity`, order-preserving for
everyone else); throttled entities stay Ready in place
and skipped dispatches are counted. When every queued
entity is throttled the dispatcher throttle-idles on
the kernel root (`begin_throttle_idle`, ordinary idle
tick classification) until the window resets — at most
256 ticks, far inside the 8192-tick progress watchdog
— instead of spinning with interrupts clear, which
would freeze the tick the window depends on. Init, the
console service and kernel workers are critical:
accounted, never throttled, so the operator path and
shutdown always make progress. A restart inside one
window inherits the window usage: generation is
attribution, not a fresh budget.

## Decision: IPC accounting by service + generation

`IpcMessage` gains `service` and `generation`
attribution beside the sender pid (records keep the
pid). `Supervisor::generation` is the start count and
`service_key_of_pid` resolves the running identity.
`send_with_quota` now counts queued messages by
service id summed over all generations
(`queued_by_service`; `queued_by_key` is the exact
pair): a restarted service inherits its previous
generation's queued messages against its quota until
they drain or are discarded on receiver claim, so
restart is not an evasion path. Console-write and
kernel sends carry attribution too (init/console and
kernel principals). Quota values are unchanged.

## Decision: storage, net, child and log boundaries

- **Storage**: note writes charge request and byte
  counters atomically (peek both, charge both) after
  the FIX-02 mount check, so a recovery refusal stays
  classed by mount state and a quota refusal writes
  nothing. Reads charge the request counter. Only init
  may call `store` today, so the counters are keyed to
  the init principal in the per-service shape a future
  storage service inherits. The power-stop flush is
  exempt: shutdown is never quota-refused.
- **Net**: TX charges after copyin (an `-EFAULT` is
  never charged) and refuses `-EAGAIN` transmitting
  nothing; RX drops classed, joins the device drop
  counter, and wakes netsvc with the `-EAGAIN` it
  already handles as a deadline, with the held DMA
  buffer consumed/reposted so pool accounting stays
  exact. Operator ping/UDP run inside netsvc, so these
  are the operator quotas too. The pre-dispatch ARP
  self-test is exempt (kernel probe, one frame each
  way, already exactly accounted).
- **Child**: the spawn syscall checks the child quota
  before recording the pending spawn and before any
  frame claim, so refusal is transactional by
  construction and FIX-03 rollback is preserved. The
  bound is 7 concurrent unreaped children (zombies
  count until reaped), the current geometry maximum
  (8-entry table minus init): the demo cap proof spawns
  exactly 7 and its eighth attempt is now the
  guest-visible `class=quota-child` refusal, counted
  exactly once in validation `[RT-PERF]` and in the
  `[RT-` record total. As a per-parent policy bound it
  stays 7 if the table grows; the named refusal is the
  quota, not table exhaustion discovered at commit.
- **Log**: the serial layer bounds bracketed non-Error
  records per window beyond the PERF-03 level cap;
  level-suppressed records do not consume quota, Error
  records are never dropped, and drops are counted
  separately from level suppression. The window tick is
  fed by the dispatcher/timer path (`serial::note_tick`)
  so the serial layer needs no tick-source dependency
  in profiles without the runtime; the duplicated
  constants are pinned equal to the model by a
  source-audit test. Per-service, console-service
  output messages are bounded in the write syscall;
  a drop reports the full length so the console
  service (which faults on a short write) stays alive.

## Accounting

`[RT-PERF]` appends nine fields after `tx_reap_skips`
(append-only): `quota_cpu_ticks`,
`quota_cpu_throttled_skips`, `quota_cpu_throttle_idles`,
`quota_ipc_rejects`, `quota_storage_rejects`,
`quota_net_tx_rejects`, `quota_net_rx_drops`,
`quota_child_rejects`, `quota_log_drops`. The runtime
checker requires charged CPU ticks in `1..=ticks`,
every reject/drop counter zero in a clean boot except
exactly one validation `quota_child_rejects` (the cap
proof above).
Dispatcher context grows 8,992 -> 9,856 B (quota state
plus IPC attribution), registered in the inventory
manifest. No ABI change (ABI v0.11 freeze intact: every
refusal reuses an existing errno), no `ci.yml` change,
34 profiles, version stays `0.2.0`.

## Honest limits

Enforcement at the bound is proven by host tests
(CPU throttle/reset/critical/generation, IPC
cross-restart, storage atomicity, net per-direction,
child bound over the spawn table, log drop, dispatcher
skip/throttle-idle) plus the guest wiring at every
boundary, and one guest-visible refusal runs in every
demo boot: the cap proof's eighth spawn is refused
`class=quota-child` with zero frames claimed. The
other quotas are deliberately generous so clean boots
report zero rejects for them; forcing those refusals
would mean changing the init script and its exact
syscall accounting, which this package does not do, so
their first live refusals will be observed in
operation, counted and classed, not in CI.
CPU accounting charges timer ticks only; a
syscall-bound loop is charged when ticks land while it
runs, which the 4-tick quantum bounds. Fixed windows
allow a 2x burst across an epoch boundary, documented
above. Storage quota keying is init-only until a
storage service exists.

## Evidence (local, QEMU 8.2.2)

- All 14 unique `MODEL=` host steps standalone pass
  (rustfmt check + `rustc --edition 2021 --test
  -D warnings` + execute), including the
  timer-lifecycle inclusion (197 tests), `process`
  (56, +3 RES-01 and the quota model tests) and
  `unified` (29, +2 dispatch/throttle-idle); layout
  and PM-clock host steps pass too.
- Python: 807 tests OK (5 new quota source-audit
  tests; runtime-gate fixtures updated centrally for
  the appended `[RT-PERF]` fields, the one
  quota-child record and the `[RT-` totals).
  Metadata and Rustfmt checks pass.
- Serial production passes (ticks 3146, dispatches
  615, `quota_cpu_ticks=108`, every quota reject/drop
  counter zero). No-NIC demo telemetry boot passes
  (ticks 522, `quota_cpu_ticks=333`,
  `quota_child_rejects=1` from the cap proof, all
  other quota counters zero); storage write/flush
  failure fixtures pass. Min bootstrap stack headroom
  46,352 B (gate >= 32,768). Context 8,992 -> 9,856 B
  verified in the workspace inventory.
- Isolated `unified-sched`, `user-process`,
  `kernel-sched-policy` and `user-preempt` kernels
  build. Exact-commit CI (34 profiles) is the
  acceptance gate; the full isolated profile set,
  present-NIC demo and long wall-clock suite runs were
  not run locally.
