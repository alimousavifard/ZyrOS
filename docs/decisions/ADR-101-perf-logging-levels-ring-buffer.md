# ADR-101: Leveled logging and bounded ring buffer (PERF-03)

Status: PERF-03 accepted: merged to `main` as
`f2f25ad` (34 profiles, version stays `0.2.0`). PERF-01+02 is
accepted: merged to `main` as `3c08cc5`. This package
is based on `3c08cc5` and bundles that acceptance
record (decisions index).

## Context

After PERF-02 the operational boot reached the
operator prompt in 14 dispatches, but still wrote
37,564 trace bytes to get there (production) and
41,385 bytes over a diagnostic shutdown boot
(`docs/PERFORMANCE_BASELINE.md`). The volume was
boot-phase diagnostics (`[STACK-CHECKPOINT]`,
per-zone `[BUDDY-*]`, `[MEM]`, `[PAGING]`, …) and
per-message runtime records (`[RT-IPC-SEND/RECV]`,
`[RT-NET-FRAME]`), each byte polled out of COM1
inline, including on syscall/IPC paths inside the
dispatcher. There were no severity levels: a
production boot paid the full validation trace cost.

## Decision

- **Levels.** `serial::Level` is
  Error < Warn < Info < Debug < Trace. Records are
  classified by their bracketed prefix at the serial
  sink, so all ~4,400 existing call sites keep their
  shape: failures (`[FAIL]`, `*-FAIL`, `[PANIC]`) are
  Error, `[WARN]` Warn, lifecycle/operator records
  (`[INFO]`, `[BOOT]`, `[RT-*]` default) Info,
  stack telemetry (`[STACK]`, `[STACK-CHECKPOINT]`)
  Info — it is a boot contract: the stack checker
  requires `post_allocator_pre_transition` and
  `final_runtime_ready` in every profile —
  per-message/per-frame/per-zone repetition
  (`[RT-IPC-*]`, `[RT-NET-FRAME]`,
  `[BUDDY-ZONE-*]`) Trace, and
  everything else — including unknown future
  prefixes — Debug, so new diagnostics never leak
  into production by default. Console/operator text
  (`write_bytes`) is never classified or suppressed.
- **Scenario cap.** Operational scenarios
  (`zyros_operational`: production + diagnostic) cap
  at Info. Validation (`demo`) and isolated test
  profiles keep full Debug/Trace detail, so exact
  counters and replay checkers are unchanged.
  Suppressed records are counted
  (`log_suppressed_records/bytes` in `[RT-PERF]`),
  never silently dropped from accounting; the
  checker requires positive suppression and zero
  Debug/Trace leakage operationally, and zero
  suppression in validation.
- **Ring buffer.** Emitted bytes enqueue into a
  fixed 4 KiB static ring (`serial::LOG_RING`,
  registered in `docs/resource-workspaces.json`).
  The polled COM1 write happens only in
  `serial::drain()`: at the top of each dispatcher
  loop pass (outside entity execution, so syscall
  and IPC paths only enqueue), on ring-full
  (flush-on-full: no log byte is ever dropped, in
  any scenario), after an Error record completes,
  in the panic handler, and after the terminal
  `[RT-RESULT]` record before any power mechanism.
  Console text shares the ring, preserving relative
  order with log records. `log_ring_drains` is
  reported in `[RT-PERF]`.

## Consequences

Measured locally (QEMU 8.2.2, same method as the
PERF-01 baseline):

| Boot | Before | After | Change |
|---|---:|---:|---:|
| Diagnostic shutdown `trace_bytes` | 41,385 | 4,688 | −89% |
| Diagnostic `console_trace_bytes` | 37,705 | 2,899 | −92% |
| Production `console_trace_bytes` | 37,564 | 2,794 | −93% |

The PERF-cycle target of −80% operational trace
volume is met locally; exact-commit CI is the
acceptance gate. Dispatches to console are unchanged
(14 production / 15 diagnostic). Validation detail
is byte-preserved by construction (Trace cap,
flush-on-full); the local present/no-NIC demo still
reaches the 1024-tick watchdog at the ping/UDP phase
exactly as on the unmodified base — PERF-05 owns
that stabilization. PERF-04 (watchdog deadlines)
measures against the updated baseline next.
