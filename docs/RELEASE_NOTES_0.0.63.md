# ZyrOS 0.0.63 — Live Buddy zone-planning audit (candidate)

## Changed

- Add `MemoryZonePlanSummary`, an allocation-free aggregate view of planned
  Buddy zones, including zone count, total frames, largest zone, maximum order,
  and frame size.
- Add `MemoryMapZonePlanner::summarize`, which uses the same memory-map,
  reservation, alignment, and address-range validation as materialized planning
  without requiring an output descriptor array.
- Extend the host integration test to compare the summary with materialized
  plans and the reservation-aware physical-frame allocator.
- Run the summary in the normal boot path using the active PMM's normalized map
  and the same reservation registry. The kernel checks exact frame-count and
  frame-size parity and emits a `[BUDDY-PLAN]` diagnostic.

## Not changed

- The active boot allocator remains `PhysicalFrameAllocator`.
- No `BuddyAllocator` or `BuddyZoneManager` is constructed over PMM-owned ranges.
- No physical-memory ownership transfer, rollback transaction, or allocator
  replacement is implemented.
- DMA, page-table activation, SMP, scheduling, drivers, and system services are
  unchanged.

## Validation status

This is a development candidate. Source-level checks and metadata consistency
are run in the packaging environment, but Rust compilation, host tests,
freestanding checks, ELF inspection, and QEMU boot tests require the exact-commit
GitHub Actions run. The candidate must not be treated as accepted until that
workflow passes.
