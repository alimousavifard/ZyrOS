# ZyrOS 0.0.40 — Explicit detached page-table frame reclamation

## Added

- `PhysicalFrameAllocator::validate_owned_frame` verifies allocator identity,
  issued-range membership, frame alignment, and that a token is not already in
  the allocator's reuse workspace.
- `PhysicalFrameAllocator::free_storage_remaining` exposes bounded return
  capacity without exposing the workspace itself.
- `DetachedPageTable::into_reclaimable_frames` consumes a detached hierarchy
  only when mapping and guard counts are zero, no intermediate branches remain,
  the root is empty, all workspace tokens are present and allocator-owned, and
  the PMM can accept the complete batch.
- `ReclaimedPageTableFrames` provides explicit, retryable release of root and
  workspace tokens. A failed release restores the token to its original slot.

## Validation

- Added a QEMU smoke test that maps and unmaps a 4 KiB page, reclaims the empty
  detached table workspace, allocates the same table frames again, and returns
  the test frames.
- Added serial and debug-console marker checks to `scripts/test-qemu.sh`.

## Safety boundary

The handoff is unsafe because callers must guarantee that the detached root was
never loaded into CR3 on any CPU and that no external reference to its table
frames remains. Mapped data frames remain caller-owned and are not released.
Normal boot does not activate a candidate root. No TLB invalidation, active-root
teardown, CPL3 transition, external interrupt enable, or production process
isolation is introduced.

Build and QEMU status: the project maintainer confirms the corrected commit passed the complete GitHub Actions workflow.

## CI follow-up

- Fixed ownership handling in `ReclaimedPageTableFrames::release_all` by
  copying the allocator error reason before consuming `FrameFreeError` to
  recover its frame token.
- Removed unnecessary `unsafe` blocks around `addr_of!` references to the
  linker-provided bootstrap stack symbol.
- These changes address the Rust compiler error E0382 and the two
  `unused_unsafe` warnings reported by CI. The project maintainer confirms the
  corrected commit subsequently passed Build and QEMU.
