# ADR-041: QEMU-only runtime allocator high-water telemetry

- **Status:** Implemented candidate; exact-commit CI acceptance pending.
- **Decision date:** 2026-12-12
- **Baseline:** accepted CI #245, source
  `7105d702bce882df36d9ffe6b4a3526e351ce9d2`.
- **Related:** ADR-035, ADR-038, ADR-039, ADR-040.

## Context

R-01C and R-01D2A report PMM quiescent snapshots and source-derived Buddy
metadata requirements. Those values are useful for reconciliation but do not
measure peak-concurrent allocator occupancy. Cumulative issued-frame counts
are not a substitute for peak live allocation state. Before reducing any
workspace capacity or making minimum-RAM claims, the Kernel needs measured
allocator high-water observations across its existing QEMU boot, rollback and
capacity-fallback profiles.

## Decision

Add `qemu-runtime-memory-telemetry` as an explicit feature in the platform-
neutral memory core and kernel. The default feature set remains empty. The
normal QEMU boot profile enables this feature without enabling the Buddy
page-table experiment; the eight specialized Buddy validation profiles receive
it transitively from `qemu-buddy-page-table-test`.

PMM telemetry is attached to `PhysicalMemoryDomainOwner`, not one allocator
instance. This preserves cumulative observations across the reversible PMM /
handoff-domain / PMM reconstruction used by capacity fallback. The counters
record current and peak live PMM frame tokens, peak reusable-workspace slots,
the maximum issued-frame count observed in any single PMM instance, and
successful allocation/release event totals. The collector keeps the normal
`boot_domain` separate from the dedicated `buddy_page_table_validation` PMM
owner; the latter may correctly report zero PMM operations because the
reserved test frames are transferred to Buddy while the PMM is quiescent.
Synthetic contract-test allocators that use fixture memory maps are excluded
from the production allocator report.

Each Buddy allocator records current and peak allocated frames, allocated
blocks, and occupied free-block metadata slots. `ClaimedBuddyZoneManager`
separately refreshes aggregate current/peak values after each successful
allocation or release. Aggregate peaks are measured directly at manager
operation boundaries; they are not calculated by summing per-zone peaks.

Buddy release telemetry derives the resulting occupied free-block slot count
from the previous count, the number of coalesced buddy slots removed, and the
single resulting free block inserted. This avoids adding another full metadata
workspace scan to each release operation in telemetry builds; an impossible
counter transition invalidates telemetry without changing allocator success.

A host-side collector validates all nine QEMU profiles, their profile-specific
PMM/Buddy scopes, per-zone inventory and event parity, and emits JSON and
Markdown reports with complete per-zone high-water rows plus separate
capacity-fallback PMM maxima and the CR3 rollback retained-frame snapshot. The
normal QEMU telemetry image is kept separate from the default production ISO.
CI verifies
that the default production ELF does not contain the telemetry types/reporters
and that the telemetry build contains the serial marker.

## Safety constraints

- No heap allocation, dynamic dispatch, runtime storage acquisition, or serial
  logging occurs inside the PMM/Buddy allocation operation itself.
- Counters update only after successful allocator state transitions.
- Telemetry never influences allocation admission, free-list ordering,
  metadata capacity, fallback decisions, ownership, rollback or reclamation.
- PMM counters remain associated with the persistent domain owner across
  reversible reconstruction; no allocator instance is counted twice.
- Buddy manager aggregate peaks are sampled after each successful manager
  operation and remain distinct from per-zone peaks.
- The default production build compiles out telemetry fields, update paths and
  serial reporters.
- The CR3 rollback profile is expected to retain candidate PMM tokens; all
  other profiles must finish with PMM token quiescence.
- All Buddy manager scopes must finish quiescent and reconcile manager and
  per-zone allocation/release event counts.
- No static workspace capacity, allocator algorithm, stack size, page-table
  policy, production CR3 activation or minimum-RAM claim is changed.

## Acceptance criteria

1. Memory-core telemetry tests prove PMM high-water and event accounting,
   including persistence across PMM reconstruction.
2. Buddy tests prove per-zone and aggregate high-water counters, final
   quiescence, and allocation/release balance.
3. Normal QEMU telemetry build emits PMM and Buddy telemetry without compiling
   the Buddy page-table validation experiment.
4. All eight specialized QEMU profiles emit telemetry while retaining their
   existing Buddy page-table, HHDM NX, rollback and capacity-fallback tests.
5. The collector validates every profile, all manager scopes and every zone;
   missing or inconsistent records fail CI.
6. The default production ELF excludes telemetry symbols/reporters; the
   telemetry QEMU image contains the telemetry serial marker.
7. Strict Rustfmt, Python regressions, both Cargo workspaces, Clippy,
   dependency governance, ELF/W^X, ISO creation and all nine QEMU profiles pass
   on the exact pushed commit.

This ADR does not authorize allocator capacity reduction, stack resizing,
production CR3 activation, SMP readiness, or a minimum-RAM support claim.
