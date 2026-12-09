# ADR-037: Buddy workspace capacity fallback to PMM

**Status:** Proposed; implementation candidate pending exact-commit CI.
**Date:** 2026-12-09

## Context

ZyrOS already performs a reversible PMM-to-Buddy rehearsal before the final
allocator handoff. That rehearsal can discard a Buddy preparation when bounded
metadata capacity is insufficient and reconstruct PMM. The final handoff path,
however, previously treated every batch-preparation error as fatal, even when
the error was a pure workspace-capacity shortage and no one-way ownership
commit had occurred.

A fallback must not turn invalid metadata, corrupt plans, ownership failures,
or partial claims into recoverable conditions. It must also preserve the exact
physical-memory domain and reservation source, rather than silently creating a
new or less-restricted memory inventory.

## Decision

1. Classify actual free-block, bitmap, prepared-descriptor and
   committed-descriptor capacity shortages as `WorkspaceCapacity`.
2. Keep arithmetic overflow, invalid/empty plans, workspace misalignment,
   Buddy construction/preparation failures, manager validation failures and
   claim leaks in distinct fail-closed error classes.
3. Permit PMM fallback only when final pre-commit preparation returns
   `WorkspaceCapacity`. No fallback is permitted after `commit()` or after the
   physical domain's transferred bit is published.
4. Before restoration, drop the prepared batch and claim set, require zero
   claimed zones and zero claim words, and recover the untransferred domain.
5. Reconstruct PMM with the same memory map, frame size and reservation source
   in a separately reserved, RW/NX-audited BSS workspace. Verify the recovered
   accounting against the final pre-handoff PMM snapshot.
6. Allocate and release one frame through the reconstructed PMM, verify its
   alignment and accounting, and retain the PMM/domain claim for the remaining
   non-returning bootstrap phase.
7. Exercise each of the four metadata workspaces in its own QEMU fault-injection
   profile. Keep the existing five QEMU acceptance profiles unchanged.

## Consequences

- Buddy remains the preferred allocator when every required workspace is
  sufficient and all existing validation succeeds.
- PMM remains a safe fallback only before the one-way Buddy ownership commit.
- The fallback workspace itself becomes a permanent kernel-owned reservation
  and must be included in writable-kernel-image, HHDM alias and critical-mapping
  audits.
- The fallback path adds a small fixed BSS metadata reservation; it does not
  change the bootstrap stack size or relax the 2 KiB hard Stack minimum.
- Production CR3 activation remains NO-GO and is outside this decision.

## Validation required for acceptance

- Host memory-core tests prove free-list and bitmap capacity failures release
  claims and permit PMM reconstruction plus allocation/release.
- Four dedicated QEMU profiles prove final-path fallback for each workspace.
- The normal Buddy commit path and all five existing QEMU profiles continue to
  pass, with no ownership, reservation, NX, TLB or rollback regression.
- Rustfmt, Clippy, Kernel/ELF/ISO, repository metadata and hosted platform checks
  pass on the exact commit. Until then this ADR and K-03 remain proposed.
