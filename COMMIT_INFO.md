# ZyrOS — K-04F3 post-resume retention-audit extraction

## Accepted source provenance

- Project: ZyrOS
- Kernel package: `0.0.80`
- Accepted base commit: `d8ca3377e953639b5480c11596c438aa84432b6a`
- Accepted CI run: `49119570605`
- Accepted scope: K-04F2 test-only CR3 rollback, post-resume retention audit and profile-independent allocator checkpoint.
- The current candidate is an uncommitted working-tree change based on the exact full-source artifact for the accepted base commit. The manifest records every packaged file, size and SHA-256; it does not claim a new Git commit.

## K-04F2 exact-commit acceptance

Run `49119570605` passed 341 repository Python regressions, metadata and whitespace checks, Rustfmt in both workspaces, the resolved dependency license audit (86 packages, zero policy failures), Memory Core tests (89 plus one compile-fail Doc Test), telemetry Memory Core tests (90 plus one compile-fail Doc Test), the freestanding check, 33 Hosted Platform tests, both Clippy jobs, Kernel Release Build, ELF/W^X checks, ISO creation and all nine QEMU profiles.

The profile-independent `post_allocator_pre_transition` checkpoint is emitted by the unconditional orchestrator after the final Buddy commit / capacity-fallback decision and before the optional CR3 rollback test. The CR3 profile resumed on the original root and emitted a zero post-resume failure mask. All four capacity-fallback profiles restored PMM and passed allocation/release probes.

The production ELF is 446,720 bytes with 1,421,312 allocated NOBITS bytes. The separate validation ELF is 563,720 bytes with 1,609,728 allocated NOBITS bytes. The nine-profile Stack report records 598 observations, a 16,248-byte maximum observed high-water and 49,032-byte minimum headroom. These are Bootstrap Stack observations, not proofs for future SMP, thread or user stacks.

## K-04F3 candidate scope

- Extract the read-only post-IRETQ retention audit from `cr3_rollback.rs` into `cr3_retention_audit.rs`.
- Introduce a typed `Cr3PostResumeRetentionInputs` context with immutable borrows of the candidate hierarchy, active page-table inspector, PMM allocator and claim words.
- Keep CR3 transition preconditions, rollback arming, controlled `#UD`, IRETQ resume verification and dispatch in `cr3_rollback.rs`.
- Preserve all ten independent failure-mask predicates, per-condition diagnostics, root/workspace/frame uniqueness checks, kernel and Stack translations/permissions, PMM accounting, claim cleanup and interrupt checks.
- Preserve the `post_cr3_rollback` Stack checkpoint as the final audit checkpoint.
- Keep the new module and call site gated by `qemu-cr3-rollback-test`.
- Do not reclaim candidate frames, mutate allocator ownership, restore PMM, write CR3, enable interrupts, allocate on the heap or change production activation policy.

## Local validation boundary

- Full Python regression suite: **349/349 passed**.
- `scripts/check-project-metadata.py`: passed.
- Python compilation: passed; Bash syntax: all scripts passed.
- Source manifest: 238/238 file hashes verified in the completed package.
- Python compilation and Bash syntax checks are supplementary source checks only.
- Rustfmt, Cargo/Borrow Checker, Clippy, Kernel/ELF/W^X, ISO and all nine QEMU profiles require exact-commit GitHub CI.
- Production CR3 activation remains **NO-GO** with the existing `RollbackMechanismNotVerified` blocker.


## CI Run 49135534940 — K-04F3 formatting gate

- Checked-out source commit: `299df91de1ba1d4f3cf974dba920768a28893c23`.
- Repository Python regressions: **349/349 passed**.
- Project metadata and committed whitespace checks: passed.
- Kernel workspace Rustfmt: failed; Hosted Platform Rustfmt: passed.
- The workflow stopped at Rustfmt. License resolution, Kernel build, Clippy,
  ELF/W^X, ISO and QEMU were not run in this attempt.
- Exact Rustfmt differences were limited to import ordering, generic-bound
  layout, and expression/call wrapping in `cr3_retention_audit.rs`, plus
  `crate::arch` import ordering in `cr3_rollback.rs`.
- The correction candidate changes formatting only in those two Rust files;
  no retention predicate, diagnostic, ownership operation, CR3 transition,
  allocator behavior or production activation policy is changed.
- The current local environment has no Rustfmt, Cargo, Rust compiler or QEMU.
  The exact-commit GitHub workflow remains the authority for formatting,
  compilation and runtime acceptance.
- Candidate commit title:
  `style(boot): apply rustfmt output to CR3 retention audit`
- Candidate remains uncommitted and K-04F3 remains pending exact-commit CI.
