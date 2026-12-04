# ZyrOS 0.0.54 — Buddy plan geometry hardening (candidate)

## Added

- Store the exact frame size in `MemoryZonePlan`.
- Make plan byte-length and end-address helpers reject a mismatched frame size.
- Add `BuddyAllocatorError::FrameSizeMismatch`.
- Reject a frame-size mismatch before the unsafe Buddy constructor can mutate
  caller-owned free-block or allocation-bitmap workspaces.
- Add `MemoryZonePlan::into_buddy_zone`, preserving the planner-assigned
  `BuddyZoneClass` through construction.

## Regression tests

- A plan generated with 4 KiB frames cannot be built using 8 KiB frames, even
  when the base address is aligned to both sizes.
- Mismatch rejection leaves caller-provided Buddy metadata unchanged.
- The class and physical geometry survive the plan-to-BuddyZone bridge.

## Safety boundary

This candidate does not transfer physical-memory ownership, replace the
production PMM, or enable Buddy in the kernel boot path. The unsafe bridge still
requires the caller to prove exclusive ownership of the complete physical
range and to provide dedicated metadata workspaces.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.
