# ADR-028: Post-resume candidate page-table retention audit

- Status: Accepted after exact-commit CI #143
- Date: 2026-12-07
- Baseline: CI #143, commit `ac547545deb0b1fef24d89cb12c3f9948b89c112`
- Related: ADR-027 resumable test-only CR3 rollback probe

## Context

C1.3.5 proves that the dedicated CR3 rollback profile can restore the old CR3
and return through `IRETQ` to its interrupted Rust continuation. The existing
continuation records that candidate page-table frames remain retained, but the
retention claim is based on accounting captured before the CR3 transition.
After the exception return, the candidate hierarchy itself should be checked
again before the test profile halts.

## Decision

Strengthen only the `qemu-cr3-rollback-test` profile with a post-resume audit:

1. Recapture the active paging state and current stack pointer after `IRETQ`.
2. Verify that the old CR3 is active and the detached candidate root remains
   distinct and unchanged.
3. Verify the candidate page-table workspace capacity, used/available counts,
   mapping count, active-slot count, presence of every retained frame token,
   unique/aligned physical frame addresses, and root-slot identity.
4. Compare candidate and active translations for the kernel entry and the
   resumed bootstrap-stack pointer. Require matching physical addresses and
   effective permissions, with executable/read-only/supervisor kernel code and
   writable/NX/supervisor stack permissions.
5. Capture PMM accounting again and require a consistent inventory with
   exactly the candidate workspace frames still allocated, no outstanding
   Buddy claims, and maskable interrupts disabled.
6. Keep candidate page-table frames retained until the test profile halts.
   Reclamation remains explicitly deferred.

## Scope and non-goals

- This is a post-resume integrity audit for the dedicated QEMU test profile.
- It does not release candidate page-table frames.
- It does not set production `rollback_mechanism_verified` evidence to true.
- It does not change the ordinary boot `NO-GO` decision.
- It does not prove SMP TLB shootdown, scheduler safety, device quiescence, or
  production process isolation.
- The audit compares candidate mappings with the active old-root mappings; it
  does not claim that the candidate root is safe for general production use.

## Acceptance criteria

- All existing Normal, Exception, IST1, CR3 Rollback, and HHDM NX Rollback QEMU
  profiles continue to pass.
- The CR3 rollback profile emits a post-`IRETQ` PMM retention record.
- Allocated PMM frames equal the candidate frame workspace capacity.
- Present workspace tokens equal capacity; physical frame addresses are
  aligned and unique; slot zero matches the candidate root; active slots equal
  used frames; used plus available equals capacity.
- Candidate root and mapping inventory remain unchanged.
- Candidate kernel-entry and resumed-stack translations match the active root's
  physical identities and have their expected effective permissions.
- Buddy claims remain clear, interrupts remain disabled, and quiescence remains
  deferred.
- Exact-commit CI, including metadata, ELF inspection and all QEMU profiles,
  passes.


## Acceptance evidence

Accepted after exact-commit GitHub Actions CI #143. The dedicated CR3 rollback
profile reported `failure_mask=0x0000000000000000`; root identity, workspace
inventory, kernel translation, resumed-stack range and translation, and PMM
retention all passed. The 512 candidate frames remained allocated, the 512-slot
workspace reported 10 used and 502 available slots, all frame addresses were
unique/aligned, the mapping count was 1516, Buddy claims were clear, interrupts
remained disabled, and quiescence/reclamation remained deferred. This acceptance
is limited to the dedicated test profile and does not authorize production CR3
activation or candidate-frame reclamation.
