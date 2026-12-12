# ZyrOS cross-profile runtime workspace observations

- **Status:** accepted by exact-commit CI #243; revalidated by CI #245.
- **Original accepted source:** `2e46d1aff65e8a6ae9b89e308859f51499923207`.
- **Latest revalidation source:** `7105d702bce882df36d9ffe6b4a3526e351ce9d2`.
- **Latest run:** GitHub Actions `48979417619`, completed successfully in
  1m 29s.
- **Collection:** host-side aggregation of existing serial diagnostics from all
  nine QEMU acceptance profiles.
- **R-01D2A runtime changes:** none. The report itself adds no counters,
  allocations, logging or allocator policy changes.

## Purpose

R-01D2A extends the R-01C normal-profile accounting and R-01D1 Stack report
with a cross-profile view of selected workspaces. It compares the largest
observed value across the nine profile checkpoints with the declared static
capacity while preserving what each diagnostic actually means.

The collector validates reservation-ledger counts, PMM usable/reclaimed totals,
Buddy plan/metadata/batch arithmetic, descriptor capacities against the static
registry, candidate table-token counts against the detached page-table
inventory, pre/post physical-alias audit parity, post-mutation W+X absence,
committed-zone physical range ordering, and profile-specific PMM lifecycle
markers. Capacity-fallback profiles must carry the matching fault injection
and successful PMM restoration evidence.

## Latest cross-profile report — CI #245

The following values come from the CI #245 resource-footprint and
boot-diagnostic artifacts for source commit
`7105d702bce882df36d9ffe6b4a3526e351ce9d2`. The report aggregates all nine QEMU
profiles and preserves the distinction between snapshots, source-derived
requirements and lifecycle-specific evidence.

| Workspace | Maximum observed / required | Profile | Static capacity | Remaining capacity |
|---|---:|---|---:|---:|
| `memory-reservations` | 534 records | `hhdm-nx-rollback` | 1,024 | 490 |
| `active-page-table-frames` | 10 frames | `normal` | 128 | 118 |
| `buddy-zone-plans` | 60 zones | `normal` | 128 | 68 |
| `buddy-free-blocks` | 64,952 required slots | `normal` | 65,536 | 584 |
| `buddy-bitmap` | 1,055 required words | `normal` | 2,048 | 993 |
| `buddy-zone-claims` | 1 required word | `normal` | 2 | 1 |
| `buddy-prepared-descriptors` | 9,600 required bytes | `normal` | 65,536 bytes | 55,936 bytes |
| `buddy-committed-descriptors` | 9,600 required bytes | `normal` | 65,536 bytes | 55,936 bytes |
| `critical-table-frame-tokens` | 9 tokens at audit | `normal` | 512 | 503 |
| `buddy-alias-inventory` | 32 audit records | `exception` | 128 | 96 |
| `critical-mapping-workspace` | 525 verified records | `hhdm-nx-rollback` | 1,024 | 499 |
| `critical-page-workspace` | 505 mapped pages | `hhdm-nx-rollback` | 1,024 | 519 |
| `pmm-free` | 517 reusable frames in quiescent snapshot | `normal` | 640 | 123 |

The Buddy free-block requirement is the tightest known static capacity margin:
64,952 of 65,536 slots (99.11%), leaving 584 slots. The 16-byte slot
representation reserves 1,048,576 bytes for the complete static array. The
current total Buddy metadata requirement is 1,049,600 bytes. This does not
authorize reducing capacity. The higher source-derived frame count compared
with CI #243 reflects additional PMM frames made available by the smaller
production Kernel Image; it is not live occupancy.

## Per-profile differences

All nine profiles captured 20 normalized memory-map entries and five ACPI
root-table entries. Other measurements vary with the profile:

| Profile | Reservation records | PMM frames | Buddy zones | Free-block slots | Descriptor bytes (prepared / committed) | Critical pages / mappings | Lifecycle result |
|---|---:|---:|---:|---:|---:|---:|---|
| `normal` | 472 | 64,952 | 60 | 64,952 | 9,600 / 9,600 | 443 / 463 | Buddy ownership committed |
| `exception` | 518 | 64,898 | 60 | 64,898 | 9,600 / 9,600 | 489 / 509 | Buddy ownership committed |
| `ist` | 518 | 64,898 | 60 | 64,898 | 9,600 / 9,600 | 489 / 509 | Buddy ownership committed |
| `cr3-rollback` | 518 | 64,897 | 59 | 64,897 | 9,440 / 9,440 | 489 / 509 | 512 candidate frames retained for post-resume verification |
| `hhdm-nx-rollback` | 534 | 64,868 | 56 | 64,868 | 8,960 / 8,960 | 505 / 525 | Buddy ownership committed |
| `buddy-capacity-free-blocks` | 518 | 64,898 | 60 | 64,898 | 9,600 / 9,600 | 489 / 509 | PMM restored after capacity fallback |
| `buddy-capacity-bitmap` | 518 | 64,898 | 60 | 64,898 | 9,600 / 9,600 | 489 / 509 | PMM restored after capacity fallback |
| `buddy-capacity-prepared-descriptors` | 518 | 64,898 | 60 | 64,898 | 9,600 / 9,600 | 489 / 509 | PMM restored after capacity fallback |
| `buddy-capacity-committed-descriptors` | 518 | 64,898 | 60 | 64,898 | 9,600 / 9,600 | 489 / 509 | PMM restored after capacity fallback |

The CR3 rollback profile intentionally defers PMM quiescence while 512
candidate frames remain retained. It is validated by the post-resume root,
workspace, translation, stack and PMM audit. It must not be collapsed into a
normal quiescent snapshot or have its retained frames reclaimed by this report.

The four Buddy capacity-fallback profiles must report PMM probe success,
`committed=0` and `restored=1`. Normal Buddy profiles must complete the
one-way ownership commit and emit a complete committed-zone inventory. These
are different lifecycle outcomes and are validated separately.

## Measurement semantics

The report intentionally distinguishes:

- **Snapshot counts:** reservation records, active page-table frames, alias
  audit entries and critical mapping/page counts at their existing audit
  checkpoints.
- **Source-derived requirements:** Buddy free-block slots, bitmap words,
  zone plans and zone-claim words required by the current PMM topology.
- **Preflight requirements:** prepared and committed descriptor bytes required
  by the current zone count; these are not peak live occupancy.
- **Quiescent snapshots:** PMM reusable-frame counts after the existing
  quiescence checks; these are not historical peak allocations.
- **Retained-candidate state:** CR3 rollback's intentionally retained candidate
  frame set, which remains separate from ordinary quiescent profiles.

A maximum across nine profile checkpoints is not a temporal high-water mark.
The Kernel still does not expose peak-concurrent PMM/Buddy occupancy counters.
Cumulative issued-frame counts and quiescent snapshots are not substitutes.

## Safety and non-goals

- The accepted R-01D2A reporting change did not alter allocator capacity,
  element representation, Stack size or paging policy.
- No PMM/Buddy ownership, rollback, zero-before-exposure or fallback behavior
  is changed.
- No alias audit or capacity-failure test is removed.
- No production CR3 activation is enabled.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim.
- No steady-state workload memory or physical-device support matrix is
  produced.

R-01D2A is accepted by CI #243 and revalidated by CI #245. The accepted
report does not authorize allocator capacity reduction or claim allocator
peak-concurrent occupancy. Those require separate design and exact-commit
evidence.

## Accepted measurement boundary — R-01D4

R-01D4 ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md)) was
accepted by exact-commit CI #245 on source
`7105d702bce882df36d9ffe6b4a3526e351ce9d2` (run `48979417619`). The default
production ELF excludes the 128 KiB Buddy page-table test pool and 8 KiB alias
inventory. The specialized QEMU validation builds retain both objects and
continue to run the complete experiment.

The production/validation comparison is recorded in ADR-040. In particular,
NOBITS fell by 184 KiB while the named static workspaces account for 136 KiB;
the difference is not assumed to be independently reclaimable. All nine QEMU
profiles passed. The 65,536-slot Buddy capacity, allocator ownership, split /
merge checks, PMM fallback and alias audits remain unchanged.

## Next measurement boundary — R-01D5

R-01D5 ([ADR-041](decisions/ADR-041-runtime-allocator-high-water-telemetry.md))
adds feature-gated, allocation-free PMM and Buddy high-water counters to the
QEMU validation builds. PMM counters live on the persistent domain owner so
observations survive reversible PMM reconstruction. Buddy tracks per-zone
peaks and the claimed multi-zone manager separately tracks aggregate peaks at
successful allocation/release boundaries.

The collector must validate current-token balances, manager quiescence,
per-zone coverage and aggregate-versus-zone peak consistency across all nine
QEMU profiles. No allocator capacity, algorithm, ownership rule or production
build behavior is changed. This is a candidate pending exact-commit CI; it
must not be described as accepted until the pushed commit passes the full
workflow.
