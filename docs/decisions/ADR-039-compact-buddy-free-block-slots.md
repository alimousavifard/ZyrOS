# ADR-039: Compact Buddy free-block slot representation

- **Status:** Proposed; exact-commit CI validation pending.
- **Date:** 2026-12-11
- **Baseline:** CI #242, source `eb7ec8ed4101945cfc195fbbf256cf6baf51a504`.

## Context

The accepted CI #242 resource inventory measures `BuddyFreeBlockSlot` at
24 bytes because it stores `Option<FreeBlock>`. The static workspace contains
65,536 slots and therefore reserves 1,572,864 bytes (1.5 MiB). The cross-profile
report requires 64,769 slots for the current 256 MiB QEMU memory map, leaving
767 slots of capacity. The count is a source-derived requirement, not a live
free-list occupancy or peak-fragmentation measurement.

## Decision candidate

Replace the nested `Option<FreeBlock>` payload with an explicit C-layout record:

```rust
#[repr(C)]
pub struct BuddyFreeBlockSlot {
    start_frame: u64,
    order: u8,
    occupied: bool,
}
```

The slot is exactly 16 bytes and remains 8-byte aligned. Empty slots use
`occupied = false`; occupied slots retain the full `u64` frame index and `u8`
order values. No `order` or frame-index sentinel is overloaded, so an invalid
order remains visible to the allocator's existing range checks.

## Quantified effect

- Static slot array: 1,572,864 B → 1,048,576 B.
- Static BSS capacity saving: 524,288 B (512 KiB).
- Source-derived required free-block bytes: 1,554,456 B → 1,036,304 B.
- Total Buddy metadata requirement using the CI #242 topology:
  1,564,800 B → 1,046,648 B.
- Slot capacity remains 65,536 and required slot count remains 64,769.
  Slot-count utilization therefore remains 98.83%; this is not a capacity
  reduction or a proof of a smaller worst-case free-list bound.

## Invariants preserved

- No change to buddy block geometry, split/merge order or allocation policy.
- No reduction of metadata capacity and no silent truncation.
- Existing metadata-full errors and deterministic PMM fallback remain intact.
- Existing alignment, range, bitmap, overlap and corruption audits remain active.
- Allocation ownership, frame lifetime and exactly-once release semantics remain
  unchanged.
- All nine QEMU profiles, including four capacity-fallback injections, remain
  mandatory.

## Acceptance criteria

1. Compile-time assertion proves `size_of::<BuddyFreeBlockSlot>() == 16`.
2. Rust unit test verifies empty/occupied round-trips for every `u8` order,
   including invalid values that the allocator must reject.
3. Host memory-core tests, compile-fail documentation test and freestanding
   target check pass.
4. Strict Rustfmt and both Clippy jobs pass without new warnings in the changed
   crate.
5. ELF/static-workspace inventory confirms the exact 1,048,576-byte symbol.
6. Physical-memory and cross-profile accounting reconcile the new element size.
7. All nine QEMU profiles pass; all four capacity-fallback profiles still prove
   PMM restoration and allocation/release probe success.

No allocator capacity reduction, device-profile admission change, production
CR3 activation or runtime occupancy counter is authorized by this ADR.
