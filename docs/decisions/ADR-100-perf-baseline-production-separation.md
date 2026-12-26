# ADR-100: Performance baseline and full Production/Validation separation (PERF-01+02)

Status: PERF-01+02 accepted, merged to `main` as
`3c08cc5` (34 profiles, version stays `0.2.0`). AD-07 is accepted:
PR #38, merged to `main` as `94b9e65`; documentation
harmonization PR #39 merged as `f85e928`, then
`c56433b` dropped the COMMIT_INFO log dump. This
package is based on `c56433b` and bundles that
acceptance record (decisions index).

## Context

AD-05+06 (ADR-098) separated the scenario classes —
operational boots run no kernel test workers and no
tick/dispatch cap — but the embedded init script was
still shared verbatim. A production boot therefore
ran the whole validation script before reaching the
operator prompt: error probes (`-EPIPE`, `-EFAULT`,
`-ENOSYS`, net `-EPERM`), a 24M-iteration compute
loop, sleep/yield proofs, spawn/wait/cap proofs, IPC
scenarios, malformed-ELF and over-quota ELF rejects,
the Rust hello proof, and the faultsvc/oksvc/oncesvc
supervised phase with intentional crashes and
restarts. That is test load, trace volume and failure
surface in the operational path, and it delayed the
first operator command by hundreds of dispatches.

There was also no performance baseline: dispatch and
trace totals existed only inside the exact-counter
validation record, with no time-to-console measure
and no recorded before/after for optimization work
(PERF-03..05 next).

## Decision

- **PERF-01 light baseline counters.** The serial
  driver counts every COM1 byte written
  (`serial::bytes_written`). At the first operator
  prompt (init's first `opcmd` park) the dispatcher
  snapshots tick, dispatches and trace bytes. One
  `[RT-PERF]` record before `[RT-RESULT]` reports
  `mode`, `console_tick`, `console_dispatches`,
  `console_trace_bytes`, `trace_bytes`, `dispatches`
  and `ticks` in every scenario. Count-based only:
  ticks are the 1 ms periodic tick count, never a
  wall-clock claim. `scripts/check_runtime_gate.py`
  requires exactly one consistent record in both the
  validation replay and the operational checker.
  Measured baseline and method:
  `docs/PERFORMANCE_BASELINE.md`.
- **PERF-02 init separation.** The init blob's
  validation phases are assembled only under
  `.if {DEMO}` (the existing scenario conditional):
  error probes, compute/sleep/yield, net probes,
  spawn/wait/cap, IPC scenarios, ELF/quota/hello
  proofs and the faultsvc/oksvc/oncesvc phase.
  Operational init is: identity check, `getpid`,
  spawn console, banner, spawn netsvc, operator
  loop. All operator commands keep working
  (spawn/kill/net/ping/udp/note/health/status).
- **Supervisor scenario awareness.** Service-table
  entries gain `validation_only` (faultsvc, oksvc,
  oncesvc). `Supervisor::for_scenario(validation)`
  refuses validation-only starts operationally
  (`Policy`) and they no longer block netsvc/killsvc
  first starts under the table-order rule.
  Validation keeps strict order and every exact
  counter.
- **Status honesty.** Operational `status` reports
  `faultsvc=idle oksvc=idle oncesvc=idle
  netsvc=running killsvc=idle` (74 bytes) and does
  not pin packed status words; validation keeps the
  exact 82-byte line and word checks. Health already
  reported live service states.
- **Audit floors are validation evidence.** The
  init data-slot audit (yield counter, error mask,
  spin, sleep request), the user-quantum floor and
  the preemption floor apply to validation only; a
  clean operational boot may run no entity for a
  full quantum. Identity, canary, accounting
  identities and no-leak checks stay in both.
  Zero-sleep boots report `sleep_min_slack=0`
  instead of the `u64::MAX` sentinel.
- **Leakage checks.** The operational checker and
  the serial/diagnostic harnesses reject
  `[RT-SVC-START]` for svc 1-3 and `[RT-ELF-REJECT]`
  in operational logs. Shutdown power-stop records
  still name the idle services; that is accounting,
  not execution.

## Consequences

- Production reaches the operator prompt in
  14 dispatches / tick 10 locally (was: the full
  script; diagnostic shutdown boot totals fell from
  123 dispatches / 251 ticks / 67,758 trace bytes to
  45 / 24 / 45,891 — see the baseline doc).
- Validation is unchanged in behaviour and exact
  counters, plus the one `[RT-PERF]` record
  (record-count pins 940/986 become 941/987).
- PERF-03 (logging), PERF-04 (watchdog deadlines)
  and PERF-05 (test stabilization) now measure
  against `docs/PERFORMANCE_BASELINE.md` instead of
  anecdote.
