# ADR-098: Persistent runtime and production isolation (AD-05+06)

Status: AD-05+06 accepted: PR #37, merged to `main`
as `a09df2d`, version `0.2.0` (acceptance recorded by
AD-07/ADR-099; no CI run number recorded). NW-04 is
accepted:
PR #36, exact-commit CI green, merged to `main` as
`2a8cd1f`, version `0.2.0`. This package is based on
`2a8cd1f` and bundles that acceptance record (STATUS,
README, PROJECT_COMPLETION, WBS, ADR-097 and the
decisions index).

## Context

AD-01 separated the runtime from the demo scenario
(`ZYROS_SCENARIO=serial|demo|shutdown|reboot`, serial
default), but every normal-boot scenario still ran the
four schedpol kernel test workers inside the production
dispatcher and stopped at the 1024-tick watchdog: a
production boot was a bounded test script with live
input, not a persistent node. An operator who waited
more than about a second lost the boot to
`terminal=watchdog`, and the exact demo counters were
the only runtime accounting. AD-05 (persistent runtime)
and AD-06 (production isolation) close that gap without
weakening the validation evidence the demo provides.

## Decision

Scenario classes are resolved once in `build.rs`:

- **Production** (`serial`, the default): no kernel
  test workers, embedded init is entity 1, no tick cap,
  no dispatch cap, indefinite `sti; hlt` idle, a late
  operator command after long idle works, clean
  shutdown on request. Records carry
  `mode=production watchdog=progress workers=0
  entities=1 tick_cap=0`.
- **Diagnostic** (`shutdown`, `reboot`): the same
  operational geometry with one injected power command
  (`mode=diagnostic`), used as independent power-action
  controls.
- **Validation** (`demo`): unchanged exact script —
  four kernel test workers, init entity 5, bounded
  1024-tick watchdog, exact counters
  (`mode=validation watchdog=bounded workers=4
  entities=5 tick_cap=1024`). The two-boot replay
  (`scripts/check_runtime_gate.py`) pins this geometry
  exactly; it is a validation replay, not a production
  claim.

The unified table is parameterised by worker count
(`UnifiedTable::for_scenario`); operationally creating
a kernel worker is rejected, children take entities
2..=8 under the same user cap, and `all_exited` closes
on the initial-entity count rather than capacity. Cap
sites are scenario-aware: the userpreempt gate
(`exceptions.rs`, via `process::TICK_CAP`), the runtime
model (`src/runtime.rs`), the unified closed-runtime
audit (`src/unified.rs`) and the dispatch bound
(`dispatch_loop`) bound only isolated/validation
scripts. Tick, EOI, spurious and ISR counters are
`u64`, so a persistent node does not wrap at 2^32
ticks (~49 days at 1 ms).

Operational liveness is a progress-based watchdog
(`OperationalWatchdog`, window 8192 ticks): progress
is the dispatch count; legitimate external idle is
exactly init parked in `opcmd` for an operator line,
the console service alive with an empty output queue,
nothing runnable and no pending spawn/reap, store I/O,
kill or net-frame wait. Progress or legitimate idle
re-arms the window; 8192 ticks with neither is a wedge
and fails classed
(`terminal=watchdog watchdog=progress
class=no-progress`, retained). The watchdog bounds
wedges, never uptime or operator idle. It does not
prove service health: a dead console service, for
example, is outside the external-idle definition and
would be caught only as a no-progress wedge, and a
service spinning without dispatch progress is not
distinguished from a wedge.

Retained memory shrinks operationally: no worker stack
frames are claimed (16 fewer Buddy frames), the
retained stack window is published with no stack
leaves and only its guard (guard pages 1, not 5), and
the 64-frame heap arena and 5 table frames stay
retained for the boot. The exact Buddy delta is
therefore arena + table + init + store DMA + net DMA
operationally (84 no-NIC at baseline queue sizes, 100
with NIC), against 100 / 116 in validation. Worker
heap/work/lock accounting is exactly zero
operationally; heap live blocks/bytes are zero and
every spawned child is reaped before clean shutdown,
so the no-leak accounting is the same identity in both
classes with different geometry. Checkers are
scenario-aware: `check_operational()` verifies
production/diagnostic geometry, identities and the
operational Buddy delta without pinning live-input
script counters, and the serial and diagnostic
controls run it on every boot.

The serial control now proves persistence in CI: after
the usual write/read/net/ping/health commands it idles
3 s (past the old 1024-tick bound), answers a late
`health`, absorbs an 80-`help` burst past 1024
dispatches, then shuts down clean with zero injected
bytes, asserting ticks and dispatches both exceed
1024. `ZYROS_SERIAL_IDLE_SECONDS` extends the idle
for acceptance long-runs without changing CI. No
`ci.yml` change is needed: the existing serial,
two-boot demo, storage-failure, runtime-actions and
replay steps already cover every scenario class.

## Evidence

Local (QEMU 8.2.2, this candidate): serial production
passed with ticks=4161, dispatches=1694,
buddy_delta=84 after a 3 s idle and late command,
and a 180 s idle long-run
(`ZYROS_SERIAL_IDLE_SECONDS=180`) passed with
ticks=174572, dispatches=1690, buddy_delta=84, late
`health` answered and clean shutdown;
diagnostic shutdown (offline NIC) ticks=501,
dispatches=397, buddy_delta=100 and diagnostic reboot
(no NIC, 1024-entry store queue) ticks=471,
dispatches=387, buddy_delta=88, both clean with the
operational checker; storage-failure controls passed.
Standalone host-model tests for `src/runtime.rs` and
`src/unified.rs` cover the operational geometry,
unbounded closed runtime past 1024 ticks/dispatches,
and the progress watchdog. Exact-commit CI with all
34 profiles is required before accepting AD-05+06;
the demo two-boot harness and replay remain the
validation gate there.

## Honest bounds

This is still a single native node in QEMU: single
BSP, polling devices, legacy virtio, static network
addressing, no TCP/DHCP/DNS/IPv6/sockets, no general
filesystem, and no claim of a generally usable or
sustained server OS. Persistence means the production
boot no longer self-terminates at a test bound and
answers late operator input after idle; it does not
mean uptime, load or soak evidence beyond the
recorded long-run, and the progress watchdog bounds
only the defined no-progress wedge class.
