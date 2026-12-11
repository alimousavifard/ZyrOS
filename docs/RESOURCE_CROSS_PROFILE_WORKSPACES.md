# ZyrOS cross-profile runtime workspace observations

- **Status:** R-01D2A candidate; exact-commit CI acceptance is pending.
- **Evidence baseline:** GitHub Actions #237, run `48773439308`, source
  `ef431d0d01b49abd6bec2fcc55f1f6e35b6f60f2`.
- **Collection:** host-side aggregation of existing serial diagnostics from all
  nine QEMU acceptance profiles.
- **Kernel runtime changes:** none. No counters, allocations, logging or
  allocator policy changes are introduced.

## Purpose

R-01D2A extends the R-01C normal-profile accounting and R-01D1 Stack report
with a cross-profile view of selected workspaces. It compares the largest
observed value across the nine profile checkpoints with the declared static
capacity while preserving what each diagnostic actually means.

The collector emits:

- `runtime-workspace-observations.json` — provenance, per-profile data,
  lifecycle state and cross-profile workspace summary;
- `runtime-workspace-observations.md` — compact summary for the CI job summary.

The candidate script is `scripts/runtime_workspace_observations.py`.

The collector validates more than the displayed maxima. It reconciles the
reservation ledger with active page-table counts, PMM usable/reclaimed totals,
Buddy plan/metadata/batch arithmetic, descriptor capacities against the static
registry, and candidate table-token counts against the detached page-table
inventory. It also checks pre/post physical-alias audit parity, the absence of
post-transition W+X aliases, committed-zone physical range ordering, and the
profile-specific PMM lifecycle markers. Capacity-fallback profiles must carry
the matching fault-injection and successful PMM restoration evidence.

## Offline replay of CI #237 diagnostics

The following values were reproduced from the attached CI #237 resource and
boot-diagnostic artifacts. They are a local analysis baseline for the candidate,
not yet an accepted report from a pushed version of R-01D2A.

| Workspace | Maximum observed / required | Profile | Static capacity | Remaining capacity |
|---|---:|---|---:|---:|
| `memory-reservations` | 663 records | `hhdm-nx-rollback` | 1,024 | 361 |
| `active-page-table-frames` | 11 frames | `normal` | 128 | 117 |
| `buddy-zone-plans` | 59 zones | `cr3-rollback` | 128 | 69 |
| `buddy-free-blocks` | 64,770 required slots | `normal` | 65,536 | 766 |
| `buddy-bitmap` | 1,051 required words | `cr3-rollback` | 2,048 | 997 |
| `buddy-zone-claims` | 1 required word | `normal` | 2 | 1 |
| `buddy-prepared-descriptors` | 9,440 required bytes | `cr3-rollback` | 65,536 bytes | 56,096 bytes |
| `buddy-committed-descriptors` | 9,440 required bytes | `cr3-rollback` | 65,536 bytes | 56,096 bytes |
| `critical-table-frame-tokens` | 10 tokens at audit | `normal` | 512 | 502 |
| `buddy-alias-inventory` | 32 audit records | `normal` | 128 | 96 |
| `critical-mapping-workspace` | 653 verified records | `hhdm-nx-rollback` | 1,024 | 371 |
| `critical-page-workspace` | 633 mapped pages | `hhdm-nx-rollback` | 1,024 | 391 |
| `pmm-free` | 517 reusable frames in quiescent snapshot | `normal` | 640 | 123 |

The Buddy free-block requirement is the tightest known static capacity margin:
64,770 of 65,536 slots (98.83%), leaving 766 slots. The current 24-byte slot
representation reserves 1,572,864 bytes for the complete static array. This
does not authorize reducing capacity. A future compact representation must
retain a proven worst-case bound, checked overflow, allocator invariants and
the deterministic PMM fallback.

## Per-profile differences

All nine profiles captured 20 normalized memory-map entries and five ACPI
root-table entries. Other measurements vary with the profile:

| Profile | Reservation records | PMM frames | Buddy zones | Critical pages mapped | Critical mappings verified | Lifecycle result |
|---|---:|---:|---:|---:|---:|---|
| `normal` | 647 | 64,770 | 55 | 617 | 637 | Buddy ownership committed |
| `exception` | 647 | 64,770 | 55 | 617 | 637 | Buddy ownership committed |
| `ist` | 647 | 64,770 | 55 | 617 | 637 | Buddy ownership committed |
| `cr3-rollback` | 647 | 64,768 | 59 | 617 | 637 | 512 candidate frames retained for post-resume verification |
| `hhdm-nx-rollback` | 663 | 64,740 | 56 | 633 | 653 | Buddy ownership committed |
| `buddy-capacity-free-blocks` | 647 | 64,770 | 55 | 617 | 637 | PMM restored after capacity fallback |
| `buddy-capacity-bitmap` | 647 | 64,770 | 55 | 617 | 637 | PMM restored after capacity fallback |
| `buddy-capacity-prepared-descriptors` | 647 | 64,770 | 55 | 617 | 637 | PMM restored after capacity fallback |
| `buddy-capacity-committed-descriptors` | 647 | 64,770 | 55 | 617 | 637 | PMM restored after capacity fallback |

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

- No allocator capacity, element representation, Stack size or paging policy is
  changed.
- No PMM/Buddy ownership, rollback, zero-before-exposure or fallback behavior
  is changed.
- No alias audit or capacity-failure test is removed.
- No production CR3 activation is enabled.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim.
- No steady-state workload memory or physical-device support matrix is
  produced.

R-01D2A is a measurement-only candidate. Capacity reduction and allocator
high-water instrumentation require separate design and exact-commit evidence.
