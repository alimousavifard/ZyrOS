# ZyrOS — K-04F3 read-only post-resume retention-audit extraction

## Accepted source provenance

- Project: ZyrOS
- Kernel package: `0.0.80`
- Accepted base commit: `d8ca3377e953639b5480c11596c438aa84432b6a`
- Accepted CI run: `49119570605`
- Accepted scope: K-04F2 test-only CR3 rollback, post-resume retention audit and profile-independent allocator checkpoint.
- K-04F3 formatting candidate commit: `85cd5d2dde3d1012502a772bc1935cfe1fabfa99` (CI Run `49137176711`). This commit passed formatting but failed the feature-gated CR3 rollback build; the current source snapshot contains the read-only-inspector correction described below and is not yet exact-commit CI-validated.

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

## CI Run 49137176711 — K-04F3 compile gate

- Checked-out commit: `85cd5d2dde3d1012502a772bc1935cfe1fabfa99`.
- Repository Python regressions: **349/349 passed**; metadata/whitespace and both Rustfmt workspaces passed.
- Dependency governance inspected 86 packages with zero policy failures; Memory Core, telemetry Memory Core, Hosted Platform and both Clippy jobs passed.
- Production Kernel build, ELF/W^X, ISO, Normal QEMU, exception QEMU and IST QEMU passed.
- The feature-gated `qemu-cr3-rollback-test` Kernel build failed with two E0596 errors: `DetachedPageTable::translate` requires `&mut self`, but K-04F3 intentionally holds the candidate hierarchy through an immutable borrow.
- The failing calls were the candidate kernel-entry and post-resume Stack translations in `cr3_retention_audit.rs`. No QEMU CR3 rollback run or complete nine-profile acceptance occurred in this attempt.

## Current correction candidate

- Add a feature-gated `PageTableInspector::for_root` constructor that reuses the validated HHDM and paging geometry while inspecting the retained candidate root through immutable volatile reads.
- Route both candidate translations through that inspector. Keep `DetachedPageTable` borrowed immutably and preserve all ten predicates, diagnostics, PMM/claim/interrupt checks, candidate-frame retention and the final Stack checkpoint.
- Add regression coverage that rejects reintroduction of mutable candidate translation calls.

## Local validation boundary

- Full Python regression suite after the correction: **350/350 passed**.
- Focused K-04F3 regression suite: **10/10 passed**.
- `scripts/check-project-metadata.py`: passed.
- Rustfmt, Cargo/Borrow Checker, Clippy, Kernel/ELF/W^X, ISO and all nine QEMU profiles remain unverified for this correction because the local environment has no Rust toolchain or QEMU. Exact-commit GitHub CI is required.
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
- Candidate commit title at that stage:
  `style(boot): apply rustfmt output to CR3 retention audit`
- This formatting-only candidate was subsequently checked out as commit
  `85cd5d2dde3d1012502a772bc1935cfe1fabfa99` in Run `49137176711`; see the
  compile-gate result and current correction candidate above.

## CI Run 49142733727 — read-only inspector correction formatting gate

- Checked-out commit: `306b8c58c80a14de8978ad399ccc2c5cae15e682` (`fix(boot): inspect retained CR3 root read-only`).
- Repository Python regressions: **350/350 passed**.
- Project metadata check: passed; Hosted Platform Rustfmt: passed.
- Kernel Rustfmt: failed on one formatting-only difference in
  `src/arch/x86_64/paging_inspect.rs` at `PageTableInspector::for_root`.
  Rustfmt requires the root-address predicate to be a single line.
- The workflow stopped at the Rustfmt gate. Cargo/Borrow Checker, Clippy,
  Kernel Build, ELF/W^X, ISO and all nine QEMU profiles were not run.
- No QEMU boot diagnostics or ISO were produced in this run. The uploaded
  artifacts were the full source snapshot and hosted-platform lockfile.
- Local correction candidate: apply only Rustfmt's exact one-line layout to
  the predicate. No logic, safety contract, memory ownership, CR3 behavior,
  diagnostics, failure-mask predicate or production activation policy changes.
- Local validation after the formatting correction: **350/350 Python tests**
  and project metadata check passed. Rustfmt/Cargo/Clippy/QEMU remain
  unverified because this local environment has no Rust toolchain or QEMU.
- Production CR3 activation remains **NO-GO** pending exact-commit CI
  compilation and runtime acceptance.

## CI Run 49144533604 — K-04F3 retained-root permission-accessor compile failure

- Checked-out source commit: `e6e06be8e2245d6ca0ed92dadf0fc75f7e615b8a`.
- Repository Python regressions, metadata, both Rustfmt workspaces, dependency license audit, Memory Core and Hosted Platform tests, Clippy, production Kernel Release, ELF/W^X checks, ISO creation, normal QEMU boot, exception QEMU and IST1 stack-switch QEMU all passed.
- The feature-gated `qemu-cr3-rollback-test` Kernel build failed with six `E0599` errors in `src/boot/orchestrator/cr3_retention_audit.rs`: `PageTranslation` does not expose `is_writable`, `is_executable` or `is_user_accessible` directly.
- The public API is `PageTranslation::permissions() -> HardwarePagePermissions`; the three permission predicates are methods on `HardwarePagePermissions`. The active-root diagnostic already uses this API.
- Corrective candidate: route the six retained-candidate kernel/stack diagnostic reads through `translation.permissions().is_*()`, matching the active-root path. This is a read-only API correction; it does not change translation, permissions, CR3, allocator ownership, candidate-frame retention, or production activation policy.
- Add a focused Python regression ensuring all six permission diagnostics use the public accessor.
- The CR3 rollback feature build failed before its QEMU execution. The complete nine-profile suite therefore remains unaccepted for this run.
- Resource inventory: production ELF file size 446,720 bytes; production PT_LOAD memory union 1,805,775 bytes; production allocated NOBITS 1,421,312 bytes. Validation ELF file size 563,720 bytes; validation PT_LOAD memory union 2,062,991 bytes; validation allocated NOBITS 1,609,728 bytes. The additional 136 KiB registered validation workspace includes the QEMU-only Buddy test pool and alias inventory; it is not part of the production image.
- Bootstrap stack high-water observations in the passing QEMU tests show a minimum reported headroom of 49,304 bytes. This is not a proof for untested future execution paths.
- The local environment has no Rust toolchain or QEMU. Python regression and metadata checks can be run locally, but Rustfmt, Cargo/Borrow Checker, Clippy, Kernel build and QEMU acceptance require exact-commit GitHub CI.
- Production CR3 activation remains **NO-GO** until the specialized rollback build and runtime audit pass on an exact commit.

## Current corrective candidate after CI Run 49144533604

- Use `PageTranslation::permissions()` for the six candidate kernel/stack permission diagnostic reads.
- Preserve all ten independent failure-mask predicates, diagnostic markers, immutable retained-root inspection, PMM/claim/interrupt checks, candidate-frame retention and the final `post_cr3_rollback` Stack checkpoint.
- Exact-commit CI acceptance is pending.

## Local validation of the post-491445 corrective candidate

- Repository Python regressions: **351/351 passed**, including the added focused check for all six candidate kernel/Stack permission diagnostic accessors.
- `scripts/check-project-metadata.py`: passed.
- `SOURCE_MANIFEST.json`: all 238 listed project files match their recorded sizes and SHA-256 digests.
- Rustfmt, Cargo/Borrow Checker, Clippy, Kernel/ELF/W^X, ISO and QEMU remain unverified locally because `rustc`, `cargo`, `rustfmt` and QEMU are not installed in this environment.
- The CI #491445 failure is addressed at the API call sites in the candidate source, but the correction is **not yet CI-accepted**. The next exact-commit workflow must compile the `qemu-cr3-rollback-test` feature and execute its QEMU rollback profile before K-04F3 can be accepted.
