# ADR-103: Console/IPC batching and scheduler efficiency (PERF-06+07)

Status: PERF-06+07 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). PERF-04+05 is
accepted: merged to `main` as `84e8d6d`. This package
is based on `84e8d6d` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG).

## Context

After PERF-01..05 the dominant per-command cost was
console echo: the dispatcher poll consumed one input
byte per pass and sent it as its own console-out IPC
message, so every typed byte cost a console-service
wake, dispatch, write resume and recv block. The
validation script's 153 injected bytes became 153
echo messages (175 console-out messages total), each
with `[RT-IPC-SEND]` / `[RT-IPC-RECV]` /
`[RT-CONSOLE-OUT]` records. On the scheduler side,
`dispatch_next` shifted the whole FIFO on every
dequeue, `validate` was quadratic in queue length,
`blocked_count` / `all_exited` scanned every entity
on every dispatcher pass, and every tick scanned all
entities for due sleepers even when no sleeper
existed.

## Decision: PERF-06 console/IPC batching

- **Echo batching** (`EchoBatch` in `src/process.rs`,
  host model; guest wiring in
  `execution/unified_guest/console.rs`): the poll
  consumes the whole available input burst (bounded
  at 192 input bytes per pass) and coalesces echo
  bytes into one bounded (128-byte) console-out IPC
  message. Flush points are safe points only: line
  completion (CRLF included in the batch), a full
  batch, the burst bound, or input exhausted -- a
  lone typed byte still echoes immediately, never
  held waiting for more input. The echo byte stream
  is identical and in order (including the backspace
  erase sequence); only message boundaries move. A
  full-batch flush returns from the poll, so the
  bounded console-out queue can never be overrun by
  a pasted burst.
- **IPC wakeup coalescing** (`IpcTable` in
  `src/process.rs`): only a blocked receiver is
  woken. A per-channel `wake_pending` mark records
  an outstanding notification; sends to an
  already-runnable / already-notified receiver (or
  with messages already queued) coalesce into that
  pending wake instead of notifying again, and are
  counted in `wake_coalesced`. FIFO order and
  delivery semantics are unchanged; re-blocking
  re-arms the wake.
- **`[RT-PERF]`** gains `console_echo_batches`,
  `console_echo_bytes`, `ipc_wake_coalesced` and
  `sched_wake_scan_skips`. The checker pins the
  validation echo exactly (17 line batches, 172
  bytes) and requires positive scan skips.
- **Exact-count deltas (validation)**: console-out
  messages 175 -> 39, kernel sends 154 -> 18, IPC
  recv-ok 271 -> 135, resumes+wait/ipc/net blocks
  772 -> 500 (NIC present) and 726 -> 454 (absent),
  total syscalls 805 -> 533 / 759 -> 487, `[RT-`
  records 988 -> 580 / 942 -> 534. Each removed echo
  message removes the console service's write resume
  and recv block; the absent total was confirmed by
  a local no-NIC demo boot (below), the present
  total is absent + the unchanged 46 net
  transitions.

## Decision: PERF-07 scheduler efficiency

All in the unified model (`src/unified.rs`), so the
isolated `unified-sched` profile and the standalone
host tests cover it; semantics (FIFO order,
priority, quantum, wake order, records) are
identical.

- **Ring queue**: dequeue advances a head index
  instead of shifting the FIFO -- O(1) dispatch
  pick. The rare operator-kill of a Ready entity
  compacts the ring in FIFO order.
- **Ready bitmap**: bit `id - 1` set exactly when
  the entity is Ready and queued, maintained by
  enqueue/dequeue/kill and cross-checked by
  `validate`, which is now linear instead of
  quadratic (distinctness follows from the bitmap
  popcount).
- **Incremental counts**: Blocked and live-Exited
  counts are maintained on every transition, so
  `blocked_count` and `all_exited` are O(1) per
  dispatcher pass instead of full entity scans.
- **Next-wake deadline**: the earliest sleep
  deadline is tracked; ticks before it skip the
  sleeper scan entirely (`wake_scan_skips`). A
  stale-early deadline (sleeper killed) costs one
  scan, which recomputes it. Wake-before-decision
  order is unchanged.

## Local evidence (measured, QEMU 8.2.2)

Before = `84e8d6d` base, after = this candidate,
same host and method; count-based only, no
wall-clock claims.

| Boot | Before | After |
|---|---|---|
| Diagnostic shutdown dispatches | 45 | 29 (-36%) |
| Diagnostic shutdown trace bytes | 14,067 | 13,605 |
| Diagnostic reboot dispatches | 40 | 28 (-30%) |
| Diagnostic ticks (shutdown/reboot) | 18 / 18 | 18 / 17 |

Diagnostic shutdown after: 1 echo batch / 10 bytes
for `shutdown\r\n` (was 9 messages), 1 coalesced IPC
wake, 18 sleeper-scan skips (every tick; no
sleepers operationally), minimum final stack
headroom 47,808 B.

Serial production (write/read/net/ping/health, 3 s
idle, late health, 80-help burst, shutdown): passes
with 556 dispatches for 87 operator commands, 87
echo batches / 567 echo bytes, 172 coalesced IPC
wakes, scan skips on every tick. The serial test's
dispatch floor was lowered from >1024 to >400: the
burst that used to need well past 1024 dispatches
under per-byte echo now completes in ~550.

Validation demo, no NIC: **completes locally** for
the first time in the PERF cycle -- 529 ticks, 587
dispatches, console at dispatch 416 / tick 417,
17 echo batches / 172 bytes, 30 coalesced wakes,
518 scan skips, 534 `[RT-` records, transitions
exactly 454. On the base the local demo (present
and no-NIC) reached the 1024-tick watchdog with
`last_phase=console-ready kernel_ticks=1024`
(ADR-102).

Validation demo, present NIC: still reaches the
1024-tick watchdog locally, but the terminal record
now shows `last_phase=net-first-rx` at tick ~485-493
with `kernel_ticks` ~507-512 and the remainder
`net_wait_ticks` -- the remaining local gap is
network wait under slow TCG/slirp, not kernel
dispatch or trace cost. The cap is not widened;
exact-commit CI remains the acceptance gate for the
present-NIC boot.

## Consequences

- Context growth is registered: the unified
  dispatcher context measured 8,528 -> 8,728 bytes
  (+200: echo batch buffer/counters, IPC coalescing
  state, ring/bitmap/count/deadline fields) in
  `docs/resource-workspaces.json` via the inventory
  script (25 objects, BSS coverage 99.67%).
- Host tests: echo batching preserves the exact
  byte stream (17 batches / 172 bytes over the
  injected script, lone-byte flush, split at the
  message bound); IPC wake coalescing wakes once,
  coalesces while runnable, preserves FIFO and
  re-arms on re-block; ring queue/bitmap/blocked
  counts survive wrap-around and a mid-queue kill;
  sleeper scans skip until the deadline, wake
  exactly once, and recover from a killed sleeper.
- Checker and fixture pins move with the exact
  deltas above; negative mutations cover the new
  `[RT-PERF]` fields. No `ci.yml` change.
