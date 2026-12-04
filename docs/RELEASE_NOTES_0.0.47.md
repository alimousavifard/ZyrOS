# ZyrOS 0.0.47 — exclusive physical-memory domain ownership

## Changes

- Added `PhysicalMemoryDomain<S>`, a non-cloneable owner of a normalized
  physical-memory map, and `PhysicalMemoryDomainOwner`, a one-shot claim authority.
- Added `PhysicalMemoryDomain::claim_exclusive`, the explicit unsafe boundary
  for claiming allocatable physical ranges. A second claim through the same owner
  is rejected; the unsafe contract still requires that no independently-created
  owner or allocator owns overlapping ranges.
- Changed safe `PhysicalFrameAllocator::new` and
  `new_with_reservations` constructors to consume a domain token. A consumed
  token cannot be reused to create another allocator through safe Rust. The
  allocator and issued frame tokens retain the owner borrow.
- Updated the normal Limine boot path to claim the verified reclaim map once and
  move that claim into the boot-time PMM.
- Updated synthetic allocator tests to create explicit domains; cross-allocator
  token validation now uses disjoint synthetic physical ranges.
- Clarified the `MemoryRegionSource` contract and documented the remaining
  unsafe obligation for independently-created domains. Failed allocator
  construction releases an untransferred claim so it can be retried.

## Safety boundaries

- This is a type-level linear ownership boundary, not a runtime global range
  arbitration registry. Callers must not create overlapping domains.
- No active page-table root is switched, no APIC is enabled, and no SMP or
  remote TLB shootdown behavior is introduced.

## Validation

- Source call sites were updated to consume `PhysicalMemoryDomain` values.
- Shell, CI, and source-diff checks are performed during preparation.
- GitHub Actions #63 passed on commit `db3d6dd` (maintainer-provided result).
- The workflow produced the bootable ISO and boot diagnostics. At that run the
  artifact label still read `zyros-0.0.46-iso`; 0.0.48 corrects this by deriving
  the artifact label from Cargo package metadata.
