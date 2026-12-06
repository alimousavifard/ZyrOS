# ADR-019: Late-Boot Global Buddy Runtime Activation

- **Status:** Accepted for the bounded single-BSP boot integration; CI #127 passed on 6 December 2026
- **Date:** 6 December 2026
- **Supersedes:** No prior ADR
- **Related:** ADR-018, `docs/architecture/ZYROS_0.0.81-GLOBAL-BUDDY-RUNTIME-INTEGRATION.md`

## Context

The accepted 0.0.80 baseline provides a two-phase
`PreparedClaimedBuddyZoneManager` API. CI #127 on commit `2ab034e` proves the
normal, IST and Exception boot profiles commit 57 source-derived zones covering
64,790 4 KiB frames, audit the committed manager, and allocate/free a frame
through Buddy. The CR3 rollback profile intentionally remains PMM-owned.

The kernel already implements `PhysicalFrameBackend` for
`ClaimedBuddyZoneManager`, and `KernelFrameProvider` is generic over that
backend. Most existing boot-time consumers still take the concrete PMM type,
so switching the allocator at the start of boot would require a broad and
unnecessarily risky refactor.

## Decision

Use PMM as the bootstrap allocator, complete all current PMM-dependent boot
operations, then perform one late, irreversible handoff to a global
`ClaimedBuddyZoneManager`. The new manager is used through the existing generic
frame-provider path for a bounded runtime exercise before the kernel halts.

This proves real complete-inventory activation without prematurely migrating
every existing PMM-specific subsystem.

### Pre-commit requirements

- PMM accounting is consistent and quiescent; no issued frame token remains
  allocated to a caller.
- Interrupts are disabled and only the BSP is active.
- No DMA/device client or external CPU consumer is active.
- The active HHDM is the only intentionally retained physical access path, and
  access through it is serialized by the allocator owner.
- Every plan, reservation, HHDM coverage, and metadata capacity is revalidated.
- Every zone is prepared into a disjoint metadata slice.
- `PreparedClaimedBuddyZoneManager::new` succeeds for the exact full plan set.

The handoff API does not inspect aliases, DMA, or device references. The unsafe
caller must establish those platform preconditions independently.

### Commit

Commit all zones through the 0.0.80 batch manager. Publish the domain transfer
only after every committed output slot is initialized. After publication, the
Buddy manager is the sole allocator for the transferred inventory.

The owner claim is permanent. PMM reconstruction is allowed only before
commit. Any post-commit invariant failure is fail-closed and must not attempt
PMM rollback.

### Bounded storage

Use only reserved KernelImage BSS for Buddy metadata and manager descriptors.
The current QEMU profile fits the existing 65,536 free-block slots, 2,048
bitmap words, and 128-zone descriptor capacity. Capacity is checked before
handoff. A larger or unsupported inventory remains on PMM.

Do not introduce a dynamic metadata arena or allocate metadata from the
inventory being transferred in this ADR.

### Backend integration

Reuse the existing `PhysicalFrameBackend` implementation for
`ClaimedBuddyZoneManager` and the existing `KernelFrameProvider`. Do not create
a duplicate frame-provider abstraction.

After commit, test audit, bounded allocation, uniqueness, HHDM zero-fill,
release, reuse, and final aggregate quiescence. CI #127 currently proves one
order-zero allocation and release. C1.1 extends this to simultaneous orders
0–3, disjointness, alignment, reverse release, and full coalescing. Keep manager,
claim set, plans, and metadata workspaces alive for the complete manager lifetime.

## Consequences

- 0.0.80 now proves complete source-derived multi-zone Buddy ownership in
  the bounded single-BSP boot path (CI #127).
- PMM remains responsible for bootstrap and all current concrete-PMM consumers.
- Buddy activation occurs only after those consumers have completed.
- Capacity failures remain safely PMM-backed before commit.
- Post-commit rollback is intentionally unavailable.
- The kernel remains single-BSP and does not gain SMP, DMA, scheduler, or
  production CR3 activation from this change.

## Deferred

0.0.82 should migrate remaining Kernel frame consumers to backend-neutral
interfaces so Buddy can serve ordinary runtime Kernel operations. Dynamic
metadata, SMP synchronization, remote TLB shootdown, DMA/IOMMU, and CR3
activation require separate designs and acceptance gates.


### C1.1 hardening follow-up

C1.1 adds per-zone plan and committed-zone inventory output so the difference
between 57 zones / 64,790 frames in normal-family profiles and 56 zones /
64,805 frames in CR3 Rollback can be explained from exact physical ranges and
reservations. It also reports the writable+executable intersection for the
reserved 16-page HHDM test alias inherited from Limine. That alias remains a
known W+X condition; candidate allocatable HHDM RW/NX audit is not a substitute
for activating a complete replacement root and removing inherited executable
aliases. These are hardening tasks, not claims already satisfied by C1.0.
