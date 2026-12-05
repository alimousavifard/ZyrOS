# ZyrOS 0.0.70 — Frame-granular claimed Buddy allocation API (candidate)

## Summary

Add a typed order-zero frame allocation and release interface over the existing
`ClaimedBuddyZoneManager`, then expose it through the portable memory-core crate
and kernel-facing memory facade. This provides a frame-shaped API for future
kernel consumers without switching the normal boot allocator from PMM.

## Implementation

- Add `ClaimedBuddyZoneManager::allocate_frame`, implemented through the
  existing global best-fit order-zero allocation path and optional zone-class
  filter.
- Add the move-only `ClaimedBuddyPhysicalFrame` token, retaining the underlying
  domain-bound allocation and exposing start address, frame size, frame count,
  and order.
- Add `ClaimedBuddyZoneManager::free_frame` and
  `ClaimedBuddyPhysicalFrameFreeError`; failed or foreign releases preserve the
  original token for retry through the correct manager.
- Export the token and error through `zyros-memory-core` and `src/memory/mod.rs`.
- Extend host integration coverage for class filtering, order-zero extent,
  accounting changes, foreign-manager rejection, and token recovery.
- Update the QEMU boot contract to exercise the frame-granular API against
  synthetic physical ranges only.

## Safety and scope boundaries

- This is a development candidate, not a stable OS release.
- The manager remains detached from normal boot allocations; the active boot
  allocator is still `PhysicalFrameAllocator`.
- The token reports physical metadata only. It does not map, clear, zero, pin,
  or dereference physical memory.
- TLB maintenance, page-table lifetime, DMA coherency, bus translation, IOMMU
  mappings, and external device quiescence remain separate responsibilities.
- The unsafe PMM-to-domain handoff still requires the caller to prove that all
  external CPU and device references have been retired.
- Host and QEMU tests use synthetic addresses and never map or dereference them.

## Validation status

Packaging and static checks are performed in the packaging workspace. Rust/Cargo
host tests, the freestanding check, kernel Build, ELF inspection, and QEMU
boot-test variants must pass on the exact pushed commit before this candidate
can be accepted.
