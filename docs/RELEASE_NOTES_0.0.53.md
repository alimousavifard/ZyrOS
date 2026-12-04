# ZyrOS 0.0.53 — Buddy/PMM integration validation (candidate)

## Added

- `MemoryZonePlan::required_bitmap_words` for exact allocation-bitmap sizing.
- `MemoryZonePlan::full_capacity_free_block_slots` for a conservative
  full-return-capacity free-block workspace bound.
- An explicitly unsafe `MemoryZonePlan::into_buddy_allocator` bridge that
  validates the plan's order/frame-count invariant before construction.
- Cross-component host tests that compare exact PMM and Buddy frame-address
  sets for the same synthetic map and reservation ledger.
- Sequential PMM and Buddy test phases, preventing simultaneous ownership of
  the same synthetic physical range.
- Tests for reserved-frame exclusion, full allocation coverage, release, and
  complete coalescing.

## Explicit non-goals

The production boot path continues to use `PhysicalFrameAllocator`. Buddy is
not enabled as the production PMM. This candidate does not alter active page
tables, CR3, TLB behavior, APIC, SMP, interrupt handling, or user mode.

The plan-to-buddy bridge is unsafe because a `MemoryZonePlan` is descriptive,
not an ownership capability. The caller must independently guarantee exclusive
physical-range ownership and dedicated metadata workspaces.
