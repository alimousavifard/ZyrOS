# ZyrOS 0.0.56 — DMA physical-allocation constraints (candidate)

## Added

- `DmaAllocationConstraints` with a validated power-of-two start alignment.
- An exclusive physical-address ceiling checked against the actual allocation
  end, allowing a low-address allocation from a larger zone.
- A validated power-of-two non-crossing boundary.
- A maximum contiguous allocation-size requirement.
- `BuddyAllocator::allocate_with_dma_constraints`.
- `BuddyZoneManager::allocate_with_dma_constraints`, combining physical
  requirements with an optional exact zone class.

## Safety and state guarantees

- Candidate blocks are checked before free-list and bitmap mutation.
- Metadata capacity is preflighted before a candidate is selected.
- The manager uses global best-fit among candidates satisfying all constraints.
- Existing unconstrained and address-reachability APIs remain available.

## Explicit non-goals

This candidate does not implement cache coherency, IOMMU setup, bus-address
translation, pinning, scatter/gather, device ownership, hardware DMA engines,
or production PMM/boot-path activation. Exact-commit host tests, freestanding
checks, kernel Build, and QEMU boot tests must pass before acceptance.
