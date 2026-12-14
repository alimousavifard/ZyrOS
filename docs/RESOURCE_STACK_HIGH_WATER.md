# ZyrOS Bootstrap Stack high-water accounting

- **Status:** accepted by exact-commit CI #237.
- **Accepted source:** `ef431d0d01b49abd6bec2fcc55f1f6e35b6f60f2`.
- **Acceptance run:** GitHub Actions `48773439308`, completed successfully in 2m 19s.
- **Implementation baseline:** R-01C accepted by CI #236, source `297a3e3f889b83a161424bd1faffdfccacef230e`.
- **Profiles:** all nine required QEMU acceptance profiles, each using the current 256 MiB guest configuration.
- **Collection:** host-side aggregation of existing `[STACK]` and `[STACK-CHECKPOINT]` serial records.
- **Kernel runtime changes:** none. The collector adds no allocation, logging, counter or stack-size changes to the Kernel.

## Purpose

R-01D1 turns the existing per-profile Bootstrap Stack watermark validation into a complete cross-profile resource report. The current `check-stack-telemetry.py` remains the authoritative parser and validator. The new collector reuses its parsing and validation functions, then aggregates the validated phase records from every QEMU profile.

The report is intended to answer:

- What is the highest observed Bootstrap Stack high-water value across all nine profiles?
- Which profile and checkpoint observed that value?
- What is the lowest remaining headroom, and where did it occur?
- Which phase produced the largest incremental increase in high-water usage?
- Did every profile report the same stack capacity and canary size?

## Profile coverage

The report requires exactly these profiles:

1. `normal`
2. `exception`
3. `ist`
4. `cr3-rollback`
5. `hhdm-nx-rollback`
6. `buddy-capacity-free-blocks`
7. `buddy-capacity-bitmap`
8. `buddy-capacity-prepared-descriptors`
9. `buddy-capacity-committed-descriptors`

Missing, duplicated, unknown or invalid profile telemetry fails the report. The existing per-profile validator continues to enforce required checkpoints, ordering, stack geometry, canary size, high-water monotonicity and the 2 KiB minimum headroom.

## Output

`scripts/stack_high_water_report.py` consumes the nine `build/qemu-*-serial.log` files and the existing ELF footprint JSON for provenance. It writes:

- `stack-high-water.json` — complete ordered phase observations and machine-readable cross-profile summary;
- `stack-high-water.md` — concise cross-profile and per-profile summary for the CI job summary.

The JSON includes the exact source commit, CI run ID, Rust toolchain, target triple, build profile and configured guest RAM. Each profile records its peak high-water, peak phase, minimum headroom, final headroom, largest phase increment and all validated phase observations.

## Buddy page-table experiment phase contract

The ordered Buddy experiment sequence includes both the ordinary detached
mapping removal checkpoint (`buddy_mapping_unmapped`) and the separate
PAT-aware MMIO mapping removal checkpoint (`buddy_mmio_mapping_unmapped`).
When a Buddy page-table experiment is present, both checkpoints are required
before workspace release. This keeps the stack report aligned with the
operations actually executed by the QEMU-only validation path.

## Allocator high-water boundary

Allocator peak-concurrent occupancy remains **unavailable**. The current Kernel exposes cumulative issued-frame counts and selected quiescent snapshots, but not a bounded peak-concurrent PMM/Buddy allocation counter. The report explicitly emits null peak fields and marks cumulative issuance as not being a peak measurement.

The accepted #245 Stack report itself adds no allocator counters. R-01D5
([ADR-041](decisions/ADR-041-runtime-allocator-high-water-telemetry.md)) is a
separate QEMU-only candidate for PMM/Buddy high-water counters. Its update,
rollback, overflow and lifetime semantics must pass exact-commit CI before any
allocator occupancy value is treated as accepted evidence.

## Interpretation and limitations

- The report covers the Bootstrap Stack checkpoints emitted by the current Kernel. It is not a proof for future SMP, interrupt, thread, process or user-mode call paths.
- The existing stack watermark does not automatically measure the separate IST1 stack, per-CPU stacks or future thread/user stacks.
- A high-water watermark is a historical maximum observed by the current boot instrumentation, not a static worst-case proof for all possible execution paths.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support claim.
- Stack capacity, observed high-water, canary, allocator occupancy, PMM frame inventory and static workspace capacity are separate quantities and must not be added together.
- This collector runs on the host after QEMU profiles complete and does not alter the Kernel runtime path.

## Acceptance boundary

R-01D1 is accepted only when the exact pushed commit passes the full CI workflow, including all nine QEMU profiles, the existing stack telemetry validation, physical-memory accounting, dependency governance, Rust formatting, host/freestanding tests, Clippy, Kernel/ELF/W^X checks and ISO creation. A local Python-only pass is not an exact-commit acceptance.


## Exact-commit acceptance — CI #237

R-01D1 was accepted on exact source commit
`ef431d0d01b49abd6bec2fcc55f1f6e35b6f60f2` by GitHub Actions run
`48773439308` / CI #237. The full workflow passed, including all nine QEMU
profiles, and the resource-footprint artifact contains both
`stack-high-water.json` and `stack-high-water.md`.

The accepted report records 627 phase observations. Across the nine profiles:

- Highest observed Bootstrap Stack high-water: 16.29 KiB in
  `hhdm-nx-rollback` at `buddy_nx_probe_rollback_alias_audit_verified`.
- Lowest observed headroom: 47.46 KiB in the same profile and phase.
- Largest single phase increment: 6.83 KiB in the Normal profile at
  `boot_info_memory_map_validated`.
- Stack capacity: 64 KiB; canary: 256 bytes.

These remain observed checkpoint values, not a proof for future SMP, nested
interrupt, thread or user-mode stacks. Allocator peak-concurrent occupancy
remains unavailable. Production CR3 activation remains NO-GO.


## Revalidation — CI #242

The host-side resource artifact produced by exact-commit CI #242
(`eb7ec8ed4101945cfc195fbbf256cf6baf51a504`, run `48826805732`) revalidated
all nine QEMU profiles and 627 phase observations.

- Highest observed high-water: **16.37 KiB**, in
  `hhdm-nx-rollback / buddy_nx_probe_rollback_alias_audit_verified`.
- Lowest observed headroom: **47.38 KiB**, in the same profile and phase.
- Largest phase increment: **6.83 KiB**.
- Stack capacity remains **64 KiB**; the canary remains **256 bytes**.
- Allocator peak-concurrent occupancy remains unavailable in the accepted
  baseline; R-01D5 is a separate pending telemetry candidate.

These values are observations from the current bootstrap paths, not a static
worst-case proof for future interrupt, SMP, thread or user-mode execution.


## Revalidation — CI #243

The host-side resource artifact produced by exact-commit CI #243
(`2e46d1aff65e8a6ae9b89e308859f51499923207`, run `48840697858`) revalidated
all nine QEMU profiles and 627 phase observations.

- Highest observed high-water: **16.24 KiB**, in
  `hhdm-nx-rollback / buddy_nx_probe_rollback_alias_audit_verified`.
- Lowest observed headroom: **47.51 KiB**, in the same profile and phase.
- Largest phase increment: **6.83 KiB**.
- Stack capacity remains **64 KiB**; the canary remains **256 bytes**.
- Allocator peak-concurrent occupancy remains unavailable in the accepted
  baseline; R-01D5 is a separate pending telemetry candidate.

R-01D4, accepted by exact-commit CI #245, makes the Buddy page-table
experiment checkpoint sequence conditional on the explicit QEMU validation
feature. The normal production path omits those validation-only checkpoints;
the eight specialized QEMU profiles continue to emit and validate the complete
sequence. The cross-profile collector distinguishes an absent production
checkpoint sequence from a zero-use observation. R-01D5 adds allocator
telemetry separately and does not change Stack sizing or checkpoint semantics.


## Revalidation — CI #245

The host-side resource artifact from exact-commit CI #245
(`7105d702bce882df36d9ffe6b4a3526e351ce9d2`, run `48979417619`) revalidated
all nine QEMU profiles with 598 phase observations. The normal profile no
longer runs the Buddy page-table experiment and therefore records 40 phases;
the eight specialized profiles retain their full experiment checkpoints.

- Highest observed high-water: **16.24 KiB**, in
  `hhdm-nx-rollback / buddy_nx_probe_rollback_alias_audit_verified`.
- Lowest observed headroom: **47.51 KiB**, in the same profile and phase.
- Normal-profile peak: **14.29 KiB**, with 49.46 KiB minimum/final headroom.
- Largest phase increment: **6.83 KiB**.
- Stack capacity remains **64 KiB**; canary remains **256 bytes**.
- PMM/Buddy peak-concurrent occupancy remains unavailable in the accepted
  #245 baseline; R-01D5 is the separate pending telemetry candidate.

These are observed bootstrap checkpoints, not a worst-case proof for future
interrupt, SMP, thread or user-mode execution.


## Latest revalidation — Run 49119570605

The host-side resource artifact for exact source commit
`d8ca3377e953639b5480c11596c438aa84432b6a` revalidated all nine QEMU profiles
and 598 Bootstrap Stack phase observations.

- Highest observed high-water: **16,248 bytes (15.87 KiB)**, in
  `hhdm-nx-rollback / buddy_nx_probe_rollback_alias_audit_verified`.
- Lowest observed headroom: **49,032 bytes (47.88 KiB)**, in the same profile
  and phase.
- Largest phase increment: **6,992 bytes (6.83 KiB)**, at
  `boot_info_memory_map_validated` in the Normal profile.
- Normal-profile peak: **14,368 bytes**, with **50,912 bytes** of minimum and
  final headroom.
- Stack capacity remains **65,536 bytes**; canary remains **256 bytes**.

The accepted R-01D5 allocator telemetry is a separate report. It measures
QEMU-only PMM/Buddy peaks and does not alter the meaning or collection method
of these Bootstrap Stack observations.

These are observed bootstrap checkpoints, not a worst-case proof for future
interrupt, SMP, thread or user-mode execution.


## B2.1 WP04 candidate — APIC alias refresh stack workspace

The proposed QEMU-only APIC detached-mapping experiment reuses the existing
active page-table frame inventory workspace and adds one bounded stack-local
`PageTableLeafRecord[32]` alias buffer. At the current record size of 56 bytes,
that buffer is 1,792 bytes. It is allocated only while the post-HHDM-NX APIC
alias refresh and detached map/translate/unmap transaction runs; it adds no
permanent BSS or heap allocation.

The current accepted WP03 baseline reports 23,736 bytes maximum Bootstrap
Stack high-water and 41,544 bytes minimum headroom. The WP04 candidate has not
yet been measured by Rust/QEMU CI. Acceptance requires all eight applicable
Buddy-validation profiles to report the new mapping checkpoint and the
existing stack parser to confirm the 2 KiB minimum headroom remains satisfied.
The Normal Boot profile intentionally omits the Buddy experiment.
