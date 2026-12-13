# ZyrOS — K-04F2 CR3 rollback extraction correction candidate

## Source provenance

- Project: ZyrOS
- Kernel package: `0.0.80`
- Accepted K-04F1 base commit: `f74fa73b8d601031d04470b73022cfba5b9f294c`
- Accepted K-04F1 CI run: `49106054451`
- Failed K-04F2 candidate commit: `2d66c14e5f8b188c3116547ef0a7b0ae6c83c9a7`
- Failure CI run: `49111602683`
- This corrected ZIP is an uncommitted working-tree candidate based on the exact full-source artifact produced by Run `49111602683`.
- `SOURCE_MANIFEST.json` records the base commit, all packaged source files, sizes, SHA-256 hashes and modified paths. It does not claim that a new Git commit exists.

## CI failure and root cause

Run `49111602683` passed 338 Python repository regression tests, project metadata validation and committed-whitespace validation. The Hosted Platform Rustfmt check passed.

The Kernel Rustfmt check failed to parse `src/boot/orchestrator/cr3_rollback.rs` at line 124:

`error: missing fn or struct for function or struct definition`

The extraction had prematurely closed `run_test` immediately after the test-profile PMM precheck. The pre-transition Stack checkpoint and the remaining feature-gated CR3 transition / post-resume audit were consequently left at module scope. This was a Rust syntax and extraction-boundary defect, not a Borrow Checker or runtime failure. License audit, Kernel compilation and QEMU did not run in that CI attempt.

Source inspection also found that the extracted child module used the parent module's `debugcon_write_str` alias without importing it into the child module scope. The correction explicitly imports `super::debugcon_write_str` so the next compile stage does not encounter an avoidable unresolved-name error.

## K-04F2 correction

- Keep the `post_allocator_pre_transition` Stack checkpoint inside `run_test`.
- Keep the feature-gated CR3 rollback transition and all post-resume retention checks inside the same function body.
- Close the feature-gated block first, then close `run_test`.
- Indent the continuation as a function body and remove whitespace-only lines.
- Import the parent module's `debugcon_write_str` alias explicitly.
- Add regression tests for the function boundary, final function closure and parent-module debugcon import.
- Preserve the typed `Cr3RollbackInputs` context and the existing call-site feature gate.

## Runtime and security boundaries preserved

- The rollback probe remains test-only and behind `qemu-cr3-rollback-test`.
- The original root must be restored before the Rust continuation is audited.
- Candidate page-table frames remain retained through the test profile halt.
- No candidate frame is freed or reclaimed by this phase.
- No PMM reconstruction, Buddy ownership transfer, or allocator API change is introduced.
- Interrupts remain disabled throughout the rollback and post-resume audit.
- All existing serial/debug diagnostics and ten failure-mask predicates are preserved.
- The finalizer still runs after this phase and emits the final Stack watermark before the CR3 rollback resumed marker.
- Production CR3 activation remains NO-GO.

## Local validation

- K-04F2 focused regression: 12/12 passed.
- Terminal checks regression: 7/7 passed.
- Activation readiness regression: 11/11 passed.
- Boot diagnostics regression: 12/12 passed.
- Combined current focused validation: 42/42 passed.
- Stack telemetry regression: 35/35 passed before the final whitespace-only cleanup and import-guard addition; the telemetry source itself was not changed.
- `scripts/check-project-metadata.py`: passed in a temporary local Git checkout.
- `git show --check --oneline HEAD`: passed in the temporary local validation checkout.
- Bash syntax: all 10 shell scripts passed.
- Python full-suite execution did not complete in this local environment; no full-suite pass is claimed.
- Rust, Cargo, Rustfmt, Clippy and QEMU are not installed in the local environment. No local Rust parse, compilation, ELF inspection or runtime acceptance is claimed.

The exact pushed-commit CI remains the acceptance gate for Rustfmt in both workspaces, actual dependency license audit, host and freestanding memory tests, Clippy, Kernel release build, ELF/W^X, ISO and all nine QEMU profiles.

## Proposed commit

**Title**

```text
fix(boot): keep CR3 rollback continuation inside run_test
```

**Full message**

```text
fix(boot): keep CR3 rollback continuation inside run_test

- Keep the pre-transition Stack checkpoint inside the CR3 rollback function.
- Keep the feature-gated transition and post-resume retention audit in run_test.
- Close the feature-gated block before closing the function.
- Import the parent module's debugcon writer into the child module.
- Add regression coverage for the CR3 rollback function boundary and imports.
- Preserve all ten post-resume failure predicates and diagnostics.
- Preserve candidate-frame retention and the production CR3 NO-GO boundary.
- Regenerate the full-source manifest and record exact CI provenance.
```
