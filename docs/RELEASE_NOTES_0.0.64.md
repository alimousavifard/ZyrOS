# ZyrOS 0.0.64 — PMM accounting and token-quiescence audit (accepted)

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

The maintainer reports that GitHub Actions #84 passed on commit `b856677`
in 3m 38s and produced `zyros-0.0.64-iso` (1.42 MB) and
`zyros-boot-diagnostics` (23.2 KB). This acceptance applies to the 0.0.64
accounting-audit milestone; it does not claim that Buddy is active in normal boot
or that a production ownership handoff has been completed.
