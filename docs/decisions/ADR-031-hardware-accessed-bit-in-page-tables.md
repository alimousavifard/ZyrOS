# ADR-031: Accept the hardware-managed Accessed bit in intermediate page-table entries

- **Status:** Accepted after exact-commit CI #143
- **Date:** 2026-12-07
- **Failure baseline:** CI #142, commit `7dbbc59905425c8023a5eddeacb41aae2714578e`
- **Acceptance:** CI #143, commit `ac547545deb0b1fef24d89cb12c3f9948b89c112`
- **Related:** ADR-027, ADR-028, ADR-029

## Context

CI #142 completed the kernel build, ELF validation, ISO generation and the Normal, Exception and IST1 QEMU profiles. The dedicated CR3 rollback profile restored the old CR3 and resumed through `IRETQ`, but the post-resume candidate retention audit failed with:

```text
failure_mask=0x0000000000000014
kernel_translation=0
stack_translation=0
```

The root, workspace, stack-range, PMM, Buddy-claim and interrupt predicates passed. Both candidate translations returned `constructed page-table entry failed validation`, while the active root still translated the same kernel and stack addresses.

The detached page-table walker compared every intermediate entry against an exact software-created value containing only the physical child address, PRESENT and WRITABLE. The candidate root had been temporarily loaded into CR3. x86 hardware may set the Accessed bit in intermediate paging-structure entries while traversing that root. The current diagnostic did not print raw intermediate PTE values, so the Accessed-bit cause is a source-supported diagnosis, not a direct raw-entry capture.

## Decision

The implementation candidate:

1. Defines the architectural Accessed bit for x86-64 paging entries.
2. Accepts that bit, and only that bit, in intermediate page-table entries.
3. Continues to reject unrelated flags, including User, NX, Huge, cache-control, Dirty, Global and software-available bits.
4. Applies the same intermediate-entry validation rule consistently to detached mapping, protection, unmap, guard reclamation and translation paths.
5. Adds a boot contract test proving that the Accessed bit is accepted and unrelated flags are rejected.
6. Keeps the production CR3 activation decision at `NO-GO`.

## Safety boundary

- No leaf permission is widened.
- No User-accessible mapping is accepted.
- No NX, cache-control, Huge, Dirty, Global or software-available bit is ignored.
- The candidate root remains test-only.
- Candidate frame reclamation remains deferred.
- A passing flag-policy contract test alone is insufficient; the post-`IRETQ` QEMU retention audit must also pass.

## Acceptance

The exact pushed commit must pass metadata, host tests, freestanding build, ELF validation, ISO creation and all configured QEMU profiles. The CR3 rollback profile must show successful kernel and stack translations, a zero failure mask, verified PMM retention and the existing fail-closed production `NO-GO` decision.


## Acceptance evidence

Accepted after exact-commit GitHub Actions CI #143. The intermediate-entry
Accessed-bit boot contract test passed, all five configured QEMU profiles
passed, and the post-`IRETQ` candidate retention audit reported
`failure_mask=0x0000000000000000`. The accepted rule ignores only the hardware
Accessed bit; unrelated flags remain rejected. Production CR3 activation remains
`NO-GO`.
