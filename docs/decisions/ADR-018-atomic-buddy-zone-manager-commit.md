# ADR-018: Two-Phase Multi-Zone Buddy Manager Commit

- **Status:** Proposed for review; implemented as an experimental 0.0.80 candidate
- **Date:** 6 December 2026
- **Scope:** `zyros-memory-core` physical-memory handoff and claimed Buddy manager

## Context

The 0.0.79 memory core can construct and audit each source-derived Buddy zone
without committing ownership. Its existing `ClaimedBuddyZoneManager::new`
constructor accepts already-committed `ClaimedBuddyAllocator` values and can
still fail while checking claim-set identity, frame geometry, source-plan
consistency, metadata audits, address overflow and physical-range overlap.

Committing zones one by one and then calling that fallible constructor creates
an unsafe ownership boundary: a later manager-construction failure could leave
the physical domain committed to Buddy without a usable global manager.

## Decision

Introduce `PreparedClaimedBuddyZoneManager` as a pre-commit validation stage.

The prepared manager receives:

- A caller-owned slice of `Option<PreparedClaimedBuddyAllocator>` values.
- A separate caller-owned output slice of `MaybeUninit<ClaimedBuddyAllocator>`.

Its constructor performs all fallible checks before any prepared zone is
consumed:

1. The prepared set is non-empty and its length exactly matches the validated
   source-plan count.
2. Every prepared slot is populated.
3. All prepared allocators refer to the same `BuddyZonePlanClaimSet`.
4. The claim bitset shows the complete plan set is exclusively claimed.
5. Every stored plan index is in range, unique, and matches the exact
   source-derived plan at that index. With an exact-length set, unique in-range
   indices prove complete coverage.
6. The physical domain has not already been transferred.
7. Every zone uses the same frame size and matches its plan's base address,
   frame count, frame size and maximum order.
8. Every allocator passes its Buddy metadata audit and is fully free.
9. Every zone end address is checked, physical ranges are pairwise disjoint,
   and aggregate frames equal the validated PMM inventory.
10. The committed output workspace is large enough.

No plan claim is consumed and no domain ownership bit is changed if validation
fails. The caller may drop prepared values to release claims and restore PMM.

## Commit Protocol

`PreparedClaimedBuddyZoneManager::commit` is intentionally infallible after
successful preparation:

1. Move each prepared allocator into its pre-reserved `MaybeUninit` output slot.
2. During these moves, mark the individual claim as permanently retained but
   do not yet publish the domain-wide transferred flag.
3. After the complete output prefix has been initialized, publish the
   physical-domain transferred flag exactly once with Release ordering.
4. Construct `ClaimedBuddyZoneManager` through a private, already-validated
   constructor. Do not repeat fallible validation after ownership transfer.

The per-zone conversion path performs no allocation, no metadata construction,
no validation and no recoverable operation. If an unexpected panic or abort
interrupts conversion, retained claim bits keep the claim-set gate closed;
the system fails closed rather than reopening PMM over potentially committed
zones.

## Compatibility

- The existing single-zone `into_buddy_allocator` API remains supported.
- The existing `ClaimedBuddyZoneManager::new` remains available for callers
  that already own committed zone allocators.
- Existing allocation, release, aggregate-audit and backend interfaces remain
  unchanged.
- The new prepared manager is exported through the platform-neutral crate and
  the kernel memory facade.

## Ownership and Storage Rules

The caller must provide initially uninitialized `MaybeUninit` output slots.
After the returned manager is dropped, the caller remains responsible for
dropping each initialized allocator in the output prefix. The output storage
must not alias the prepared-zone storage or any Buddy metadata workspace.

The manager is allocation-free and does not itself reserve physical metadata.
The platform adapter remains responsible for ensuring all Buddy metadata is
outside the allocatable inventory and is mapped with suitable permissions.

## Validation

The 0.0.80 candidate adds host tests for:

- Successful preparation and commit of a complete two-zone plan set.
- Global allocation and token-routed release across the committed manager.
- Aggregate accounting returning to a quiescent, fully free state.
- Rejection of an incomplete prepared set before commit.
- Release of prepared claims and successful PMM restoration after rejection.

The exact-commit hosted tests, freestanding check, Kernel build, ELF inspection,
ISO generation and QEMU variants must pass before this ADR is accepted.

## Explicitly Deferred

This decision does not activate the global Buddy manager in normal boot, does
not replace PMM, and does not establish SMP synchronization, remote TLB
shootdown, DMA/device quiescence beyond the existing unsafe handoff contract,
or production CR3 switching. Wiring the complete physical-memory inventory
and its metadata into the manager is a separate integration milestone.
