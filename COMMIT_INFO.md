# ZyrOS — K-04F1 terminal Stack and terminal-dispatch extraction candidate

## Snapshot and provenance

- Project: ZyrOS
- Kernel package: `0.0.80`
- Accepted base source commit: `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`
- Accepted base CI run: `49092878594`
- Candidate workstream: `K-04F1 — Final Bootstrap Stack watermark and terminal dispatch`
- This ZIP is an uncommitted working-tree candidate based on the exact source snapshot packaged by Run `49092878594`.
- `SOURCE_MANIFEST.json` records the base commit, all packaged files, sizes, SHA-256 hashes and modified paths. It does not claim that a new Git commit exists.

## Accepted base evidence — K-04E3

Run `49092878594` passed on exact source commit `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`:
- Python repository regressions: 322/322.
- Strict Rustfmt for Kernel and Hosted Platform workspaces.
- Dependency license audit: 86 packages inspected, 0 policy failures.
- Host Memory Core: 89 tests plus one compile-fail Doc Test.
- QEMU telemetry Memory Core: 90 tests plus one compile-fail Doc Test.
- Freestanding Memory Core check and Hosted Platform tests: 33 passed.
- Both Clippy jobs passed with existing warnings.
- Kernel release build, ELF/W^X, ISO and all nine QEMU profiles passed.
- All four Buddy capacity-fallback profiles restored PMM and passed a real allocation/release probe with `pmm_probe=1 committed=0 restored=1`.
- Bootstrap Stack report: 16,408-byte maximum observed high-water and 48,872-byte minimum headroom across nine profiles.
- Production CR3 activation remains NO-GO with one `RollbackMechanismNotVerified` blocker.

## K-04F1 change in this candidate

Extract the final Bootstrap Stack audit, final watermark diagnostics and profile-specific terminal dispatch from `run_after_boot_info()` into:

`src/boot/orchestrator/terminal_checks.rs`

The new private, non-inlined `finalize_bootstrap(stack_start, stack_end) -> !` phase owns:
1. Final Bootstrap Stack canary/high-water audit and fail-closed diagnostics.
2. The final Stack watermark report and `ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED`.
3. The test-only `ZYROS_CR3_ROLLBACK_RESUMED` marker.
4. The existing IST and exception fault-injection terminal gates.
5. The normal boot-completion marker and terminal halt.

The caller invokes this phase only after the optional CR3 rollback path has completed its post-resume retention audit.

## Runtime and security boundaries preserved

- No CR3 switch, rollback arming or page-table activation was moved into the new terminal phase.
- No PMM/Buddy ownership, allocation, release or fallback behavior changed.
- No heap allocation, `Vec`, `Box` or hosted dependency was introduced.
- The test-only IST/exception `int3` probes retain their existing feature gates.
- The CR3 rollback and post-resume retention audit remain in the orchestrator for the next K-04F2 substep.
- Production CR3 activation remains NO-GO.

## Latest CI attempt — Run `49095631122`

The exact pushed candidate commit `fdb5a97b59dbfe0911801fcbd46bb371eae479aa`
passed the Python repository regression suite (329/329), project metadata
validation and hosted-platform lockfile validation. The Kernel workspace
Rustfmt check failed on:
- `src/boot/orchestrator/mod.rs`: the `terminal_checks::finalize_bootstrap`
  call must be formatted on one line.
- `src/boot/orchestrator/terminal_checks.rs`: canonical import ordering and
  the final stack-audit `match` layout.

The Hosted Platform Rustfmt check passed. The workflow stopped at the
formatting gate, so the real dependency license audit, Kernel build, ELF/W^X,
ISO generation and QEMU profiles did not run. The uploaded governance artifact
contains `platform/Cargo.lock` only; it is not evidence of a completed license
audit.

The formatting correction also exposed a brittle metadata guard: it expected
the stack arguments to appear on separate source lines. Canonical Rustfmt
collapses that call to one line, so `scripts/check-project-metadata.py` now
validates the typed `finalize_bootstrap(stack_start: u64, stack_end: u64)`
signature with a whitespace-tolerant regular expression. The terminal-phase
regression test protects this behavior.

This candidate applies the exact Rustfmt corrections and the metadata-guard
compatibility fix. It does not claim local Rustfmt or Kernel compilation:
Rust, Cargo, Rustfmt, Clippy and QEMU are unavailable in the local packaging
environment. Exact pushed-commit CI remains the acceptance gate.

## Candidate local validation

- Python repository regressions: 329/329 passed.
- Project metadata validation: passed.
- Focused K-04F1 tests: 7/7 passed.
- Source whitespace and EOF checks: passed.
- Full-source manifest and ZIP SHA-256 verification: performed after packaging.

The local environment does not contain Rust, Cargo, Rustfmt, Clippy or QEMU. Therefore no local Rust compilation, ELF inspection or Runtime acceptance is claimed. The exact pushed commit must pass strict Rustfmt, both workspace tests and Clippy, Kernel release build, ELF/W^X, ISO, all nine QEMU profiles and at least 16,384 bytes of final Bootstrap Stack headroom in every profile.

## Proposed commit

**Title**

```text
refactor(boot): extract final stack audit and terminal profile dispatch
```

**Full message**

```text
refactor(boot): extract final stack audit and terminal profile dispatch

- Extract the final Bootstrap Stack audit and watermark reporting.
- Move feature-specific IST and exception terminal dispatch into a private phase.
- Preserve the CR3 rollback resumed marker after post-resume retention auditing.
- Preserve normal boot completion diagnostics and terminal halt behavior.
- Keep CR3 switching, allocator ownership and PMM/Buddy recovery unchanged.
- Update K-04E3 acceptance evidence and K-04F1 regression coverage.
```
