# ZyrOS 0.0.58 — DMA platform mapping contracts (candidate)

## Added

- `DmaBusAddress`, a distinct type for device-visible bus addresses.
- `DmaBusConstraints`, covering bus alignment, exclusive address ceiling,
  non-crossing boundary, and maximum transfer size.
- Lifetime-bound `DmaMapRequest` values generated from device-owned buffer
  views.
- `DmaMappingKind` values for identity direct mapping, bus-translated mapping,
  and IOMMU mapping.
- `DmaPlatformMapping`, which validates bus-range overflow and all requested
  bus constraints. Identity mappings must preserve the physical start address.
- `DmaMappingBuildError`, which returns the platform handle when validation
  fails so the adapter can release a resource it already created.
- Unsafe `DmaPlatformOps` contract for map, sync-for-device, sync-for-CPU, and
  retryable unmap operations; sequencing-sensitive sync and unmap calls are
  themselves unsafe and document their quiescence requirements.
- `DmaPlatformUnmapError`, which preserves the still-live mapping token after
  an unmap failure.

## Tests

- Bus-constraint builder validation and boundary/limit checks.
- Physical and bus address domains remain distinct.
- Non-identity IOVA mapping metadata.
- Bus-address overflow returns the platform handle.
- Invalid bus alignment and non-identity direct mapping are rejected.
- Mock platform operation ordering: map, sync for device, sync for CPU, unmap.

## Safety boundary

This is a platform-neutral contract and host-side test layer only. The
`DmaPlatformOps` trait is unsafe to implement because an incorrect mapping or
cache-synchronization implementation can corrupt memory. No x86 DMA backend,
IOMMU driver, cache maintenance implementation, bus-controller integration,
device driver, or hardware DMA transfer is provided. The production PMM and
kernel boot path remain unchanged.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.
