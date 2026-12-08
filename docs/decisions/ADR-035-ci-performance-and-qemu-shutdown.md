# ADR-035: Deterministic QEMU shutdown and CI cache policy

- **Status:** Accepted after exact-commit CI #176; QEMU summary-table layout follow-up remains open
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

The workflow also installs and rebuilds the two Cargo workspaces. A later
change adds a cache for Cargo registry sources, Git checkouts and target
artifacts, upgrades `actions/cache` to v6, and records cache and per-QEMU timing
telemetry. The CI job remains sequential.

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

5. **Measure before parallelizing.** CI #176 retained the single-job topology
   and completed in 1m 35s. The run now records cache and per-profile timing
   telemetry. Parallelization remains deferred until those measurements show a
   material wall-clock benefit after runner setup, artifact transfer and
   duplicated cache costs are included.

## Consequences

- QEMU profiles should stop shortly after their terminal marker rather than
  consuming the full 30-second watchdog interval.
- Warm CI runs can reuse dependency downloads and compiled artifacts.
- A cold cache may not reduce the first run; the first run primarily populates
  the cache.
- Cache hits do not waive Rustfmt, unit tests, Clippy, freestanding builds,
  ELF/W^X audits, ISO generation, or QEMU acceptance.
- CI #176 completed in 1m 35s; its kernel/QEMU job completed in 1m 31s. The
  workflow produced the ISO, boot diagnostics, full-source snapshot and
  platform lock/license report.
- CI #176 upgraded `actions/cache` to v6 and added cache state, cache-directory
  sizes, per-profile QEMU runtime and total job time. The QEMU rows are currently
  appended after the cache-size table has begun, so a summary-layout correction
  remains necessary; workflow success does not validate Markdown table layout.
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

The original QMP/cache behavior was accepted by CI #175. The cache v6 and
telemetry follow-up was accepted by exact-commit CI #176; the summary-layout
correction is a separate documentation/reporting fix.

## Exact-commit acceptance

- **QMP/cache behavior accepted:** GitHub Actions #175, commit `5518319691fe8651b01a402c178f2360d9b676ec`, completed all quality gates and all five QEMU profiles in 1m 46s.
- **Cache v6/telemetry accepted:** GitHub Actions #176, commit `cc241d9056dfd7dbebe5602525cdff389ad701cc`, completed successfully in 1m 35s; the kernel/QEMU job completed in 1m 31s.
- CI #176 produced four artifacts and retained the five QEMU profiles. The separate summary-layout correction remains pending.
