# ZyrOS 0.0.51 — multi-zone buddy composition (candidate)

## Added

- Add `BuddyZoneClass`, an opaque caller-defined class identifier that keeps
  architecture-specific zone semantics outside the portable memory core.
- Add `BuddyZone` and `BuddyZoneManager` to compose independently constructed
  fixed-capacity buddy allocators.
- Validate a common minimum frame size, checked physical range ends, and
  non-overlapping zone ranges before manager construction succeeds.
- Add global best-fit allocation across matching zones, with ascending physical
  base address as a deterministic tie-breaker.
- Skip a matching zone whose free-block metadata cannot satisfy the request when
  another matching zone has enough metadata capacity.
- Route move-only allocation tokens to the allocator that issued them.
- Expose per-zone class/base/free/allocated counts and checked aggregate counts.
- Add host tests for global best-fit, class filtering, release routing,
  metadata-exhaustion fallback, frame-size mismatch, invalid-order behavior,
  and range-overlap arithmetic.

## Safety and scope

- The manager composes already-constructed zones; it does not decompose raw
  memory-map regions or allocate metadata workspaces.
- Every underlying `BuddyAllocator::new` remains unsafe. The caller must
  establish exclusive ownership of each physical range before construction.
- The manager validates disjoint ranges but does not replace the caller's
  physical-ownership proof or create a global physical-range registry.
- The existing `PhysicalFrameAllocator` remains the production boot allocator.
- No boot-path integration, page-table mutation, CR3 switch, TLB operation,
  APIC, SMP, interrupt, or user-mode behavior is introduced.

## Validation

Host tests, freestanding-target check, kernel Build, and QEMU boot tests are
pending exact-commit GitHub Actions validation.
