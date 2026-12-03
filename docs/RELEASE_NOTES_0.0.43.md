# ZyrOS 0.0.43 — Shared physical-frame mapping integration

## Scope

- Connect the bounded `SharedPhysicalFrameRegistry` to the registered x86-64
  detached address-space adapter.
- Add `RegisteredAddressSpace::map_shared_4k`, which retains one independent
  reference before installing a mapping and rolls that reference back when a
  failed operation proves the leaf absent. If the leaf may remain or rollback
  fails, the error returns the still-live reference for caller recovery.
- Return one non-copyable reference token for every successful shared mapping.
  The caller must preserve that token until the corresponding mapping is
  removed.
- Add `RegisteredAddressSpace::unmap_shared_4k`, which verifies that the
  supplied reference identifies the physical frame currently mapped at the
  requested virtual address before removing the leaf.
- Release the mapping reference after successful unmapping. If PMM release
  fails after the leaf has been removed, return the reference and explicitly
  report `mapping_removed == true` so the caller can retry the registry release
  without attempting a second unmap.
- Keep the implementation bounded and allocation-free.

## QEMU coverage

- Attempt a shared mapping at an occupied leaf and verify the temporary
  reference is rolled back.
- Map one registry-owned physical frame into two independent detached roots at
  the same virtual address.
- Verify both translations resolve to the same physical frame and the registry
  count includes the owner plus both mapping references.
- Pass one mapping token to a different physical mapping and verify the
  operation rejects it without removing the mapping or consuming the token.
- Remove the first alias and verify the frame remains allocated.
- Remove the second alias and verify only the explicit owner reference remains.
- Release the owner reference and verify the frame returns to the PMM and the
  registry becomes empty.

## Safety and integration boundaries

- The page-table roots remain detached. No active CR3 operation or TLB
  invalidation is performed.
- The caller owns each returned mapping-reference token and must not drop or
  lose it before unmapping. Losing a token leaks a reference safely rather
  than permitting premature frame reclamation.
- A failed map returns a token when the page-table walk cannot prove the leaf
  absent. The caller must inspect `mapping_may_be_installed()` before deciding
  whether to unmap or release that token.
- The API covers 4 KiB mappings only. Large-page sharing is not included.
  Unmapping rejects a translation that is not a 4 KiB leaf.
- No SMP synchronization, TLB shootdown, context switching, process execution,
  or production isolation guarantee is introduced.
- The shared-frame registry remains caller-owned fixed-capacity storage; no
  heap allocation is added.

## Validation status

The project maintainer confirmed that the corrected 0.0.43 commit passed the
Build kernel and boot-test in QEMU GitHub Actions workflow. The 0.0.43 milestone
is accepted; its active-root, TLB shootdown, and SMP limitations remain as
listed above.
