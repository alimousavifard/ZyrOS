# ADR-029: Per-condition diagnostics for post-resume candidate retention

- Status: Accepted after exact-commit CI #143
- Date: 2026-12-07
- Failure baseline: C1.3.6 candidate commit `1235ec2`
- Acceptance commit: CI #143 · `ac547545deb0b1fef24d89cb12c3f9948b89c112`
- Related: ADR-027 resumable test-only CR3 rollback probe; ADR-028 post-resume candidate retention audit

## Context

The C1.3.6 candidate completed the kernel build and its Normal, Exception, and
IST1 boot profiles. In the dedicated CR3 rollback profile, diagnostics showed
that the candidate CR3 had been active, the old CR3 was restored, the exact
`UD2` was recognized, RIP advanced by two bytes, and the exception path
returned through `IRETQ`. The resumed continuation then failed the combined
candidate-retention audit.

The failing run emitted only a generic failure message. It did not identify
which root, workspace, translation, stack, or PMM predicate failed. The
available artifact therefore cannot establish a more specific root cause.

## Decision

C1.3.7 adds observational diagnostics immediately before the existing
fail-closed post-resume retention decision. It reports:

1. Candidate root, workspace root, root-slot address, active root, expected
   old root, raw CR3, and each root-identity subcondition.
2. Workspace capacity, used and available counts, mapping count, present token
   slots, active slots, used-plus-available arithmetic, unique/aligned frame inventory (including the first missing, malformed, or
   duplicate frame slot), and root-slot identity.
3. Candidate and active kernel-entry translations, physical addresses, page
   sizes, and effective permission bits; missing translations and walker errors are
   distinguished in the serial record.
4. Post-resume RSP, bootstrap-stack bounds, candidate and active stack
   translations, physical addresses, page sizes, and effective permission bits; missing translations and walker errors are
   distinguished in the serial record.
5. PMM consistency, allocated/expected frame counts, total/expected frame
   counts, issued/reusable/never-issued counts, Buddy claim state, and
   interrupt state.
6. A stable failure bitmask for the top-level audit predicates.

The QEMU test script prints these records when the retention audit fails so
that CI logs expose the failing predicate. On success, it continues to require
all existing post-resume success records and the zero failure mask.

## Safety and acceptance boundary

- No existing retention predicate is removed or weakened.
- The same five top-level conditions remain mandatory: root identity,
  workspace integrity, kernel translation, stack range/translation, and PMM
  state.
- Diagnostic output is emitted before the existing fail-closed halt.
- Candidate page-table frames remain retained; this phase does not authorize
  reclamation.
- The test-only CR3 rollback probe remains separate from production activation.
- The normal boot activation decision remains `NO-GO`.
- No claim is made about SMP, remote TLB shootdown, scheduler safety, or
  production process isolation.

## Failure bitmask

The `[CR3-POST-RESUME-CHECKS] failure_mask` uses these bits:

| Bit | Predicate |
|---:|---|
| 0 | Root identity |
| 1 | Candidate workspace integrity |
| 2 | Kernel-entry translation and permissions |
| 3 | Resumed RSP lies inside the bootstrap stack |
| 4 | Candidate/active stack translation and permissions |
| 5 | PMM accounting consistency |
| 6 | PMM allocated-frame count matches candidate capacity |
| 7 | PMM total-frame count matches the handoff inventory |
| 8 | Buddy claim words are clear |
| 9 | Maskable interrupts remain disabled |

A zero mask is necessary but not sufficient by itself; the existing individual
checks and final success marker remain required.

## Validation

The exact-commit CI run must compile the Rust kernel, inspect the ELF, build the
ISO, run host tests, and execute all QEMU profiles. If the audit still fails,
the emitted per-condition records must identify the first failed predicate
without changing its acceptance condition.


## Acceptance evidence

Accepted after CI #143 emitted all six per-condition records in the dedicated
CR3 rollback profile. Each top-level predicate reported success and the failure
mask was zero. The QEMU gate accepted the diagnostics and the retention audit
without removing or weakening any predicate. Candidate frames remain retained
and the production activation decision remains `NO-GO`.
