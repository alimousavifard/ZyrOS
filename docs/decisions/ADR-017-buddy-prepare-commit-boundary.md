# ADR-017: Separate Buddy Construction from Physical-Domain Commit

- **Status:** Proposed for review; implemented as an experimental 0.0.79 candidate
- **Date:** 6 December 2026
- **Scope:** `zyros-memory-core` and the x86-64 boot adapter

## Context

The original `BuddyZonePlanClaim::into_buddy_allocator` API constructed one
allocator and immediately marked the physical-memory handoff domain as
transferred. That behavior is correct for a single zone, but it is too early
for a multi-zone activation sequence: if a later zone fails to construct, an
earlier successful construction has already made PMM rollback unavailable.

A global Buddy manager must not become irreversible after only a subset of
its planned zones has been constructed.

## Decision

Introduce a two-stage API:

1. `prepare_buddy_allocator` constructs a zone allocator and returns a
   `PreparedClaimedBuddyAllocator` that retains the exclusive plan claim but
   does not commit the physical-memory domain.
2. `PreparedClaimedBuddyAllocator::audit` validates the constructed metadata
   without committing ownership.
3. Dropping an uncommitted prepared allocator releases its plan claim.
4. A crate-internal batch manager may invoke the prepared allocator's
   infallible one-way commit transition only after the complete zone set has
   passed preparation and audit.
5. The existing `into_buddy_allocator` convenience API remains available and
   is implemented as prepare followed by commit.

A future multi-zone activation must prepare and audit the complete zone set
before committing any zone. A batch manager and its failure semantics remain
a separate milestone.

## 0.0.79 Boot Rehearsal

The current candidate does not activate Buddy. It:

- Reserves bounded free-block and bitmap workspaces inside linker-owned kernel
  image BSS, which is already covered by the KernelImage reservation.
- Keeps the critical-mapping descriptor workspace in KernelImage BSS with a
  1,024-entry bound, avoiding a corresponding increase in bootstrap-stack use.
- Uses checked cursors to partition the arrays into disjoint per-zone slices.
- Constructs and audits each source-derived zone sequentially.
- Drops each prepared allocator before moving to the next zone.
- Verifies that aggregate workspace cursors match the exact planner summary.
- Restores the original PMM and confirms its accounting.

The current bootstrap workspace capacities are 65,536 free-block slots and
2,048 bitmap words. If a machine exceeds either capacity, the rehearsal is
skipped and PMM remains the active allocator.

## Consequences

### Positive

- Construction and ownership commit are no longer coupled.
- Failed preparation can release its plan claim without poisoning the domain.
- The current boot rehearsal exercises real Buddy allocator construction for
  every source-derived zone without making the handoff irreversible.
- The normal-boot PMM remains authoritative.

### Limitations

- The 0.0.79 rehearsal prepares zones sequentially; it does not hold all
  prepared zones simultaneously.
- It does not construct a live `ClaimedBuddyZoneManager`.
- It does not activate Buddy for normal allocations.
- Static workspace capacity is bounded and must eventually be replaced or
  supplemented by a reviewed dynamic metadata arena.
- Production CR3 activation, SMP synchronization, TLB shootdown and DMA
  ownership remain outside this decision.

## Acceptance Criteria

- Host tests prove prepared construction can be audited and dropped while
  retaining the ability to restore PMM.
- Existing single-zone commit behavior remains covered.
- QEMU constructs and audits every source-derived zone when workspace capacity
  is sufficient.
- QEMU proves `constructed == audited == planned zones`, exact frame and
  metadata cursor parity, `committed=0`, and successful PMM restoration.
- The candidate passes the full hosted, freestanding, build, ELF, ISO and QEMU
  CI workflow before being accepted.

## Deferred Decision

ADR-018 or a subsequent decision must define atomic batch construction and
commit of the complete multi-zone manager, including rollback behavior if any
zone fails preparation or aggregate validation.
