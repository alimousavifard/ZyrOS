# Performance baseline (PERF-01)

Count-based baseline for the PERF stabilization cycle
(ADR-100). No wall-clock claims: ticks are the 1 ms
periodic-tick count, dispatches are dispatcher
transitions, trace bytes are COM1 bytes written
(`[RT-PERF]`, emitted once per boot before
`[RT-RESULT]` in every scenario).

## Metrics

| Metric | Source |
|---|---|
| Time to console | `[RT-PERF] console_tick` / `console_dispatches` (first operator prompt) |
| Trace volume to console | `[RT-PERF] console_trace_bytes` |
| Trace volume, whole boot | `[RT-PERF] trace_bytes` (bytes before the record) |
| Dispatches / ticks, whole boot | `[RT-PERF]` / `[RT-RESULT]` |

## Baseline: before vs after PERF-02

Method: diagnostic `shutdown` scenario (scripted
single command, offline NIC, fresh 16 MiB disk),
QEMU 8.2.2 local, same machine. Before = `c56433b`
(no `[RT-PERF]`; trace = serial log bytes). After =
PERF-01+02 candidate.

| Diagnostic shutdown boot | Before | After | Change |
|---|---:|---:|---:|
| Dispatches | 123 | 45 | −63% |
| Ticks | 251 | 24 | −90% |
| Trace bytes (log) | 67,758 | 45,891 | −32% |
| Supervised service starts | 7 | 1 (netsvc) | — |
| Console ready | after full script | dispatch 15, tick 8 | — |

Production `serial` (live input, 3 s idle, 80-help
burst, shutdown): console at dispatch 14 / tick 10,
37,564 trace bytes to console. Validation `demo`
(no-NIC control): console at dispatch 440 /
tick 429, 80,111 trace bytes to console — the
validation script is deliberately retained there.

Remaining trace volume is dominated by boot-phase
records before the runtime (console_trace_bytes
≈ 37.5 KB operationally); PERF-03 owns reducing it.

## After PERF-03 (ADR-101, candidate)

Leveled logging (operational cap Info, validation
full Trace) over a 4 KiB ring buffer drained outside
the dispatcher hot path. Same local method:

| Boot | Before | After | Change |
|---|---:|---:|---:|
| Diagnostic shutdown `trace_bytes` | 41,385 | 4,688 | −89% |
| Diagnostic `console_trace_bytes` | 37,705 | 2,899 | −92% |
| Production `console_trace_bytes` | 37,564 | 2,794 | −93% |

Suppressed Debug/Trace is counted in `[RT-PERF]`
(`log_suppressed_records/bytes`, 372 records /
36,375 bytes on the diagnostic boot); validation
suppresses nothing.

## Targets for the PERF cycle

From the 2026-12-26 review, to be measured against
this baseline (not yet achieved unless stated):

- Boot to console: −30% — achieved by PERF-02
  (dispatches to console now 14-15 operationally).
- Operational trace volume: −80% — achieved by
  PERF-03 locally (−89% diagnostic trace, −93%
  production console trace; candidate pending CI).
- Dispatches per operator command: −25% — achieved
  by PERF-06/07 locally (diagnostic shutdown
  dispatches 45 -> 29, -36%; candidate ADR-103).
- I/O wait: bounded deadline per request — PERF-04
  (done, candidate ADR-102).
- Spawn/reap: 1,000 cycles, no retained-frame growth.
- Stability: 1 h mixed activity, no wedge.

## After PERF-04+05 (ADR-102, candidate)

Storage I/O carries per-class tick deadlines (write
2048, flush/stop-flush 4096, below the 8192 progress
window); `[RT-PERF]` reports `io_timeouts` (required
0) and `io_last_success_tick`. One `[RT-PHASE]`
record per boot reports milestone ticks
(console-ready, net-first-rx, store-write-complete,
shutdown-request), segment durations against budgets
summing to the 1024-tick validation cap
(512/160/160/192, over-budget recorded, never a
failure), exact `net_wait_ticks` (summed `net_recv`
park intervals) and `kernel_ticks = ticks -
net_wait_ticks`.

Local QEMU 8.2.2 evidence: diagnostic shutdown
console tick 11, shutdown 23, ticks 27, net_wait 0,
io_last_success 23; serial production console 12,
store-write 43, ticks 3353 including 3 s idle,
net_wait 0 (no NIC). The local validation demo
(present-NIC and no-NIC) still reaches the tick cap
as on the base, but the watchdog record now proves
why: `last_phase=console-ready net_wait_ticks=0
kernel_ticks=1024` — host TCG speed, not network
wait; CI passes at ~680 ticks. The cap is not
widened.

## After PERF-06+07 (ADR-103, candidate)

Console echo batches per input burst, IPC wake
coalescing, ring queue + ready bitmap + incremental
counts + next-wake sleeper-scan skip. Same local
method, before = `84e8d6d`:

| Boot | Before | After | Change |
|---|---:|---:|---:|
| Diagnostic shutdown dispatches | 45 | 29 | -36% |
| Diagnostic reboot dispatches | 40 | 28 | -30% |
| Diagnostic shutdown trace bytes | 14,067 | 13,605 | -3% |
| Validation console-out messages | 175 | 39 | -78% |
| Validation transitions (present) | 772 | 500 | -35% |

Serial production: 556 dispatches for 87 commands,
87 echo batches / 567 bytes, 172 coalesced wakes.
No-NIC validation demo completes locally (529
ticks, 587 dispatches); present-NIC still reaches
the local cap at the net phase (`kernel_ticks`
~510, remainder net wait), so no present-NIC local
total is claimed.

## After PERF-08+09 (ADR-104, candidate)

Exact spawn zero set (root/stack/exact-cover ELF
pages skip redundant pre-zeroing), cached ELF page
accounting with one-pass page plan, page-chunk user
copies, frame-reuse counters, batch RX harvest into
held DMA buffers with direct delivery, TX reap skip.
Same local method, before = `1266df5`:

| Boot | Before | After |
|---|---:|---:|
| Diagnostic spawn zeroing (20 frames) | 81,920 B | 40,960 B |
| Validation spawn zeroing (326 frames) | 1,335,296 B | 663,552 B |
| Validation frames freed / claimed | — | 326 / 326 |
| RX ring init notifies | 8 | 1 |

Slirp ping: replies 4/4, `net_rx_polls=6`,
`net_rx_harvested=5`, held depth 1 (peer answers
singly; no burst claim), `tx_reap_skips=548`.
No-NIC validation demo completes locally;
present-NIC still reaches the local cap at the net
phase as on the base, so no present-NIC local total
is claimed.

## PERF-12 regression gate (ADR-117)

`scripts/perf_gate.py` parses `[RT-PERF]`/`[RT-PHASE]`
from one boot log and fails loudly when a gated metric
exceeds `docs/perf-baseline.json`. Calibrated
2026-12-27 on local QEMU 8.2.2, three runs per
scenario: validation (no-NIC demo) dispatches 573-574,
console dispatches 398-399, trace bytes 98,610 exact,
ticks 602-607; production (serial script) dispatches
729 exact, console dispatches 18 exact, trace bytes
47,726 exact, console tick 10-12. Count metrics carry
~10% headroom (ring drains ~25%); tick metrics gate
only at the PERF-05 phase budgets / 1024 tick cap / a
generous production console bound, and production
total ticks are not gated (scripted idle dominates).
Local/manual until CI wiring; recalibrate on the CI
runner class first (ADR-117).
