# ZyrOS 0.0.57 — DMA buffer ownership lifecycle (candidate)

## Added

- `DmaBuffer` as a move-only wrapper around an existing `BuddyAllocation`.
- CPU-owned and device-owned states represented by Rust type-state.
- Validation of the complete physical range against `DmaAllocationConstraints`
  when constructing a DMA buffer.
- A recoverable build error that returns the original Buddy allocation token.
- Platform-defined `DmaDeviceId` and `DmaTransferDirection` metadata.
- A borrowed, non-copyable `DmaDeviceBufferView` for driver-facing physical
  range metadata.
- An unsafe device-completion transition that restores CPU ownership only
  under an explicit hardware and cache-coherency safety contract.

## Tests

- CPU -> device -> CPU ownership round-trip and Buddy release.
- Constraint mismatch returns the original allocation token.
- To-device, from-device, and bidirectional direction metadata.
- Multi-zone manager allocation and release routing through the lifecycle.

## Safety boundary

This candidate does not map or dereference physical memory, perform cache
maintenance, configure an IOMMU, translate physical to bus addresses, pin
buffers, program a device, or enable hardware DMA. The unsafe completion
operation requires the caller to establish device quiescence and perform all
required completion checks, memory ordering, cache maintenance, and relevant
mapping teardown. The production PMM and boot path remain unchanged.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.
