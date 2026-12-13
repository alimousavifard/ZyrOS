# ZyrOS — K-04F2 allocator checkpoint profile-scope correction

## Source provenance

- Project: ZyrOS
- Kernel package: `0.0.80`
- Base source commit: `894fff4e82d427b5c5f7c6c240839c7aa42d507a`
- CI run: `49116142757`
- This ZIP is an uncommitted working-tree candidate based on the exact full-source artifact uploaded by Run `49116142757`.
- The source manifest records the base commit, every packaged file, file sizes, SHA-256 hashes and modified paths. It does not claim that a new Git commit exists.

## CI outcome and root cause

Run `49116142757` passed 341 repository Python tests, metadata and whitespace checks, Rustfmt for both workspaces, the dependency license audit (86 packages, zero policy failures), Memory Core tests, hosted-platform tests, Clippy, Kernel Release Build, ELF/W^X checks and ISO creation.

The normal QEMU kernel reached `final_runtime_ready`, emitted the Buddy runtime self-test and stress success markers, emitted `ZYROS_BOOT_MESSAGE_COMPLETE`, and halted safely. The QEMU acceptance script rejected the run because the serial log did not contain the required stack telemetry phase `post_allocator_pre_transition`.

The cause was a profile-scope regression introduced during K-04F2 extraction: the generic allocator-boundary checkpoint had been moved into `cr3_rollback::run_test`, but that module and its call are compiled only with `qemu-cr3-rollback-test`. The normal profile therefore could not emit the required checkpoint. The existing Python ordering test concatenated the orchestrator and CR3 module sources, so it did not catch that the checkpoint had become feature-gated.

## Correction

- Move `post_allocator_pre_transition` checkpoint emission to the unconditional top-level orchestrator.
- Emit it once after the final Buddy commit / capacity-fallback decision and before the optional `cr3_rollback::run_test` call.
- Remove the generic allocator checkpoint from the feature-gated CR3 rollback module.
- Preserve `post_cr3_rollback` as the separate checkpoint owned by the CR3 rollback test phase.
- Strengthen the boot-diagnostics regression to require exactly one checkpoint in the unconditional orchestrator and none in `cr3_rollback.rs`.
- Update the CR3 phase regression to assert the checkpoint is not owned by the test-only module.
- Preserve the stack telemetry validator's required phase list; do not weaken QEMU acceptance.

## Runtime and safety boundaries

- No CR3 transition, rollback instruction sequence, retention predicate, or failure-mask bit is changed.
- Candidate page-table frame retention is unchanged.
- PMM/Buddy ownership and capacity fallback are unchanged.
- Production CR3 activation remains NO-GO.
- The correction restores profile-independent telemetry rather than suppressing or renaming the missing phase.

## Local validation

- Focused boot/CR3/stack/terminal regression group: 80/80 passed.
- Additional repository regression batches: 206 tests passed across the first 26 test modules.
- Additional focused tests passed for QEMU summary, repository inventory, ELF footprint, workspace inventory, allocator telemetry, reservation phases and runtime workspace observations.
- Project metadata check passed.
- Python compilation passed for 52 script/test files.
- Bash syntax validation passed for all 10 shell scripts.
- The full repository suite was not completed in this local environment; GitHub CI must run the complete suite.
- Rustfmt, Cargo build, Clippy, ELF inspection and QEMU must be re-run in GitHub CI. This environment does not claim those checks as locally completed for the corrected candidate.
