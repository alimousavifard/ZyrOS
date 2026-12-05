# ZyrOS 0.0.69 — Buddy metadata and multi-zone accounting audit (accepted)

## Summary

Add read-only invariant audits for one Buddy allocator and for the
`ClaimedBuddyZoneManager`, then exercise the audits across split, allocation,
release, and coalescing transitions.

## Implementation

- Add `BuddyAccounting` and `BuddyAuditError`.
- Add `BuddyAllocator::audit` to validate allocator geometry, bitmap padding,
  allocated-frame counters, free-block order/alignment/range, pairwise free
  block disjointness, free-block/bitmap separation, complete free-frame
  coverage, and reserved metadata capacity for outstanding allocation tokens.
- Expose the per-zone audit through `ClaimedBuddyAllocator`.
- Add `ClaimedBuddyZoneAccounting` and `ClaimedBuddyZoneAuditError`.
- Make `ClaimedBuddyZoneManager::new` reject a zone whose initial audit fails.
- Add `ClaimedBuddyZoneManager::audit` to revalidate source-derived plan
  geometry, common claim-set identity, frame-size agreement, disjoint physical
  ranges, per-zone invariants, and overflow-checked aggregate counters.
- Add host tests for allocator split/merge accounting, fully allocated-zone
  metadata reserve, bitmap padding rejection, overlapping free-block rejection,
  and a complete 16-frame two-zone allocation
  and reverse-order release cycle with an audit after every operation.
- Add a QEMU-executed boot contract test for PMM handoff, two source-derived
  zone claims, manager construction, allocation, audit, and release using
  synthetic physical ranges that are never mapped or dereferenced.

## Safety and scope boundaries

- Accepted development milestone; this is not a stable OS release.
- Audits are read-only diagnostics and require exclusive access to the manager;
  they are not locks and do not make concurrent access safe.
- The QEMU contract test uses synthetic ranges only and never dereferences them.
- The normal boot allocator remains `PhysicalFrameAllocator`; production Buddy
  allocation is not activated by this candidate.
- The unsafe PMM-to-domain handoff still requires external mappings, aliases,
  shared references, DMA operations, and device accesses to be quiescent.
- DMA placement constraints do not implement cache coherency, bus translation,
  IOMMU mappings, or device ownership.

## Kernel facade integration fix

- Re-export `ClaimedBuddyZoneManager` from the kernel-facing `memory` module.
  The portable `zyros-memory-core` crate already exports this type; exposing it
  through `src/memory/mod.rs` allows boot contract tests and kernel modules to
  import it through the same facade as the other memory primitives.
- This is an API visibility fix only. It does not change Buddy allocation,
  zone ownership, accounting, or runtime boot behavior.

## Validation status

GitHub Actions #90 passed on exact commit `57e06e0`. The workflow produced the
0.0.69 ISO (1.42 MB) and boot diagnostics (23.3 KB), per the maintainer-provided
result. This is an accepted development milestone, not a stable OS release.
