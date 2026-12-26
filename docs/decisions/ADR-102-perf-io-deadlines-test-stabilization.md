# ADR-102: I/O deadlines, per-service progress, phase accounting (PERF-04+05)

Status: PERF-04+05 accepted: merged to `main` as
`84e8d6d` (34 profiles, version stays `0.2.0`).
PERF-03 is accepted: merged to `main` as `f2f25ad`.
This package was based on `f2f25ad` and bundled that
acceptance record (decisions index, STATUS,
CHANGELOG).

## Context

The operational progress watchdog (ADR-098, window
8192 ticks) only sees dispatch progress. A stalled
storage request while other entities keep dispatching
was invisible: `io::service` polled the single
outstanding virtio-blk request each dispatcher pass
with no deadline. Likewise a wedged supervised
service was masked by progress elsewhere, and the
validation watchdog terminal record said nothing
about where the demo stalled. Locally the demo hits
the 1024-tick cap while CI passes at ~680 ticks, and
without phase data that gap was guesswork.

## Decision: PERF-04 deadlines and service progress

- **I/O classes and deadlines** (`src/unified.rs`
  host model; the unified guest also compiles in the
  isolated `unified-sched` profile, where
  `crate::runtime` does not exist, so the trackers
  live with the unified model, whose standalone
  host tests cover them): `IoClass::{StoreWrite, StoreFlush,
  StoreStopFlush}` with tick deadlines 2048 / 4096 /
  4096 at the 1 ms tick. A single-sector write
  completes in a few ticks on a healthy device, so
  ~2 s is already orders of magnitude of headroom; a
  flush may wait on the host backing store and gets
  ~4 s, as does the power-stop flush. Both are below
  the 8192-tick progress window, so an I/O stall is
  named as an I/O stall before the generic wedge
  watchdog could fire. In validation the 1024-tick
  cap is the tighter bound and fires first; the
  deadline check still runs there and cannot
  false-trip, since every demo I/O phase completes
  in a handful of ticks.
- **Tracker**: `IoTracker::{begin, complete,
  overdue, note_timeout}` with per-class
  last-success tick and completed counts. Guest
  wiring in `io.rs`: begin on submit (the
  Writing -> Flushing transition completes the write
  and re-begins as `StoreFlush`, so each device
  request is bounded separately), complete on the
  completion poll, and `check_overdue` on every
  dispatcher pass before polling (a request that
  only completes after its deadline has still missed
  its bound). Expiry emits `[RT-IO-TIMEOUT]
  class=.. age_ticks=.. deadline_ticks=..
  last_success_tick=.. seq=..` before the classed
  fail (`store-write-timeout` / `store-flush-timeout`
  / `store-stop-flush-timeout`). The operational
  progress-watchdog check consults it again as a
  backstop.
- **Per-service progress**: `ServiceRuntime` gains
  `last_progress_tick`, updated on `commit_start`,
  `heartbeat` (now tick-threaded) and `terminate`.
  `Supervisor::stalled(now, window)` reports a
  Running **heartbeat** service silent for the
  window, however busy the rest of the node is.
  Non-heartbeat services are never reported: netsvc
  parked in `net_recv` and the console/killsvc
  blocked on IPC legitimately wait on external input
  without bound. Today the only heartbeat service
  is validation-only oksvc, so operationally the
  check is armed but inert until a production
  heartbeat service exists; the guest consults it in
  `progress_watchdog_check` and fails classed
  (`[RT-SVC-STALLED]` + `svc-stalled`).
- **`[RT-PERF]`** gains `io_timeouts=` and
  `io_last_success_tick=`; the checker requires
  `io_timeouts == 0` and a last-success stamp inside
  the boot, and rejects `[RT-IO-TIMEOUT]` /
  `[RT-SVC-STALLED]` in clean logs.

## Decision: PERF-05 phase accounting

- **Milestones** (kernel-visible only, no init-script
  change), in validation-script order:
  `console-ready` (first `opcmd` park, the PERF-01
  snapshot point), `net-first-rx` (first frame
  delivered to the parked `net_recv`),
  `store-write-complete` (flush completion of the
  note write), `shutdown-request` (accepted power
  request). Absent milestones (no NIC, no note)
  keep tick 0.
- **Net wait** is exact: each `net_recv` park adds
  `wake_tick - park_tick` (including kill delivery
  to a parked service), so `kernel_ticks = ticks -
  net_wait_ticks` separates network waiting from
  kernel time.
- **Budgets** (`PHASE_BUDGETS` in `runtime.rs`):
  console 512, net 160, store 160, shutdown 192 —
  summing to exactly the 1024-tick cap, so a script
  inside every budget is inside the cap by
  construction. Console carries the bulk (the whole
  supervision/ELF/IPC script precedes the first
  prompt: tick 429 in the PERF-01 local no-NIC
  baseline, inside a ~680-tick CI boot); net/store
  cover the ping/UDP exchange and write/read-note;
  shutdown covers the final commands and power
  stop. Segment duration is measured from the
  previous recorded milestone.
- **Over-budget is recorded, never a boot failure.**
  The tick cap remains the only hard bound, so
  budgets cannot become a new flake source. The
  checker pins the flag arithmetic
  (`over == duration > budget`), monotonic
  validation milestones, segment sums, exactly one
  `[RT-PHASE]` before `[RT-RESULT]` in every
  production scenario, `net_wait_ticks <= ticks`
  and the kernel/net split. Operationally the first
  frame may precede the first prompt, so only
  console <= shutdown and present milestones <=
  shutdown are pinned there; an operational
  shutdown segment over budget is expected (idle).
- **Watchdog terminal record** (validation tick
  cap) now appends `last_phase=.. last_phase_tick=..
  last_success_tick=.. net_wait_ticks=..
  kernel_ticks=..`, read from context fields in IRQ
  context where the serial write already happened.
  The 1024-tick cap is **not** widened.

## Local vs CI evidence (honest)

Measured locally (QEMU 8.2.2, TCG, this host under
load, load average ~1.8):

- Diagnostic shutdown: `[RT-PHASE] console_tick=11
  shutdown_tick=23 net_wait_ticks=0 ticks=27
  kernel_ticks=27`, `io_timeouts=0
  io_last_success_tick=23`. Reboot: console 12,
  ticks 28. Both pass `check_operational`.
- Serial production (live input, write/read note,
  3 s idle, 80-help burst, shutdown): console 12,
  store-write 43, shutdown 3350, ticks 3353,
  net_wait 0 (no NIC), `io_last_success_tick=3350`,
  shutdown segment over-budget as expected from
  idle. Passes.
- Validation demo, present-NIC and no-NIC: still
  reaches the 1024-tick watchdog locally, as on the
  unmodified base. The new terminal record is the
  point: `last_phase=console-ready
  net_wait_ticks=0 kernel_ticks=1024` in every run,
  with operator-command progress at the cap varying
  widely between runs (5, 9 and 13 of 16 commands).
  So the local stall is **not** network wait — the
  cap is consumed by kernel/compute/serial work
  under slow TCG before the net phase even starts,
  at a rate set by host speed. CI passes at ~680
  ticks. Widening the cap would hide exactly this
  signal, so it stays; PERF-06/07 (dispatch and
  trace cost) are the lever if local demo stability
  is wanted.

## Consequences

- Context growth is registered: the unified
  dispatcher context measured 8,304 -> 8,528 bytes
  (+224: I/O tracker 72, phase tracker 104,
  net-park tick 8, per-service progress 40) in
  `docs/resource-workspaces.json` via the inventory
  script (25 objects, BSS coverage 99.67%).
- Validation `[RT-` record-count pins move
  941/987 -> 942/988 for the one new `[RT-PHASE]`
  record.
- Host tests: I/O deadlines differ and beat the
  progress window; overdue is detected while
  dispatch progress continues; completion records
  last-success per class; phase budgets sum to the
  cap and over-budget flags without failing;
  stalled heartbeat service is detected while
  another service progresses, non-heartbeat services
  are never reported, heartbeat refreshes.
- Exact-commit CI is the acceptance gate; the local
  demo watchdog above is retained as a local
  observation, not a CI claim.
