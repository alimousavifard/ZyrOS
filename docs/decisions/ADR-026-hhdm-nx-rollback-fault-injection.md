# ADR-026: Fault-injection validation for HHDM NX transaction rollback

- Status: Accepted
- Date: 2026-12-07
- Accepted baseline: GitHub Actions CI #136, commit `7ae073619ba815432c6a5ceefbc3595268fd47b3`
- Related: ADR-022 HHDM alias W^X remediation; ADR-024 complete physical-alias inventory; ADR-025 active HHDM NX transaction

## Context

CI #135 verified the successful C1.3.3 transaction:

- all 16 reserved HHDM leaf PTEs are updated with NX;
- all 16 local TLB invalidation plans execute;
- the complete physical-alias post-audit reports zero executable and zero
  writable/executable aliases in the target 64 KiB range.

The transaction contains a fail-closed rollback path. CI #136 adds a dedicated QEMU profile that forces a recoverable failure after five local invalidations, proving that a partially invalidated transaction restores the original PTE mappings, permission/software state and translations.

## Decision

Add a test-only Cargo feature, `qemu-hhdm-nx-rollback-test`, and a dedicated
QEMU profile. In that profile only:

1. Run the same preflight, inventory, snapshot and TLB-plan preparation as the
   ordinary transaction.
2. Publish NX to all 16 target HHDM PTEs.
3. Execute the first five retained local TLB invalidation plans.
4. Inject a deterministic recoverable failure.
5. Invoke the same `rollback_and_verify_hhdm_nx_transaction` path used by
   recoverable production errors.
6. Require all 16 original PTE mappings and permission/software bits to be
   restored, all 16 affected addresses to be invalidated again, effective
   permissions to match the original state, and the complete physical-alias
   summary to equal its pre-transaction value. Verification masks only the
   hardware-maintained Accessed/Dirty bits.
7. After rollback has been proven, run the ordinary non-injected NX
   transaction again. The test profile must finish in the same protected
   RW/NX state as normal boot.

The feature is not enabled by default and must not change normal boot behavior.

## Scope and non-goals

- The fault is injected only in the dedicated 64 KiB reserved Buddy test zone.
- The test runs on the single bootstrap CPU with maskable interrupts disabled.
- It does not prove remote TLB shootdown or SMP safety.
- It does not activate the detached CR3 or change production Address Space
  activation readiness.
- It does not claim system-wide HHDM W^X completion.

## Acceptance criteria

- Host tests, freestanding checks, Kernel build and ELF validation pass.
- The existing four QEMU profiles continue to pass unchanged.
- The new QEMU profile reports the injected point after five successful
  invalidations.
- The rollback report proves 16 restored PTE mappings and permission/software
  bits (with A/D masked during verification), 16 rollback invalidations and an
  exact original alias-audit summary.
- The test-only profile then completes the normal 16-page NX commit and
  zero-executable/zero-W+X post-audit.
- The test-only feature is absent from the default Cargo feature set.
- The exact commit's CI artifacts include the new profile's serial and debugcon
  diagnostics.


## Accepted validation

GitHub Actions #136 passed on commit
`7ae073619ba815432c6a5ceefbc3595268fd47b3`. The dedicated profile reported:

- `published_ptes=16`;
- `injected_after_tlb_invalidations=5`;
- `restored_ptes=16`;
- `rollback_tlb_invalidations=16`;
- `alias_audit_restored=1`;
- `status=verified`.

The same profile then repeated the ordinary NX transaction and its post-audit
reported zero executable aliases and zero W+X aliases in the reserved test
zone. This acceptance is limited to the 64 KiB test zone, the local TLB and the
single bootstrap CPU. It does not prove system-wide HHDM W^X, remote TLB
shootdown, SMP safety or production Address Space activation.
