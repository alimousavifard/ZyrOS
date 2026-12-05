# ZyrOS 0.0.71 — Common physical-frame backend contract (candidate)

## Summary

Introduce a static, frame-granular contract implemented by both the current
physical memory manager (PMM) and the detached claimed multi-zone Buddy manager.
The contract retains each backend's concrete token and error types instead of
erasing their ownership and lifetime semantics.

## API additions

- `PhysicalFrameToken`: shared read-only access to a frame's physical start
  address.
- `PhysicalFrameReleaseFailure`: a common recovery contract that returns the
  original token after a failed release.
- `PhysicalFrameBackend`: associated token/error types plus frame-size,
  allocate, release, and audit operations.
- `PhysicalFrameBackendAccounting`: normalized frame size, total inventory,
  allocated frames, and immediately available frames.
- `PhysicalFrameBackendAuditError`: normalized PMM and Buddy audit failures.

## Implementations

- `PhysicalFrameAllocator` implements the backend contract using its existing
  `PhysicalFrame` token and PMM accounting snapshot. PMM available inventory
  includes never-issued and reusable frames.
- `ClaimedBuddyZoneManager` implements the same contract using its existing
  `ClaimedBuddyPhysicalFrame` token. Buddy available inventory is its audited
  free-frame count.
- Both implementations validate that normalized allocated plus available
  frames equal the total inventory.

## Tests

- A generic host integration helper exercises audit, one-frame allocation,
  token geometry, release, and restored accounting for both implementations.
- The QEMU boot contract runs the same helper against PMM and Buddy using
  synthetic physical addresses only. No synthetic address is mapped or
  dereferenced.

## Safety boundary

This is an abstraction and parity milestone, not a production allocator switch.
PMM remains the normal boot allocator and Buddy remains detached. The trait
requires exclusive mutable access and is not a lock or synchronization
mechanism. It does not map, zero, pin, or dereference frames; maintain TLBs;
establish DMA coherency or IOMMU mappings; or prove external CPU/device
quiescence. The shared allocation method is unconstrained; zone-class and
DMA-placement requests remain backend-specific. A successful accounting audit
is not proof that external references have been retired. Exact-commit
Rust/Cargo, freestanding, kernel Build, ELF, and
QEMU checks remain pending until CI runs on the pushed commit.
