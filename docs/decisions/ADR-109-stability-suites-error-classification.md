# ADR-109: Stability suites and error classification (STB-01+02)

Status: STB-01+02 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). FIX-01..04 is
accepted: merged to `main` as `bc04e35`. This package
is based on `bc04e35` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-108
status line).

## Context

Two gaps remained after FIX-01 made the stability
verdict strict. First, the only wall-clock stability
evidence was one boot-loop harness: nothing exercised
long idle, a mixed operator workload, or repeated
process/service churn as separate, named suites with
their own verdicts. Second, every runtime failure was
a retained `[RT-FAIL]` halt with a free-form class
string: a full console queue and a broken page-table
audit had the same blast radius (the whole node), and
the record did not say which domain owned the failure
or what recovery would even mean.

## Decision

- **STB-01 stability suites.**
  `scripts/stability_suites.py` (wrapper
  `scripts/stability-suites.sh`) runs four separate
  suites over the production serial kernel, each boot
  judged by the strict FIX-01 verdict
  (`check_stability_boot.verdict`: QEMU exit 33,
  `terminal=clean`, `power_shutdown=1`, no
  `[RT-FAIL]`, shared operational checker) plus exact
  suite reply-marker counts. A failed boot log is
  preserved under `build/` and the suite stops there.
  - `boot-loop`: N clean boots back to back on one
    disk (identity/boot-count persistence), or boots
    until a `--seconds` budget elapses.
  - `idle`: health, idle `--seconds`, health again,
    clean shutdown.
  - `mixed`: `--count` cycles of
    help/health/status/spawn, note write+read, net
    status, ping and a netsvc restart. `udp` is
    excluded: without a host peer it only proves a
    deadline; the demo peer proof covers echoes.
  - `churn`: `--count` cycles of spawn/reap (ELF
    exit 42) plus a netsvc restart, then a stop/start
    pair and one operator `kill` cycle (the killsvc
    budget exhausts by design, so exactly once).
  Plan generation, marker expectations and the suite
  verdict are pure functions pinned by
  `tests/test_stability_suites.py`.
  `scripts/stability-long-run.sh` keeps its interface
  (`ZYROS_STABILITY_SECONDS`,
  `ZYROS_STABILITY_BOOT_TIMEOUT`, same disk image)
  and delegates to the boot-loop budget mode. The
  suites are wall-clock QEMU and stay out of CI; no
  `ci.yml` change.
- **STB-02 error classification model.**
  `src/errors.rs` defines six domains, each with
  exactly one recovery action: `Process`
  (terminate-process), `Service` (restart-service),
  `Resource` (reject-request), `Device`
  (degrade-device), `Storage` (readonly-recovery) and
  `KernelInvariant` (controlled-halt). It is declared
  from `unified.rs` with `#[path]` and re-exported
  (the PERF-10 trackers pattern), so the existing
  `MODEL=src/unified.rs` host step and the
  timer-lifecycle inclusion cover it with no `ci.yml`
  change. Classification is by class-string prefix
  (`store-`/`storage-`, `net-`/`apic-`/`device-`/
  `virtio-`, `svc-`/`service-`, `child-`/`spawn-`/
  `process-`/`kill`, capacity/quota/console/opcmd and
  claim/alloc classes), defaulting to
  `KernelInvariant`: an unknown class fails closed as
  a controlled halt until it is classified
  deliberately.
- **`[RT-FAIL]` gains `domain=`.** Both live emitters
  (`execution::fail` in the runtime configuration and
  the boot orchestrator runtime) emit
  `[RT-FAIL] class=<class> domain=<domain>
  detail=<n> retained=1`. The pinned storage-failure
  fixture now expects `domain=storage`. The schedpol
  guest's `[RT-FAIL]` branch is unreachable (that
  guest compiles only for the isolated sched-policy
  profile, whose records carry isolated prefixes), and
  isolated `*-FAIL` records are unchanged.
- **Contained blast radius.** Four sites whose
  semantics are provably safe no longer halt; each
  drops/refuses one request, increments the context
  `contained_events` counter and emits
  `[RT-CONTAINED] class= domain= action= detail=
  count=` at Info level:
  - console echo IPC failure (full queue or dead
    console receiver): the echo batch is dropped, not
    retried; input and line delivery continue.
  - operator line with no parked `opcmd` receiver:
    the one line is refused; polling continues.
  - operator line after a power request is already
    recorded: refused without writing init's buffer
    or waking init; shutdown continues. (The command
    is now noted before the copyout, so a refused
    line writes nothing.)
  - heartbeat byte from a pid that is not a heartbeat
    service: heartbeat accounting is refused; the IPC
    message itself is still delivered.
  Context grows 8,984 -> 8,992 B (one counter),
  registered in the inventory manifest.

## Audit

Literal `fail("...")` sites in `src/` (the
`tests/test_error_classification_audit.py` mirror pins
these counts, so a new site forces a classification
review). Before STB-02: 726 sites, 144 distinct
classes. After converting the four contained sites:
722 sites, 143 distinct classes.

| domain | sites | distinct classes | recovery action |
|---|---|---|---|
| kernel-invariant | 533 | 101 | controlled-halt |
| resource | 105 | 12 | reject-request |
| device | 55 | 11 | degrade-device |
| storage | 13 | 9 | readonly-recovery |
| process | 13 | 7 | terminate-process |
| service | 3 | 3 | restart-service |

Dynamic `fail(class, ...)` sites classify through the
same mapping: storage I/O timeout/failure classes are
`storage`; the runtime gate classes (`isr-evidence`,
`state`) and the worker-switch classes (`quantum`,
`yield`, `wake`, `state`) are `kernel-invariant`.

## Consequences and honest limits

Classification names the owning domain and its
allowed recovery; it does not by itself make a halt
site recoverable. Most non-invariant sites still halt
because the state they observed cannot be trusted:
`store-write-failed`/`store-flush-uncertain` halt
because persistence is uncertain (FIX-02 recovery is
a boot-time mount state, not a mid-write
continuation), `net-deliver`/`net-wake`,
`ipc-deliver`/`ipc-wake` and the `opcmd` wake error
are dispatcher state inconsistencies where
continuing could wedge init, the demo `console-line`
delivery stays a halt so validation accounting is not
weakened, `svc-stalled` still halts (restarting a
stalled service from the watchdog path is future
work), and boot-time claim/audit sites
(`arena-claim`, `apic-alias`, ...) halt because there
is no node to degrade to before the runtime exists.
Converting any of these needs its own per-site proof,
as the four contained sites had. The contained echo
drop is not retried and is recorded per batch, so a
dead console produces one Info record per typed batch
rather than silence. No `ci.yml` change; 34 profiles;
version stays `0.2.0`.

## Evidence (local, QEMU 8.2.2)

- All 14 unique `MODEL=` host steps standalone pass,
  including the timer-lifecycle inclusion of
  `unified.rs` (183 tests, +4 error-classification)
  and `unified` itself (27); layout and PM-clock host
  steps pass too.
- Python: 802 tests OK (15 new: suite plan/verdict
  and the fail-site audit mirror). Metadata and
  Rustfmt checks pass.
- Short suite proof runs, every boot clean under the
  strict verdict (QEMU exit 33): boot-loop 3 boots on
  one disk, idle 5 s between health checks, mixed
  2 cycles, churn 3 spawn/restart cycles plus
  stop/start/kill. `stability-long-run.sh` with a 3 s
  budget delegates and passes 3 clean boots.
- Serial production passes (ticks 3120, dispatches
  619); no-NIC demo telemetry boot passes
  (`test-qemu.sh` normal smoke, ticks 533); storage
  write/flush failure fixtures pass with the new
  `domain=storage` record. Min stack headroom
  47,072 B (gate >= 32,768). Context 8,984 -> 8,992 B
  verified in the workspace inventory.
- Isolated `unified-sched`, `user-process` and
  `kernel-sched-policy` kernels build. Exact-commit
  CI (34 profiles) is the acceptance gate; the full
  isolated profile set and long wall-clock suite runs
  were not run locally.
