# ZyrOS 0.0.63 — Live Buddy zone-planning audit (accepted)

## Changed

- Add `MemoryZonePlanSummary`, an allocation-free aggregate view of planned
  Buddy zones, including zone count, total frames, largest zone, maximum order,
  and frame size.
- Add `MemoryMapZonePlanner::summarize`, which uses the same memory-map,
  reservation, alignment, and address-range validation as materialized planning
  without requiring an output descriptor array.
- Extend the host integration test to compare the summary with materialized
  plans and the reservation-aware physical-frame allocator.
- Run the summary in the normal boot path using the active PMM's normalized map
  and the same reservation registry. The kernel checks exact frame-count and
  frame-size parity and emits a `[BUDDY-PLAN]` diagnostic.

## Not changed

- The active boot allocator remains `PhysicalFrameAllocator`.
- No `BuddyAllocator` or `BuddyZoneManager` is constructed over PMM-owned ranges.
- No physical-memory ownership transfer, rollback transaction, or allocator
  replacement is implemented.
- DMA, page-table activation, SMP, scheduling, drivers, and system services are
  unchanged.

## Validation status

GitHub Actions #83 passed on commit `6455fb6674fddcb361467d64031061e7f62f5f0b`
(maintainer-provided result). The workflow completed successfully and produced
the `zyros-0.0.63-iso` artifact (1.41 MB) and `zyros-boot-diagnostics` artifact
(22.9 KB). This acceptance applies to the 0.0.63 planning-audit milestone only;
it does not imply that Buddy replaces the active PMM or that ownership handoff
has been implemented.
