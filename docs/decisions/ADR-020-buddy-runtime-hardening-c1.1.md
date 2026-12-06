# ADR-020: Buddy Runtime Hardening and Memory-Map Inventory (C1.1)

- **Status:** Proposed; exact-commit CI pending
- **Date:** 6 December 2026
- **Related:** ADR-018, ADR-019, Phase C1.1

## Context

CI #127 accepted Phase C1.0 on commit `2ab034e`. Normal, IST and Exception
profiles committed 57 Buddy zones containing 64,790 frames and completed a
single order-zero allocate/free exercise. The diagnostics also show two items
that need stronger evidence before the allocator is exposed to other Kernel
subsystems:

- Normal-family profiles report 57 zones / 64,790 frames, while CR3 Rollback
  reports 56 zones / 64,805 frames. Kernel image load size differs by 16 pages.
- The 16-page reserved Buddy test-zone HHDM alias inherited from Limine is
  writable and executable in the active root. The allocatable candidate HHDM
  is separately audited RW/NX, but that does not remove the inherited alias.

## Decision

C1.1 adds four simultaneous allocations at Buddy orders 0, 1, 2 and 3. It must
verify the requested order and frame count, physical alignment, pairwise
non-overlap, live aggregate accounting, reverse-order release, final zero
allocated frames, and restoration of the initial largest free order.

C1.1 emits every source-derived zone plan and every committed zone's final
physical base, free frame count, allocated frame count and class. QEMU validates
that plan count and frame sum match the batch preflight, and that committed
zone count and free-frame sum match the committed manager totals. No cross-
profile zone or frame count is hard-coded.

The active HHDM audit reports the exact writable-and-executable intersection
and labels it as a Limine-inherited reserved-test-zone mapping. It must not
claim W^X compliance. C1.1 does not mutate the active bootloader page tables.

## Consequences

- Buddy runtime validation covers simultaneous multi-order allocations and
  full coalescing, but not yet long-duration randomized or concurrent stress.
- The Normal/CR3 zone-count difference becomes reproducible from exact plan
  geometry and reservation inputs; its cause remains open until those outputs
  are compared.
- The inherited active-root W+X alias remains a known security debt. A later
  activation phase must construct and validate a complete replacement root,
  switch safely, invalidate TLB aliases, and prove no writable executable
  direct-map alias remains.
- The committed manager is still bootstrap-stack resident and not an SMP-safe
  system-wide allocator API.

## Deferred

- Pre-commit PMM reconstruction/recovery after a failed final preparation.
- Complete active-HHDM W^X closure and production candidate-root activation.
- SMP synchronization, per-CPU caches, remote frees and TLB shootdown.
- Randomized allocator stress, fragmentation pressure and exhaustion recovery.
