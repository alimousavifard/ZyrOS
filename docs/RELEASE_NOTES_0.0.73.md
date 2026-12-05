# ZyrOS 0.0.73 — Generic detached page-table backend (candidate)

## Summary

This candidate begins the transition from PMM-specific detached page-table
workspaces to backend-token-generic page-table construction. The normal boot
path remains PMM-backed.

## API and implementation changes

- Parameterize `DetachedPageTable` over `T: PhysicalFrameToken`, retaining
  `PhysicalFrame<'allocator>` as the default type for existing callers.
- Generalize the page-table constructor, `map_4k`, and `verify_mapping` over
  the concrete backend token.
- Add `validate_empty_workspace` for backend-neutral empty-root and workspace
  checks.
- Add unsafe `into_empty_frame_workspace`, which transfers the still-owned
  token slice back to the caller without freeing or changing token ownership.
- Keep `validate_reclaimable` and `into_reclaimable_frames` specialized for
  PMM until a backend-neutral retirement transaction is designed.
- Add `KernelFrameProvider::free_frame_workspace`; a rejected release returns
  the slot index and backend error containing the original move-only token.
- Add a generic compile-time page-table contract probe for any
  `PhysicalFrameBackend`.
- Extend the real PMM/HHDM QEMU smoke test to exercise workspace release.

## Validation status

The source-level metadata, patch, and archive checks are expected to run
locally. Rust compilation, freestanding checks, ELF inspection, ISO generation,
and QEMU validation remain pending until the exact candidate is pushed.

## Safety boundary

The generic builder trusts unsafe caller proof that all supplied tokens come
from the same backend instance and validated physical-memory domain, each
represents one 4 KiB frame, and the complete frame is covered by the active
HHDM. The builder does not prove Buddy HHDM coverage. The generic workspace
handoff does not release tokens; the caller must return each token to the exact
backend that issued it. `RegisteredAddressSpace` and PMM-specific reclamation
remain unchanged. Buddy is not activated for normal boot. No CR3 activation,
TLB shootdown, SMP synchronization, DMA coherency, or production process
isolation is introduced.
