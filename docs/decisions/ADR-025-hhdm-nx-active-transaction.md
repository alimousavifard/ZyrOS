# ADR-025: Transactional NX remediation for the reserved HHDM test zone

- Status: Proposed
- Date: 2026-12-07
- Baseline: CI #134, commit `73cd3bf643390d08d6d750aa0f659902dd70dce`
- Related: ADR-022 HHDM alias W^X remediation; ADR-023 NX preflight; ADR-024 complete physical-alias inventory

## Context

The accepted C1.3.2 inventory identifies the complete active alias set for the
reserved 16-frame Buddy test zone:

- 16 HHDM aliases, each a 4 KiB writable, supervisor-only, executable leaf;
- 16 kernel-image aliases covering the same physical frames;
- 16 executable/W+X leaf entries, all belonging to the HHDM virtual range;
- one distinct writable page-table frame containing the affected leaf entries.

NXE is enabled, maskable interrupts are disabled, and the local TLB planner
selects `INVLPG` for each affected address with global translations included.
The inventory also proves that each affected leaf-table entry is writable
through a supervisor HHDM mapping.

## Decision for C1.3.3

Implement a bounded transaction that changes only the NX bit in the 16
identified HHDM leaf entries. The transaction must:

1. Retain a complete snapshot of every target virtual address, PTE address and
   original raw PTE value.
2. Reject executable aliases outside the expected HHDM range, duplicate or
   missing target frames, large leaves, non-writable or user-accessible
   aliases, and unverified leaf-table storage.
3. Construct and retain every local global-safe TLB invalidation plan before
   the first PTE write.
4. Revalidate the CPU paging snapshot, disabled interrupt state and all raw
   PTE values immediately before mutation.
5. Set only bit 63 (NX), preserving the physical address, Present, Writable,
   User, cache, Global and software-defined bits.
6. Publish the PTE writes and execute all retained local invalidation plans.
7. Verify each raw PTE and effective translation, then walk the complete active
   physical-alias set again. The target range must have zero executable and
   zero W+X aliases.
8. On any recoverable failure after mutation, restore every original raw PTE,
   invalidate all 16 HHDM addresses again, and verify the restored permissions
   and complete original alias summary.
9. Fail-stop if rollback or rollback verification cannot be proven complete.

## Scope and non-goals

- The mutation is limited to the dedicated 64 KiB reserved Buddy test zone.
- Do not change the kernel-image aliases.
- Do not split large leaves; reject them.
- Do not change CR3, PCID, PGE or NXE.
- Do not enable the detached candidate address space.
- Do not claim SMP safety. The current TLB executor is local-CPU only, and
  this boot experiment is BSP-only. A future SMP implementation requires a
  remote shootdown and quiescence protocol before changing shared mappings.
- Do not claim that all HHDM mappings in the system are globally W^X-clean.
- Production Address Space activation remains independently NO-GO.

## Acceptance criteria

- Host tests, freestanding checks, Kernel build and ELF validation pass.
- All four QEMU profiles pass on the exact commit.
- The serial report proves 16 PTE updates and 16 TLB invalidations.
- The post-transition full alias inventory proves 32 aliases remain mapped,
  with 16 HHDM pages and 16 kernel-image pages, but zero executable and zero
  W+X aliases in the target physical range.
- Debugcon contains explicit NX-commit and post-alias-audit success markers.
- Any injected or naturally encountered transaction failure either restores
  the exact original PTE state and verifies it, or fail-stops.


## Open validation

The current C1.3.3 candidate implements rollback for recoverable failures, but
the existing four QEMU profiles exercise the successful commit path only. Add
a dedicated fault-injection profile that forces a failure after PTE publication
and proves restoration of all original entries plus all 16 invalidations before
this ADR is moved from Proposed to Accepted.
