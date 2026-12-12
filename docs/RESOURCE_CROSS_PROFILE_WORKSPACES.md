# ZyrOS cross-profile runtime workspace observations

- **Status:** accepted by exact-commit CI #243.
- **Accepted source:** `2e46d1aff65e8a6ae9b89e308859f51499923207`.
- **Acceptance run:** GitHub Actions `48840697858`, completed successfully in
  2m 34s.
- **Collection:** host-side aggregation of existing serial diagnostics from all
  nine QEMU acceptance profiles.
- **Kernel runtime changes:** none. No counters, allocations, logging or
  allocator policy changes are introduced.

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

## Accepted cross-profile report — CI #243

The following values come from the CI #243 resource-footprint and
boot-diagnostic artifacts for the exact accepted source commit. The report
aggregates all nine QEMU profiles and preserves the distinction between
snapshots, source-derived requirements and lifecycle-specific evidence.

| Workspace | Maximum observed / required | Profile | Static capacity | Remaining capacity |
|---|---:|---|---:|---:|
| `memory-reservations` | 534 records | `hhdm-nx-rollback` | 1,024 | 490 |
| `active-page-table-frames` | 10 frames | `normal` | 128 | 118 |
| `buddy-zone-plans` | 60 zones | `normal` | 128 | 68 |
| `buddy-free-blocks` | 64,898 required slots | `normal` | 65,536 | 638 |
| `buddy-bitmap` | 1,053 required words | `normal` | 2,048 | 995 |
| `buddy-zone-claims` | 1 required word | `normal` | 2 | 1 |
| `buddy-prepared-descriptors` | 9,600 required bytes | `normal` | 65,536 bytes | 55,936 bytes |
| `buddy-committed-descriptors` | 9,600 required bytes | `normal` | 65,536 bytes | 55,936 bytes |
| `critical-table-frame-tokens` | 9 tokens at audit | `normal` | 512 | 503 |
| `buddy-alias-inventory` | 32 audit records | `normal` | 128 | 96 |
| `critical-mapping-workspace` | 525 verified records | `hhdm-nx-rollback` | 1,024 | 499 |
| `critical-page-workspace` | 505 mapped pages | `hhdm-nx-rollback` | 1,024 | 519 |
| `pmm-free` | 517 reusable frames in quiescent snapshot | `normal` | 640 | 123 |

The Buddy free-block requirement is the tightest known static capacity margin:
64,898 of 65,536 slots (99.03%), leaving 638 slots. The 16-byte slot
representation reserves 1,048,576 bytes for the complete static array. The
current total Buddy metadata requirement is 1,048,720 bytes. This does not
authorize reducing capacity. The higher source-derived frame count compared
with CI #242 reflects additional PMM frames made available by the smaller
Kernel Image; it is not live occupancy.

## Per-profile differences

All nine profiles captured 20 normalized memory-map entries and five ACPI
root-table entries. Other measurements vary with the profile:

| Profile | Reservation records | PMM frames | Buddy zones | Free-block slots | Descriptor bytes (prepared / committed) | Critical pages / mappings | Lifecycle result |
|---|---:|---:|---:|---:|---:|---:|---|
| `normal` | 518 | 64,898 | 60 | 64,898 | 9,600 / 9,600 | 489 / 509 | Buddy ownership committed |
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

R-01D2A is accepted by CI #243. The accepted report does not authorize
allocator capacity reduction or claim allocator peak-concurrent occupancy.
Those require separate design and exact-commit evidence.

## Next measurement boundary — R-01D4

The R-01D4 candidate ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md))
moves the one-shot Buddy page-table experiment into an explicit QEMU validation
feature. CI #244 must preserve the alias inventory in all eight specialized
validation profiles while the default normal profile omits it. The collector
has been updated to treat this as an absent validation-only workspace rather
than a zero-occupancy observation. The new production/validation ELF inventories
must confirm the static symbol split before this change is accepted.
