# ZyrOS 0.0.59 — DMA mapping failure and recovery contracts (candidate)

## Added

- `DmaMappingBuildError::into_parts` returns both the validation reason and
  platform resource token so an adapter can clean up a rejected mapping.
- `DmaPlatformOps` now specifies failure semantics for map and synchronization
  operations, not only successful paths.
- Failed map operations must leave no partial mapping or platform resource
  active.
- Failed device/CPU synchronization must preserve the mapping for safe retry
  or teardown; callers must respect the documented device-state requirements.
- Mock platform active-resource accounting and failure injection.

## Tests

- Platform map failure creates no active mapping.
- Bus-constraint rejection after synthetic resource creation cleans up the
  recovered handle.
- Failed sync-for-device preserves the mapping; retry succeeds.
- Failed sync-for-CPU preserves the mapping; retry succeeds.
- Existing failed-unmap retry behavior continues to verify that the live
  mapping token is retained.

## Safety boundary

This is a portable contract and host-test improvement only. No x86 DMA backend,
IOMMU driver, architecture cache maintenance, bus-controller integration,
device driver, hardware DMA transfer, production PMM activation, or boot-path
change is included. Exact-commit CI remains required for acceptance.
