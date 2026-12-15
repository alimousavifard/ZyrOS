# ADR-051: Transactional NX hardening for active page-table HHDM aliases

- **Status:** Accepted for the bounded single-BSP, IF=0, QEMU-only active-table NX transaction after exact-commit CI Run `49592809932`; no production HHDM or CR3 activation is authorized.
- **Date:** 2026-12-15
- **Scope:** WP05 Gate A.2.2.1 prerequisite; QEMU validation path only.
- **Related:** ADR-024, ADR-025, ADR-026, ADR-031, ADR-049, ADR-050, ADR-052.

## Exact-commit acceptance evidence — Run 49592809932

Run `49592809932` tested exact source commit
`1d5c093728f9d477a01f740ad494dfa809b77d2b` and passed the complete CI. The
deterministic active-PTE A/D probe passed in all eight specialized QEMU
profiles; publication and rollback each required two retries, preserved both
injected A/D bits and rejected an unexpected software state. The real
active-table NX transaction committed 11/11 entries with 11 local
invalidations and zero naturally observed CAS retries. The dedicated rollback
profile injected failure after five invalidations, restored 11/11 PTEs,
completed 11 rollback invalidations and restored the alias audit.

All nine QEMU profiles passed. Stack high-water was 23,736 B and minimum
headroom was 41,544 B. The Production ELF is byte-identical to the CI #313
baseline (480,304 B; PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B).
The validation image grew in `.text`/`.rodata` for the CAS probe but gained no
BSS; its `.bss` remains 1,544,192 B.

This ADR is accepted only for the QEMU-only, single-BSP, IF=0 NX transaction.
It does not authorize APIC mapping PTE publication, APIC/IOAPIC MMIO access,
interrupt enablement, SMP or Production CR3 activation.

## CI #313 stack telemetry and active-table rollback acceptance evidence

Run `49537074738` tested exact source commit
`7e59ee1ed86908ff129e51d51c9b72790b1df1fd`. The parser/schema correction
passed, all 443 Python regressions passed, and all nine QEMU profiles completed.
The active-table NX transaction committed on 11 frames. In the dedicated
rollback profile, failure was injected after five invalidations; all 11 PTEs
were restored, all 11 rollback invalidations completed, and the original alias
topology was verified. Bootstrap stack high-water remained 23,736 B with
41,544 B headroom.

CI #313 still tested the volatile PTE update implementation described below;
it does not close the A/D atomicity requirement. ADR-052 selects a bounded
strong compare-exchange/retry protocol and adds a deterministic stack-local
race probe. This implementation was included in commit `7d75fa7`, but exact
CI Run `49587521964` stopped at Kernel Rustfmt before Rust compilation or QEMU.
The candidate is not accepted until a fresh exact-commit CI validates it.

## CI #312 active-table NX commit runtime result and telemetry-parser follow-up

Run `49532606318` tested exact source commit
`6bf92c34b8cd6aa74eecff045ab028d14d06cba5`. Both Rustfmt workspaces,
439 repository Python tests, Project Metadata, dependency governance (86
packages, zero policy failures), Memory Core, Hosted Platform, Clippy,
Production Kernel Release, ELF/W^X, normal/exception ISO generation and
Normal QEMU passed.

The exception-test QEMU guest completed the active-table alias inventory and
NX commit. The current inventory contained 11 active table frames, each with
one 4 KiB identity HHDM alias. All 11 aliases were executable before the
transition; no non-HHDM executable aliases, large executable leaves, user
aliases or duplicate PTE slots were reported. The transaction emitted
`frames=11 ptes_updated=11 tlb_invalidations=11
executable_aliases_before=11 executable_aliases_after=0
cross_frame_duplicate_pte_slots=0 mutation=NX-only status=committed`.
All nine commit checkpoints were observed, with 41,544 bytes bootstrap-stack
headroom. Detached APIC mapping/reclamation, active transaction planning,
Buddy HHDM NX audit, PMM quiescence, Buddy runtime tests and the controlled
INT3 exception handler also completed.

The QEMU harness observed the expected terminal exception marker and
requested graceful QMP shutdown. The workflow failed afterward because
`scripts/check-stack-telemetry.py` did not register four new Kernel checkpoints:
`buddy_apic_active_plan_prepared`,
`buddy_apic_active_plan_frames_allocated`,
`buddy_apic_active_plan_frames_zeroed` and
`buddy_apic_active_plan_frames_released`. This is a host-side telemetry schema
mismatch, not a guest NX/exception failure. The follow-up adds the phases to
both the parser's accepted order and required Buddy sequence, adds regression
tests for presence/order, and enforces at least 32 KiB headroom at all four
APIC active-plan checkpoints.

The workflow stopped before the later IST, CR3 rollback, dedicated active-table
HHDM NX rollback and four Buddy capacity-fallback profiles. In particular,
CI #312 does not prove the five-invalidation rollback probe. The separate
pre-acceptance hardware A/D issue also remains open: active PTE publication
and rollback still use volatile read/modify/write sequences. The implementation
must use a reviewed atomic compare-exchange/retry protocol or provide a
sufficient architecture-specific proof before this ADR is accepted.

Production ELF remains 480,304 B; PT_LOAD memory 1,807,743 B; allocated
NOBITS 1,425,408 B. Validation ELF is 643,256 B; PT_LOAD memory 2,127,615 B;
allocated NOBITS 1,609,728 B. Validation `.bss` is 184,320 B above Production;
139,264 B is accounted for by the named Buddy test pool and alias inventory,
while the remaining 45,056 B requires linker-map reconciliation. Bootstrap
stack high-water is 23,736 B and headroom is 41,544 B.

## CI #311 exception-test feature-gating follow-up

Run `49518310074` tested exact source commit
`8fa1de89b6577dd4f7718cb76695378745f2af86`. Repository regressions (436),
Project Metadata, both Rustfmt workspaces, resolved dependency governance
(86 packages, zero policy failures), Memory Core host (89 tests plus one
compile-fail doc test), QEMU telemetry (90 tests plus one compile-fail doc
test), freestanding Memory Core, Hosted Platform (33 tests), both Clippy jobs,
Production Kernel Release, ELF/W^X, normal ISO and Normal QEMU all passed.

The exception-test kernel build failed with E0425 because
`ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS` is defined only
under `qemu-hhdm-nx-rollback-test`, while the rollback-success reporting `if`
was compiled unconditionally. `qemu-exception-test` does not imply the
dedicated rollback-test feature. The non-rollback path already sets the
verification boolean to false; it does not need to compile the report block.

The correction places the success-report block under the same rollback
feature gate and removes the unnecessary false binding. It is a validation
feature-scope fix only. It does not alter the NX transaction or PTE writes.
A focused Python regression test checks that the constant, injection call and
success-report block all share the same feature gate.

The exception build failed before the validation ELF, exception ISO and
specialized QEMU profiles. No active-table NX rollback or normal commit
runtime proof exists yet.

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

The CI #313 implementation still changes active paging entries through
volatile read/modify/write sequences and restores software-controlled bits
while copying observed Accessed/Dirty bits. x86 hardware sets A/D during
translation and writes; these bits are hardware-managed and sticky. ADR-052
selects an aligned `AtomicU64` strong compare-exchange/retry protocol that
preserves the latest A/D bits on both publication and rollback. Commit
`7d75fa7` implements that candidate, but Run `49587521964` stopped at Kernel
Rustfmt before exact-commit Rust and QEMU acceptance. This is independent of
the earlier formatting and stack-parser failures.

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

The original ten-frame topology observed during this design review can be hardened without allocating new page
tables, splitting leaves or consuming Buddy frames. The bounded transaction
adds only stack-local snapshots and plans to the validation build. A.2.2.1
remains unaccepted until exact CI proves formatting, compilation, rollback,
post-audit and stack-budget requirements. A.2.2.2 remains NO-GO until then.
