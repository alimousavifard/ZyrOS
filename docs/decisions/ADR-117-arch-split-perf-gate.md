# ADR-117: Module split and performance regression gate (ARCH-01 + PERF-12)

Status: ARCH-01 + PERF-12 accepted: merged to
`main` as `f6c047a` (34 profiles, version `0.2.0`).
USR-01 is accepted: merged to `main` as `e6ac6e8`.
This package was based on `e6ac6e8` and bundled that
acceptance record (decisions index, STATUS,
CHANGELOG, ADR-116 status line).

## Context

Two files had outgrown reviewable size: `src/process.rs`
(6,759 lines: constants, lifecycle, spawn, ELF, IPC,
supervisor, operator, host tests) and
`src/execution/unified_guest/mod.rs` (4,852 lines:
context, recovery/accounting, dispatcher, validation
experiment, production engine). Earlier extractions
(`trackers.rs`, `quotas.rs`, `errors.rs`, and the
unified_guest `console`/`io`/`syscall`/`user_memory`
submodules) proved the pattern; the remaining monoliths
were the risk. Separately, PERF-01..11 built count-based
`[RT-PERF]`/`[RT-PHASE]` telemetry and phase budgets,
but nothing compared a boot against a calibrated
baseline, so a dispatch/trace regression could land
silently inside the existing exact pins' blind spots
(e.g. production trace volume, console time).

Constraints: CI runs MODEL host steps standalone via
`rustc --test` on single files (`MODEL=src/process.rs`
twice), so `process.rs` cannot become
`process/mod.rs` without a workflow change; the
resource-workspace inventory pins the symbol suffix
`::unified_guest::CONTEXT`; the bootstrap stack
headroom gate (>= 32 KiB) and log-ring drain paths must
not move.

## Decision 1: ARCH-01 splits by `#[path]` + re-export

`src/process.rs` stays the module root (ABI constants,
image ids, errno re-exports, host tests) and declares
six submodules under `src/process/` with `#[path]`
(the RES-01 quotas pattern), re-exporting every item at
the root: `lifecycle` (frame/event authorization,
process table, tick ownership), `spawn` (NV-02
spawn/wait/reap), `elf` (loader model + embedded
images), `ipc` (NV-03 channels, line discipline, echo
batching), `supervisor` (NV-05/SVC-01 table + model),
`operator` (NV-06/07 parsing, health/status lines).
Submodules `use super::*`; the one private method the
host tests reach (`pcb_mut`) becomes `pub(super)`.
Every `crate::process::...` caller path and both
`MODEL=src/process.rs` steps compile unchanged
(64 host tests).

`unified_guest/mod.rs` keeps the context, statics
(including `CONTEXT`, so the inventory manifest needs
no suffix change) and worker/heap helpers, and gains
four sibling submodules re-exported at the same paths:
`recovery` (contained records, quota keys, IPC/net
record paths, termination, kill delivery, service
escalation/auto-restart), `dispatcher` (`on_timer`,
dispatch loop), `validation` (`run_unified`,
isolated-profile only), `production` (`run_production`,
mount scan, progress watchdog). The three entry points
widen from `pub(super)` to `pub(in crate::execution)`
so the re-export keeps exactly the old visibility.

Line counts: `process.rs` 6,759 -> 2,727 (largest
submodule supervisor 1,221); `unified_guest/mod.rs`
4,852 -> 1,001 (production 1,990, dominated by the
single `run_production` function; validation 1,070).
Pure code motion: no record, count, reply, accounting
or checker pin changed. Python source audits that read
the old files now read the submodule that owns the
asserted text (same assertions; the error-classification
audit reads the whole `unified_guest/` directory, which
only widens its `assertNotIn` coverage).

## Decision 2: PERF-12 gate over calibrated counts

`scripts/perf_gate.py` parses the single `[RT-PERF]`
and `[RT-PHASE]` records from one boot log and compares
gated metrics against `docs/perf-baseline.json`,
failing loudly on regression, missing/duplicate/
malformed records, missing gated fields, or scenario
mismatch. Calibration: local QEMU 8.2.2, three runs
each of no-NIC validation demo and serial production
script, 2026-12-27. Observed: validation dispatches
573-574, console dispatches 398-399, trace bytes
98,610 exact, ring drains 314 exact, ticks 602-607;
production dispatches 729 exact, console dispatches 18
exact, trace bytes 47,726 exact, ring drains 260-262,
console tick 10-12.

Count metrics (dispatches, console dispatches, trace
and console trace bytes) gate at baseline + ~10%;
ring drains at +~25% (drain cadence follows tick
timing). Tick metrics are host/QEMU-dependent and gate
only at pre-existing bounds: PERF-05 phase budgets
(console 512, store 160, shutdown 192), the 1024
validation tick cap, and a generous production console
bound (64). Production total ticks are not gated: the
serial script's deliberate idle dominates them.
`tests/test_perf_gate.py` (9 tests) covers baseline
pass for both scenarios, regressed count/trace
rejection, missing/duplicate record, missing field,
scenario mismatch, headroom shape, and CLI exit codes.

The gate is local/manual until CI wiring. The exact
step to add after the serial and normal QEMU boots
(and after recalibrating on the CI runner class) is:

```yaml
      - name: Performance regression gate (PERF-12)
        run: |
          python3 scripts/perf_gate.py build/runtime-serial.log
          python3 scripts/perf_gate.py build/qemu-normal-serial.log
```

## Consequences and honest limits

- Reviewable module sizes with zero behavior change;
  the two largest remaining single functions
  (`run_production`, `run_unified`) are unchanged
  internally and remain future split candidates.
- Local evidence: format all workspaces, all 14 unique
  MODEL host steps standalone (process 64, unified 29,
  timer_lifecycle 205) plus pm_clock/layout, Python
  848, metadata, footprint + inventory (26 objects,
  99.66% BSS coverage, unchanged; `CONTEXT` symbol path
  unchanged), kernel builds for serial, demo,
  `qemu-unified-sched-test` and `qemu-user-process-test`
  profiles, no-NIC demo clean x3 (terminal=clean,
  dispatches 573-574, final bootstrap headroom
  41,568 >= 32,768), serial production clean x3
  (dispatches 729, buddy_delta=88), perf gate PASS on
  all six calibration logs and FAIL (exit 1) on a
  synthetic regressed log and a missing-record log.
  Present-NIC demo remains watchdog/slirp-limited
  locally and was not used as evidence; exact-commit
  CI (34 profiles) is the gate.
- Not proven: perf thresholds on any host other than
  the calibration machine (hence manual/local until
  recalibrated for CI), and any behavior beyond the
  scripted demo and serial operator surface exercised
  locally. ARCH-01 is code motion only; it claims no
  performance change, and the calibration numbers
  above are the post-split observations.
