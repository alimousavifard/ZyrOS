# ZyrOS 0.0.68 — Domain-bound multi-zone Buddy manager (candidate)

## Summary

Add a portable multi-zone manager for `ClaimedBuddyAllocator` values. The
manager composes only zones that share one validated domain claim set, use the
same frame size, and cover disjoint physical ranges. It searches all eligible
zones before allocating, uses global best fit, forwards DMA physical-placement
constraints, and routes move-only allocation tokens back to their originating
zone.

## Implementation

- Add a read-only per-zone best-candidate summary to `BuddyAllocator` for
  multi-zone selection without mutating allocator state.
- Add `ClaimedBuddyZoneManager` with same-claim-set, frame-size, overflow, and
  overlap validation.
- Add global best-fit allocation, optional class filtering, and constrained
  allocation across claimed zones.
- Add `ClaimedBuddyZoneAllocation` and a failure type that preserves the token
  when a release is foreign or rejected.
- Add per-zone and aggregate accounting accessors.
- Add host integration coverage for manager composition, best-fit selection,
  class filtering, foreign-token rejection, and release through the origin.
- Update package versions and status documents to 0.0.68; record 0.0.67 as
  accepted based on the maintainer-reported GitHub Actions #87 result.

## Safety and scope boundaries

- This is a development candidate, not a stable OS release.
- The manager is not wired into the normal boot path.
- All zones must be created through the source-validated domain claim API.
- The unsafe PMM-to-domain handoff still requires external CPU mappings,
  aliases, shared references, DMA operations, and device accesses to be
  quiescent.
- Physical DMA constraints do not provide cache coherency, bus-address
  translation, IOMMU mappings, pinning, or device ownership.
- A committed Buddy domain claim remains fail-closed if wrappers are dropped.

## Validation status

Packaging checks and static source checks are performed in the packaging
environment. Rust/Cargo compilation, host tests, freestanding checks, ELF
inspection, and QEMU boot tests must pass on the exact pushed commit before
this candidate can be accepted.
