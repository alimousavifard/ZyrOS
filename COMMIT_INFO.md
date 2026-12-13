# ZyrOS — K-04F2 test-only CR3 rollback extraction candidate

## Snapshot and provenance

- Project: ZyrOS
- Kernel package: `0.0.80`
- Accepted base source commit: `f74fa73b8d601031d04470b73022cfba5b9f294c`
- Accepted base CI run: `49106054451`
- Candidate workstream: `K-04F2 — Test-only CR3 rollback and post-resume retention audit`
- This ZIP is an uncommitted working-tree candidate based on the exact source snapshot packaged by Run `49106054451`.
- `SOURCE_MANIFEST.json` records the base commit, all packaged files, sizes, SHA-256 hashes and modified paths. It does not claim that a new Git commit exists.

## Accepted base evidence — K-04F1

Run `49106054451` passed on exact source commit
`f74fa73b8d601031d04470b73022cfba5b9f294c`:

- Python repository regressions: 329/329.
- Strict Rustfmt for Kernel and Hosted Platform workspaces.
- Dependency license audit: 86 packages inspected, 0 policy failures.
- Host Memory Core: 89 tests plus one compile-fail Doc Test.
- QEMU telemetry Memory Core: 90 tests plus one compile-fail Doc Test.
- Freestanding Memory Core check and Hosted Platform tests: 33 passed.
- Both Clippy jobs passed with existing warnings.
- Kernel release build, ELF/W^X, ISO and all nine QEMU profiles passed.
- The CR3 rollback profile passed its controlled transition, IRETQ resume,
  post-resume retention audit and final Stack watermark.
- Bootstrap Stack report: 16,248-byte maximum observed high-water and
  49,032-byte minimum headroom across nine profiles.
- Production CR3 activation remains NO-GO with one
  `RollbackMechanismNotVerified` blocker.

## K-04F2 change in this candidate

Extract the feature-gated CR3 rollback transition and its post-resume retention
audit from `run_after_boot_info()` into:

`src/boot/orchestrator/cr3_rollback.rs`

The new private, non-inlined `run_test(Cr3RollbackInputs) -> ()` phase owns:

1. Test-profile PMM accounting, claim-word and disabled-interrupt prechecks.
2. Validation that the old and candidate CR3 values match the audited roots.
3. Arming the existing test rollback and loading the detached candidate root
   only in the dedicated QEMU rollback profile.
4. The controlled `#UD` probe and verification that IRETQ resumed on the
   original root.
5. Post-resume verification of the candidate root/workspace, unique retained
   page-table frames, kernel translation/permissions, active stack translation/
   permissions, PMM accounting, cleared claims and disabled interrupts.
6. Existing per-condition diagnostics, fail-closed retention audit, runtime
   telemetry and the `post_cr3_rollback` Stack checkpoint.

The call site passes the existing validated state through a typed
`Cr3RollbackInputs` context. The module declaration and call site are both
gated by `qemu-cr3-rollback-test`.

## Runtime and security boundaries preserved

- The rollback probe remains test-only; no production CR3 activation is added.
- The original root must be restored before the Rust continuation is audited.
- Candidate page-table frames remain retained through the test profile halt.
- No candidate frame is freed or reclaimed by this phase.
- No PMM reconstruction, Buddy ownership transfer, or allocator API change is
  introduced.
- Interrupts remain disabled throughout the rollback and post-resume audit.
- All existing serial/debug diagnostics and failure-mask predicates are kept.
- The finalizer still runs after this phase and emits the final Stack watermark
  before the CR3 rollback resumed marker.

## Candidate local validation

- Python repository regressions: 338/338 passed.
- Focused K-04F2 / K-04F1 / activation-readiness / boot-diagnostic / capacity
  fallback tests: 48/48 passed.
- `scripts/check-project-metadata.py`: passed.
- Python `compileall`: passed for `scripts` and `tests`.
- Bash syntax checks: passed for all `scripts/*.sh`.
- Source whitespace/EOF and full-source ZIP/manifest checks are performed during
  packaging.
- The license-audit negative-case message `cargo metadata unavailable` is an
  intentional Python regression fixture; it is not a real dependency audit.

The local environment does not contain Rust, Cargo, Rustfmt, Clippy or QEMU.
Therefore no local Rust compilation, ELF inspection or runtime acceptance is
claimed. Exact pushed-commit CI remains the acceptance gate for strict
Rustfmt, both workspace tests, freestanding checks, both Clippy jobs, Kernel
release build, ELF/W^X, ISO, all nine QEMU profiles and at least 16,384 bytes
of final Bootstrap Stack headroom in every profile.

## Proposed commit

**Title**

```text
refactor(boot): extract test-only CR3 rollback and retention audit
```

**Full message**

```text
refactor(boot): extract test-only CR3 rollback and retention audit

- Extract the feature-gated CR3 rollback transition into a private typed phase.
- Pass validated PMM, claim, candidate-table and active-root state explicitly.
- Preserve the controlled UD2/IRETQ rollback and original-root verification.
- Preserve all post-resume root, workspace, frame, kernel, stack and PMM audits.
- Preserve failure-mask diagnostics, claim/interrupt checks and Stack ordering.
- Retain candidate page-table frames through the test-profile halt.
- Keep the module and call site behind qemu-cr3-rollback-test.
- Do not reclaim frames, change allocator ownership or enable production CR3.
- Update K-04F1 acceptance evidence and K-04F2 regression coverage.
```
