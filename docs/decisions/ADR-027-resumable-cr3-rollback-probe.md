# ADR-027: Resumable test-only CR3 rollback probe

- Status: Accepted
- Date: 2026-12-07
- Baseline: CI #138, commit `f554f0631d45e1177cc3a04080856b60b3fcd463`
- Related: ADR-026 HHDM NX rollback fault injection; existing CR3 activation and rollback primitives

## Context

The existing `qemu-cr3-rollback-test` loads a detached candidate CR3, raises a
controlled invalid-opcode exception, and verifies that the exception dispatcher
restores the old CR3 before diagnostics. The current exception dispatcher is
non-returning, so the test proves restoration but does not prove that the
interrupted kernel continuation can resume through `IRETQ` under the restored
root.

## Decision

Strengthen only the dedicated QEMU CR3 rollback profile:

1. Arm a one-shot resume authorization only in the
   `qemu-cr3-rollback-test` build.
2. On exception entry, restore and verify the old CR3 before dereferencing the
   saved exception frame or performing diagnostics, preserving the existing
   rollback-first rule.
3. Permit return only for vector 6 (`#UD`), ring 0, zero error code, a verified
   two-byte `UD2` opcode at the saved RIP, and a rollback outcome proving that
   the exact candidate CR3 was active and the old CR3 was restored.
4. Advance the saved RIP by exactly two bytes and return a one-bit status to the
   assembly entry stub.
5. The assembly stub restores the original GPRs and exception stack, removes
   the synthetic vector/error-code pair, and executes `IRETQ`.
6. The resumed caller recaptures CR3 and verifies the exact old root plus PCID
   and cache-control bits, confirms maskable interrupts remain disabled, and
   records that candidate page-table frames remain retained.
7. Every other exception remains non-returning and fail-closed. The default
   feature set and ordinary boot behavior remain unchanged.

## Scope and non-goals

- This is a test-only exception-return path for one deterministic `UD2` probe.
- It does not set production `rollback_mechanism_verified` evidence to true.
- It does not change the normal boot `NO-GO` decision.
- It does not activate a candidate address space for normal kernel operation.
- It does not prove remote TLB shootdown, SMP safety, interrupt-controller
  behavior, scheduler interactions or production process isolation.
- Candidate page-table frames remain allocated until the test profile halts.

## Acceptance criteria

- The existing normal, Exception, IST1, CR3 Rollback and HHDM NX Rollback
  QEMU profiles continue to pass.
- The CR3 rollback profile observes the candidate root active before the
  injected `#UD`, restores the exact old CR3, verifies the `UD2` instruction,
  returns through `IRETQ`, and resumes the caller.
- The resumed caller verifies CR3 root, PCID/cache bits and IF=0.
- A serial completion record and a dedicated debugcon marker are required by
  `scripts/test-qemu.sh`.
- No non-test build can return from the common exception dispatcher.
- Exact-commit CI, including ELF inspection and all QEMU profiles, passes.

## Acceptance evidence

Accepted after exact-commit GitHub Actions CI #138. The dedicated QEMU profile
reported candidate CR3 active before the controlled `#UD`, exact restoration of
the old CR3, verified two-byte `UD2` advancement, successful `IRETQ` return to
the caller, the old root active after return, and maskable interrupts disabled.
The profile also records candidate page-table frames as retained until halt.
This acceptance is limited to the test-only rollback probe; production CR3
activation remains `NO-GO`.
