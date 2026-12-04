# ZyrOS 0.0.64 — PMM accounting and token-quiescence audit (candidate)

## Changed

- Add `PhysicalFrameAccounting`, a read-only snapshot of the physical-frame
  allocator's total, issued, allocated, reusable, and never-issued frame counts.
- Check the invariant `issued_frames == allocated_frames + reusable_frames`.
- Detect an issued-frame count beyond the allocator inventory and reuse-workspace
  count inconsistencies.
- Add host tests covering initial, live-token, returned-token, and reused-token
  states.
- Extend the PMM/planner integration test to verify accounting consistency
  and token quiescence before the synthetic memory range is assigned to Buddy.
- Add QEMU boot checks for a quiescent state after token return and a
  non-quiescent state while tokens are live.

## Not changed

- `PhysicalFrameAllocator` remains the active boot PMM.
- No Buddy allocator is constructed over PMM-owned physical ranges during boot.
- No physical-memory ownership transfer, rollback transaction, or allocator
  replacement is implemented.
- A quiescent PMM-token snapshot does not prove that page-table mappings,
  direct-map aliases, shared references, DMA operations, or device accesses
  have ended. Those require separate platform-level audits.
- DMA hardware, page-table activation, SMP, scheduling, drivers, and system
  services are unchanged.

## Validation status

This is a development candidate. Metadata, source-diff, and archive checks are
performed in the packaging environment. Rust compilation, host tests,
freestanding checks, ELF inspection, and QEMU boot tests require the exact-commit
GitHub Actions run. The candidate must not be treated as accepted until that
workflow passes.
