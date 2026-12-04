# ZyrOS 0.0.50 — fixed-capacity buddy allocator primitive (accepted)

## Added

- Added `zyros-memory-core::buddy`, an allocation-free binary buddy allocator
  for one contiguous, naturally aligned, power-of-two-sized zone.
- Added caller-owned free-block metadata slots and an allocation bitmap.
- Added move-only allocation tokens with allocator identity validation.
- Added best-fit block selection, splitting, and buddy coalescing. Free-block
  lookup is a bounded linear scan over caller-owned slots.
- Reserved one free-block metadata slot per live allocation token; split requests
  that cannot preserve all outstanding return slots fail before state changes.
- Added host tests for constructor validation, splitting/coalescing, metadata
  exhaustion, cross-allocator token rejection, and stale duplicate-token
  rejection by the allocation bitmap.
- Added a standalone `cargo check` for the freestanding `x86_64-unknown-none`
  target in CI.

## Safety and scope

- The constructor is unsafe; callers must guarantee exclusive ownership of the
  complete physical zone and prevent overlap with other live allocators.
- The allocator never maps, clears, or dereferences physical addresses.
- The existing `PhysicalFrameAllocator` remains the production boot allocator.
- No active page-table changes, CR3 switch, TLB invalidation, APIC, SMP,
  interrupt enablement, or user-mode transition is introduced.

## Validation

GitHub Actions #66 passed on commit `7cbc801` according to the maintainer-provided
result. The run produced the `zyros-0.0.50-iso` and `zyros-boot-diagnostics`
artifacts. This confirms the configured host tests, freestanding check, kernel
Build, and QEMU boot-test jobs passed for that commit.
