# ZyrOS 0.0.61 — DMA mapping lifecycle state machine (candidate)

## Test fixture correction

- Use the aligned, non-overlapping synthetic BuddyAllocator range `0x5_C000` in the ToDevice lifecycle test. The previous `0x5_6000` base was not aligned to the 16 KiB four-frame region requirement.

## Added

- `DmaMappingState`: `Mapped`, `DeviceReady`, `InFlight`,
  `DeviceComplete`, and `CpuVisible`.
- `DmaMappingStateError` for invalid transitions and unnecessary CPU sync.
- Checked transition methods on `DmaPlatformMapping`.
- `can_unmap()` to reject release while a transfer is in flight or before
  required post-transfer CPU synchronization.
- Mutable mapping references in synchronization operations so successful
  platform synchronization can advance the lifecycle state.

## Lifecycle rules

- Pre-transfer synchronization: `Mapped` -> `DeviceReady`.
- Device start: `DeviceReady` -> `InFlight`.
- Confirmed completion/quiescence: `InFlight` -> `DeviceComplete`.
- Post-transfer CPU sync for `FromDevice` / `Bidirectional`:
  `DeviceComplete` -> `CpuVisible`.
- `ToDevice` does not require post-transfer CPU sync.
- Unmap is rejected while `InFlight`; device-write directions require
  `CpuVisible` after completion.
- Failed synchronization or unmap preserves the previous state.

## Safety boundary

This is a portable software state machine and contract improvement. State
transitions are driver assertions; they do not independently observe hardware
completion or prove device quiescence. No architecture-specific cache
instructions, IOMMU backend, hardware DMA engine, device driver, production
PMM activation, or boot-path integration is included. Exact-commit CI remains
required for acceptance.
