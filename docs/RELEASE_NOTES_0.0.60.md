# ZyrOS 0.0.60 — Direction-aware DMA synchronization semantics (candidate)

## Added

- `DmaTransferDirection::device_reads_buffer()`.
- `DmaTransferDirection::device_writes_buffer()`.
- `DmaTransferDirection::requires_sync_for_cpu()`.
- `DmaPlatformMapping::direction()` and
  `DmaPlatformMapping::requires_sync_for_cpu()`.
- Explicit platform contract for pre-transfer synchronization in all
  directions and post-transfer CPU synchronization only for directions where
  the device writes buffer contents.

## Corrected test semantics

- `ToDevice` tests no longer perform a post-transfer CPU cache synchronization.
- The mock rejects CPU synchronization for `ToDevice`.
- `Bidirectional` tests exercise both pre-device and post-device synchronization.
- Added a direction capability matrix test.

## Safety boundary

This is a portable semantic/API improvement only. No architecture-specific
cache instruction sequence, IOMMU backend, device driver, hardware DMA engine,
production PMM activation, or boot-path integration is included. Exact-commit
CI remains required for acceptance.
