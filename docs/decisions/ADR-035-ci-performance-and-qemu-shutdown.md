# ADR-035: Deterministic QEMU shutdown and CI cache policy

- **Status:** Accepted after exact-commit CI #175; Node.js 24 cache-action and telemetry follow-up tracked separately
- **Date:** 8 December 2026
- **Decision owners:** ZyrOS maintainers

## Context

GitHub Actions #174 completed successfully in 17m 16s. The implementation
was accepted by exact-commit CI #175 (`5518319691fe8651b01a402c178f2360d9b676ec`),
which completed in 1m 46s with all five QEMU profiles passing. The five QEMU
serial/debug-console diagnostic sets each contain the expected profile terminal
output, after which the emulator was terminated by the 30-second `timeout`
watchdog. The existing runner treats timeout exit codes 124/137 as the expected
shutdown contract. This creates up to 150 seconds of fixed waiting across the
five profiles, even when the kernel has already completed its test path.

The workflow also installs and rebuilds the two Cargo workspaces without an
explicit cache for Cargo registry sources, Git checkouts, or target artifacts.
The CI job is sequential, so the total duration alone does not identify the
remaining cost of compilation, dependency resolution, or host setup.

## Decision

1. **Use host-side QMP for deterministic emulator shutdown.** Once the
   profile-specific terminal serial/debug-console marker is observed, the test
   runner negotiates QMP capabilities and sends `quit` through a Unix socket.
   This avoids adding a QEMU-only I/O port or shutdown behavior to the kernel
   and leaves production kernel code unchanged.

2. **Keep terminal markers separate from test acceptance.** The marker only
   triggers the shutdown request. After QEMU exits with status zero, the
   existing full serial/debug-console checks remain authoritative. Every
   required success marker, failure marker, diagnostic field, and
   profile-specific invariant continues to be checked.

3. **Keep the timeout fail-closed.** `QEMU_TEST_TIMEOUT_SECONDS` remains an
   upper bound. If the terminal marker is absent, QMP negotiation fails, or
   QEMU does not exit cleanly, the profile fails. Timeout exit codes are no
   longer accepted as successful completion.

4. **Cache Cargo inputs and build outputs.** CI caches Cargo registry sources,
   Git checkouts, and the Kernel and Hosted Platform target directories. Cache
   identity includes runner OS, installed `rustc` version, both lockfiles, and
   commit SHA. Restore prefixes permit reuse for source-only changes. Cargo
   fingerprints and all existing `--locked` checks remain authoritative.

5. **Measure before parallelizing.** CI #175 retained the single-job topology
   and completed in 1m 46s. Because the run did not record exact cache-hit state
   or per-step durations, parallelization is deferred. A separate change may
   split independent validation only if the new telemetry shows a material
   wall-clock benefit after accounting for runner setup, artifact transfer and
   duplicated cache costs.

## Consequences

- QEMU profiles should stop shortly after their terminal marker rather than
  consuming the full 30-second watchdog interval.
- Warm CI runs can reuse dependency downloads and compiled artifacts.
- A cold cache may not reduce the first run; the first run primarily populates
  the cache.
- Cache hits do not waive Rustfmt, unit tests, Clippy, freestanding builds,
  ELF/W^X audits, ISO generation, or QEMU acceptance.
- CI #175 observed 1m 46s versus 17m 16s in #174 (89.7% lower total wall-clock
  time). This run-to-run comparison is not a controlled attribution because
  exact cache-hit state and per-step timing were not captured.
- CI #175 emitted a non-fatal Node.js 20 deprecation warning for
  `actions/cache@v4`; a follow-up upgrades the action to v6 and records cache
  state, cache-directory sizes, per-profile QEMU runtime and total job time.
- No fixed wall-clock target is guaranteed by this ADR.

## Validation

The implementation must pass:
- QMP protocol unit tests, including capability negotiation and error handling;
- all existing Python repository and license tests;
- Rust formatting in both Cargo workspaces;
- Memory Core and Hosted Platform tests and Clippy;
- freestanding Kernel build and ELF/W^X audits;
- ISO generation and all five QEMU profiles;
- dependency license audit and full-source artifact generation.

The CI #174 baseline remains accepted until this candidate passes the complete
exact-commit workflow.

## Exact-commit acceptance

- **Accepted:** GitHub Actions #175, commit `5518319691fe8651b01a402c178f2360d9b676ec`, completed all quality gates and all five QEMU profiles in 1m 46s.
- The uploaded diagnostics contain five profile log sets with their terminal markers and no kernel failure markers. Successful completion also required QMP shutdown, QEMU exit status zero and the full post-exit acceptance audit.
- The Node.js 20 warning is a non-fatal maintenance issue, not a test failure; the cache action upgrade and timing telemetry are tracked as a separate follow-up.
