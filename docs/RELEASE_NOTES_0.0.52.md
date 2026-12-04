# ZyrOS 0.0.52 — Memory-map-to-zone planning (candidate)

## Added

- `MemoryMapZonePlanner` in `zyros-memory-core`.
- `MemoryZonePlan` descriptors for naturally aligned, power-of-two physical
  ranges suitable for independent buddy zones.
- `MemoryZoneClassPolicy` for caller-defined classes for usable and verified
  reclaimed-bootloader memory.
- Fixed-capacity, two-pass output planning with no partial writes on validation
  or capacity errors.

## Safety and validation rules

- Validate memory-map entries for non-zero lengths, checked ends, ordering,
  and non-overlap.
- Admit only `Usable` and `ReclaimedBootloader` memory kinds.
- Exclude physical frame zero.
- Round memory-region bounds inward to complete frames.
- Round reservation bounds outward so every touched frame is excluded.
- Reject distinct reservation owners that touch the same allocation frame.
- Decompose free segments into naturally aligned power-of-two zones, capped by
  the requested maximum order.

## Explicit non-goals

This candidate does not instantiate `BuddyAllocator`, claim physical-memory
ownership, create metadata workspaces, integrate Buddy with the production PMM,
or change the boot path, active page tables, CR3, TLB, APIC, SMP, interrupts, or
user-mode behavior.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before this candidate is accepted.
