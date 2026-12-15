# ADR-051: Transactional NX hardening for active page-table HHDM aliases

- **Status:** Proposed — CI #310 stopped at Kernel Rustfmt before compilation; formatting-only correction prepared against exact commit `4bbe90f`; A/D atomic-update review and exact-commit QEMU proof pending.
- **Date:** 2026-12-15
- **Scope:** WP05 Gate A.2.2.1 prerequisite; QEMU validation path only.
- **Related:** ADR-024, ADR-025, ADR-026, ADR-031, ADR-049, ADR-050.

## CI #310 formatting follow-up

Run `49511551721` tested exact source commit
`4bbe90f4864af9edab96193e0b75f9b27b390498` and stopped at Kernel Rustfmt
after 1m08s. The 436 Python regressions, Project Metadata and Hosted Platform
Rustfmt passed. Kernel Rustfmt requested removal of trailing commas after
block-valued match arms in `ActiveTableNxCheckpointNamespace::phase` and
standard indentation of the rollback-test `match` expression. No Rust
compilation or runtime validation occurred. The real dependency audit is
after Rustfmt and was not reached; the post-unittest `cargo metadata
unavailable` report is emitted by a test diagnostic, not the workflow audit.

A formatting-only correction is prepared against this exact commit. It does
not alter the transaction. The hardware-managed Accessed/Dirty review below
remains a separate blocker: volatile read/modify/write is not accepted as a
proof that hardware-set A/D bits cannot be lost. The transaction must use an
atomic compare-exchange/retry update, or a documented and tested x86-specific
ordering proof, before acceptance.

## CI #309 implementation attempt

The candidate was pushed as exact source commit
`00ea609291225c74144e9b4d7a8cf9c0e359115d` and tested by GitHub Actions Run
`49504342358`. All 436 Python repository tests and Project Metadata passed;
Hosted Platform Rustfmt passed. Kernel Rustfmt failed on nine formatting
diff blocks in `buddy_page_table.rs`. The workflow stopped before dependency
governance, Rust compilation, Clippy, ELF/W^X, ISO generation, resource
measurement or QEMU. Consequently, no claim is made that this transaction
compiles or that its rollback/commit path has executed.

A narrow formatting-only correction is prepared against the exact tested
commit. It does not alter the decision's NX transaction semantics. The
candidate remains proposed and unaccepted until the complete exact-commit CI
and the 32 KiB stack-headroom checks pass.

## Pre-acceptance hardware A/D update review

The candidate currently changes paging entries through volatile read/modify/write
sequences and restores the software-controlled bits while copying the observed
Accessed/Dirty bits. x86 hardware sets Accessed and Dirty during address
translation and writes; these bits are hardware-managed and sticky. Before this
transaction is accepted, review the read/modify/write ordering for the HHDM
self-mapping PTE and either use an atomic compare-exchange update that retries
when hardware changes A/D, or document and test a sufficient architecture- and
ordering-specific proof that no update can be lost. This is not the CI #309
failure and is not changed by the formatting-only correction.

## Context

CI Run `49393894924` tested source commit
`51f506caefff15a12a9d90fec201636700359348`. The complete read-only alias
inventory observed ten active page-table frames. Each had exactly one 4 KiB
identity HHDM alias with effective RW/Supervisor/Executable permissions. No
non-HHDM executable alias, large executable leaf or user-accessible alias was
reported.

All ten PTEs are stored in the same level-one table at physical address
`0x0ff75000`, with distinct indices `371, 372, 373, 374, 375, 376, 378, 379,
380, 381`. Index 373 maps the table page to itself through HHDM. This
self-mapping remains data-readable and data-writable when NX is set; NX blocks
instruction fetch, not ordinary data access.

The active APIC planner correctly fails closed before any active PTE write or
TLB invalidation. The existing 16-frame Buddy NX transaction only hardens its
own reserved validation zone. A separate active-table transaction is needed.

## Decision

1. Keep the implementation inside the existing `qemu-buddy-page-table-test`
   validation module. Normal Boot and the Production ELF must not gain this
   mutation path or additional BSS.
2. Use a fixed, stack-local capacity of 16 active table frames. If the active
   root contains more than 16 frames, fail closed before mutation. The current
   QEMU root has ten. Add no PMM/Buddy allocation and no permanent workspace.
3. Re-inventory every physical alias for every target frame. Require exactly
   one identity HHDM alias per frame, a 4 KiB leaf, effective RW/Supervisor
   permissions, and an executable state that is to be hardened. Reject
   additional aliases, large leaves, user mappings, missing PTE storage,
   duplicate physical frames and duplicate PTE slots across frames.
4. Prove each PTE storage slot is a naturally aligned 64-bit entry in a known
   active level-one table frame and that the storage mapping itself is exact
   RW/Supervisor memory. Snapshot both the target physical frame and PTE
   storage physical address.
5. Require IF=0, EFER.NXE enabled, and the current CR3/CR4/PCID/paging-feature
   snapshot to remain unchanged. This is a single-BSP QEMU validation phase;
   no AP is online and no remote TLB shootdown is implied.
6. Build and retain every `include_global=true` page invalidation plan before
   the first write. Require `InvlpgCurrentPage` for each HHDM address. Revalidate
   the full CPU snapshot, all ten raw PTEs (ignoring only hardware-managed
   Accessed/Dirty bits), target translations and PTE-storage translations
   immediately before publication.
7. The only permitted PTE mutation is `current_entry | NO_EXECUTE`. Preserve
   all physical-address, RW, U/S, cache, Global and software bits. Publish all
   target entries, issue a compiler/hardware fence, execute all retained local
   INVLPG plans, then verify raw PTEs and effective RW/Supervisor/NX mappings.
8. Re-inventory the active table-frame set and all physical aliases after the
   transition. Require one identity HHDM alias per frame, no executable alias,
   the original unique PTE slots, and unchanged CPU/IF/NXE state.
9. On any post-publication error, first validate that each PTE is either its
   original value or original value with NX set. Restore original software-
   controlled bits while preserving current hardware Accessed/Dirty bits,
   execute all retained INVLPG plans again, and prove original translations
   and the complete executable-alias topology. If rollback cannot be proven,
   fail-stop without proceeding to the APIC planner.
10. In the existing `qemu-hhdm-nx-rollback-test` profile, inject a failure
    after five of ten invalidations, require restoration of all ten PTEs and
    all ten translations, then run the normal NX commit. The other specialized
    profiles run the normal commit only.
11. Require at least 32 KiB bootstrap-stack headroom at every active-table NX
    commit and rollback checkpoint. Report Production and Validation ELF
    footprints separately. No new static BSS, heap or PMM allocation is allowed.

## Non-goals and safety boundary

- This is not production HHDM hardening yet; it is a QEMU-only proof of the
  transaction and its rollback semantics.
- Do not publish APIC/IOAPIC active-root PTEs, dereference APIC MMIO, enable
  interrupts, activate Production CR3, enable IRQ routing or start SMP.
- Do not split large leaves. A large or multiply aliased table frame is a
  hard failure requiring a separately reviewed topology-specific design.
- The self-HHDM PTE remains RW/Supervisor; only its NX bit changes. This keeps
  table memory writable as data while preventing instruction fetch from it.

## Acceptance

Exact-commit CI must pass the repository Python regressions, both Rustfmt
workspaces, dependency governance, Memory Core host/freestanding/telemetry,
Hosted Platform tests, both Clippy jobs, Kernel Release, ELF/W^X, both ISO
builds, Normal QEMU and all eight specialized QEMU profiles. The active-table
NX commit marker must prove all target frames hardened; the HHDM rollback
profile must prove the five-invalidation fault injection and complete restore.
All active-table NX stack checkpoints must retain at least 32 KiB headroom.
The Production ELF must not contain the validation-only transaction, and no
Production BSS increase is accepted.

## Consequences

The current ten-frame topology can be hardened without allocating new page
tables, splitting leaves or consuming Buddy frames. The bounded transaction
adds only stack-local snapshots and plans to the validation build. A.2.2.1
remains unaccepted until exact CI proves formatting, compilation, rollback,
post-audit and stack-budget requirements. A.2.2.2 remains NO-GO until then.
