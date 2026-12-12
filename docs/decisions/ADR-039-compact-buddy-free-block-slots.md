# ADR-039: Compact Buddy free-block slot representation

- **Status:** Accepted — exact-commit CI #243.
- **Decision date:** 2026-12-12
- **Baseline:** CI #242, source `eb7ec8ed4101945cfc195fbbf256cf6baf51a504`.
- **Acceptance:** CI #243, source `2e46d1aff65e8a6ae9b89e308859f51499923207`,
  GitHub Actions run `48840697858`.

## Context

The CI #242 resource inventory measured `BuddyFreeBlockSlot` at 24 bytes
because it stored `Option<FreeBlock>`. The static workspace contained 65,536
slots and reserved 1,572,864 bytes (1.5 MiB). The #242 topology required
64,769 slots, leaving 767 slots of capacity. That count was a source-derived
requirement, not live free-list occupancy or a peak-fragmentation measurement.

## Decision

Replace the nested `Option<FreeBlock>` payload with an explicit C-layout
record:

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
order values. No `order` or frame-index sentinel is overloaded, so invalid
orders remain visible to the allocator's existing range checks.

## Quantified result

CI #243 confirmed:

- Static slot array: 1,572,864 B → 1,048,576 B.
- Static capacity saving: 524,288 B (512 KiB).
- Slot capacity remains 65,536.
- Current PMM inventory requires 64,898 free-block slots.
- Remaining capacity: 638 slots (0.97%); utilization: 99.03%.
- Current Buddy metadata requirement: 1,048,720 B.
- The smaller Kernel Image made more physical frames available: the source-
  derived requirement increased from 64,769 slots in #242 to 64,898 in #243.
  This is a useful resource recovery, but it also reduces the remaining slot
  headroom from 767 to 638.

The current required free-block slot payload is
64,898 × 16 = 1,038,368 bytes. The 65,536-slot backing array remains fixed at
1 MiB. The CI #243 ELF file is 548,736 bytes; its `.bss` is 1,544,192 bytes.
These are distinct image/accounting domains and must not be added to the PMM
frame inventory.

## Invariants preserved

- No change to Buddy block geometry, split/merge order or allocation policy.
- No reduction of metadata capacity and no silent truncation.
- Existing metadata-full errors and deterministic PMM fallback remain intact.
- Existing alignment, range, bitmap, overlap and corruption audits remain active.
- Allocation ownership, frame lifetime and exactly-once release semantics remain
  unchanged.
- The nine QEMU profiles, including four capacity-fallback injections, remain
  mandatory.

## Acceptance evidence

- Compile-time assertion proves `size_of::<BuddyFreeBlockSlot>() == 16`.
- Rust unit test verifies empty/occupied round-trips for every `u8` order,
  including invalid values that the allocator must reject.
- CI #243 passed 260 Python repository regressions, 89 host memory-core tests,
  one compile-fail documentation test and the hosted-platform test suite.
- Strict formatting, both Clippy jobs, dependency governance, Kernel build,
  ELF/W^X validation and ISO creation passed.
- ELF/static-workspace inventory confirms the exact 1,048,576-byte symbol.
- Physical-memory and cross-profile accounting reconcile the 16-byte element.
- All nine QEMU profiles passed, including CR3 rollback, HHDM NX rollback and
  all four capacity-fallback profiles.

No allocator capacity reduction, device-profile admission change, production
CR3 activation or runtime occupancy counter is authorized by this ADR.


## Revalidation — CI #245

The exact-commit CI #245 production/validation split revalidated the 16-byte
slot representation. The normal production profile exposes 64,952 allocatable
frames and requires 64,952 Buddy free-block slots, leaving 584 of 65,536 slots
(99.11%). The total Buddy metadata requirement is 1,049,600 bytes. The eight
specialized QEMU validation profiles continue to report their own
source-derived topology requirements. This remains a capacity requirement,
not live occupancy or a temporal peak, and it does not authorize reducing the
65,536-slot capacity.
