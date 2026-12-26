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
- Dispatches per operator command: −25% — PERF-06/07.
- I/O wait: bounded deadline per request — PERF-04.
- Spawn/reap: 1,000 cycles, no retained-frame growth.
- Stability: 1 h mixed activity, no wedge.
