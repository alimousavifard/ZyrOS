# ZyrOS 0.0.55 — Physical-address reachability zones (candidate)

## Added

- `MemoryZoneAddressClassPolicy` with two exclusive physical-address limits.
- Separate three-band class mappings for `Usable` and
  `ReclaimedBootloader` memory.
- `MemoryMapZonePlanner::plan_with_address_classes`, which splits free ranges
  at the configured address boundaries before buddy decomposition.
- `BuddyZoneManager::allocate_below_address_limit`, which filters on the
  complete exclusive physical end of each zone.
- `BuddyZoneManager::allocate_with_constraints`, combining an optional exact
  class with an exclusive address ceiling.

## Validation added

- Address-band decomposition at both boundaries.
- Separate class mapping for reclaimed-bootloader memory.
- Rejection of non-increasing and non-frame-aligned address limits.
- Exact exclusive-ceiling behavior.
- Proof that a narrower address limit never selects a zone above that limit.

## Explicit non-goals

This candidate does not implement DMA buffers, cache-coherency management,
IOMMU setup, bus-address translation, pinning, device ownership, or device
drivers. It does not replace the production PMM or change the boot path.
Physical-address reachability alone does not establish DMA safety.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.


## Example policy

A platform can set the first exclusive boundary to `1 << 24` (16 MiB) and the
second to `1 << 32` (4 GiB). It may assign separate classes to each address
band and memory provenance. A 24-bit device requests allocations below the
first limit; a 32-bit device requests allocations below the second limit and
can therefore use zones from both lower bands.
