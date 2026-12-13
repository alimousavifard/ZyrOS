# ZyrOS cross-profile runtime workspace observations

- **Status:** R-01D2A accepted by exact-commit CI #243 and revalidated by Run
  `49119570605`.
- **Latest source:** `d8ca3377e953639b5480c11596c438aa84432b6a`.
- **Latest run:** GitHub Actions `49119570605`.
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

## Latest cross-profile report — Run 49119570605

The following values come from the Run `49119570605` resource-footprint and
boot-diagnostic artifacts for source commit
`d8ca3377e953639b5480c11596c438aa84432b6a`. The report aggregates all nine QEMU
profiles and preserves the distinction between snapshots, source-derived
requirements and lifecycle-specific evidence.

| Workspace | Maximum observed / required | Profile | Static capacity | Remaining capacity |
|---|---:|---|---:|---:|
| `memory-reservations` | 534 records | `exception` | 1,024 | 490 |
| `active-page-table-frames` | 10 frames | `normal` | 128 | 118 |
| `buddy-zone-plans` | 58 zones | `normal` | 128 | 70 |
| `buddy-free-blocks` | 64,952 required slots | `normal` | 65,536 | 584 |
| `buddy-bitmap` | 1,053 required words | `normal` | 2,048 | 995 |
| `buddy-zone-claims` | 1 required word | `normal` | 2 | 1 |
| `buddy-prepared-descriptors` | 13,456 required bytes | `normal` | 65,536 bytes | 52,080 bytes |
| `buddy-committed-descriptors` | 13,456 required bytes | `normal` | 65,536 bytes | 52,080 bytes |
| `critical-table-frame-tokens` | 9 tokens at audit | `normal` | 512 | 503 |
| `buddy-alias-inventory` | 32 audit records | `exception` | 128 | 96 |
| `critical-mapping-workspace` | 525 verified records | `exception` | 1,024 | 499 |
| `critical-page-workspace` | 505 mapped pages | `exception` | 1,024 | 519 |
| `pmm-free` | 517 reusable frames in quiescent snapshot | `normal` | 640 | 123 |

The Buddy free-block requirement remains the tightest known static capacity
margin: 64,952 of 65,536 slots (99.11%), leaving 584 slots. The 16-byte slot
representation reserves 1,048,576 bytes for the complete static array. The
current total Buddy metadata requirement is 1,049,520 bytes. This does not
authorize reducing capacity. The source-derived frame count is a capacity
requirement, not live occupancy.

## Per-profile differences

All nine profiles captured 20 normalized memory-map entries and five ACPI
root-table entries. Other measurements vary with the profile:

| Profile | Reservation records | PMM frames | Buddy zones | Free-block slots | Descriptor bytes (prepared / committed) | Critical pages / mappings | Lifecycle result |
|---|---:|---:|---:|---:|---:|---:|---|
| `normal` | 472 | 64,952 | 58 | 64,952 | 13,456 / 13,456 | 443 / 463 | Buddy ownership committed |
| `exception` | 534 | 64,870 | 57 | 64,870 | 13,224 / 13,224 | 505 / 525 | Buddy ownership committed |
| `ist` | 534 | 64,871 | 56 | 64,871 | 12,992 / 12,992 | 505 / 525 | Buddy ownership committed |
| `cr3-rollback` | 518 | 64,899 | 55 | 64,899 | 12,760 / 12,760 | 489 / 509 | 512 candidate frames retained for post-resume verification |
| `hhdm-nx-rollback` | 534 | 64,871 | 56 | 64,871 | 12,992 / 12,992 | 505 / 525 | Buddy ownership committed |
| `buddy-capacity-free-blocks` | 534 | 64,870 | 57 | 64,870 | 13,224 / 13,224 | 505 / 525 | PMM restored after capacity fallback |
| `buddy-capacity-bitmap` | 534 | 64,870 | 57 | 64,870 | 13,224 / 13,224 | 505 / 525 | PMM restored after capacity fallback |
| `buddy-capacity-prepared-descriptors` | 534 | 64,870 | 57 | 64,870 | 13,224 / 13,224 | 505 / 525 | PMM restored after capacity fallback |
| `buddy-capacity-committed-descriptors` | 534 | 64,870 | 57 | 64,870 | 13,224 / 13,224 | 505 / 525 | PMM restored after capacity fallback |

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
- **Runtime allocator peaks:** the separate accepted R-01D5 telemetry report
  records a 517-frame PMM peak, 15 Buddy peak frames across 5 blocks, and 58
  peak occupied Buddy free-block slots. These are measured peaks in the
  instrumented QEMU workloads, not worst-case proofs for all workloads.

A maximum across nine workspace profile checkpoints is not a temporal
high-water mark. Static workspace live occupancy and steady-state workload
memory remain unavailable. The 256 MiB QEMU guest is a test configuration, not
a minimum-RAM support claim.

## Safety and non-goals

- The accepted R-01D2A reporting change did not alter allocator capacity,
  element representation, Stack size or paging policy.
- No PMM/Buddy ownership, rollback, zero-before-exposure or fallback behavior
  is changed.
- No alias audit or capacity-failure test is removed.
- No production CR3 activation is enabled.
- No steady-state workload memory or physical-device support matrix is
  produced.

R-01D2A is accepted and revalidated by Run `49119570605`. R-01D5 is a separate
accepted measurement step. Neither report authorizes allocator capacity
reduction or a minimum-RAM support claim.

## Accepted measurement boundary — R-01D4

R-01D4 ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md)) was
accepted by exact-commit CI #245 and revalidated by Run `49119570605`. The
default production ELF excludes the 128 KiB Buddy page-table test pool and 8 KiB
alias inventory. The specialized QEMU validation builds retain both objects
and continue to run the complete experiment.

The production/validation comparison is recorded in ADR-040. In particular,
NOBITS fell by 184 KiB while the named static workspaces account for 136 KiB;
the difference is not assumed to be independently reclaimable. All nine QEMU
profiles passed. The 65,536-slot Buddy capacity, allocator ownership, split /
merge checks, PMM fallback and alias audits remain unchanged.

## Next measurement boundary — R-02 constrained-memory validation

R-01D5 high-water telemetry is accepted. The next resource track should validate
constrained-memory boot and failure behavior with an explicit QEMU RAM-size
matrix, memory-map diversity, admission thresholds, PMM/Buddy capacity
fallbacks and exhaustion cases. No minimum-RAM support claim or capacity
reduction is allowed until those exact-commit scenarios pass.
