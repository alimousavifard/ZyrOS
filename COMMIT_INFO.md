# ZyrOS — K-04E3 capacity-only PMM fallback extraction candidate

## Snapshot and provenance

- Project: ZyrOS
- Base source commit: `e0dcf99cfa87fe8e7980e364528ba03291d10fe7`
- Accepted CI run for the base: `49066270803`
- Candidate workstream: `K-04E3 — Capacity-only PMM reconstruction and fallback extraction`
- Base acceptance: K-04E2 passed the exact-commit workflow, including 312 Python regressions, host and telemetry Memory Core tests, Hosted Platform tests, the 86-package dependency-license audit, strict Rustfmt, freestanding checks, both Clippy jobs, Kernel/ELF/W^X/ISO validation and all nine QEMU profiles.
- This ZIP is an uncommitted working-tree candidate based on the accepted K-04E2 commit. The source manifest records the base commit and all changed paths; it does not claim a new Git commit exists.

## K-04E3 changes in this candidate

- Add `src/boot/orchestrator/buddy_capacity_fallback.rs`.
- Extract reversible claim-set release and independent atomic claim-word audit.
- Extract recovery of the still-untransferred physical-memory handoff domain.
- Preserve exact late-PMM accounting, frame-size and reservation-count parity.
- Reconstruct PMM using the original reservation source and BSS-backed fallback workspace.
- Preserve the empty initial accounting check and the real frame allocate/free probe.
- Preserve the `committed=0 restored=1` serial contract and the existing failure marker.
- Keep the four compile-time capacity-fault injection profiles unchanged.
- Keep recovery callable only from `Err(BuddyBatchPreflightError::WorkspaceCapacity)`.
- Keep invalid plans/layout, arithmetic overflow, claim leaks, ownership failures and all other errors fail-closed.
- Keep the one-way Buddy commit in `buddy_commit.rs`; the fallback phase cannot commit Buddy ownership or activate CR3.
- Update source metadata guards, capacity-fallback regressions, prior phase regressions, Roadmap, Changelog and development-efficiency observations.

## Base CI observations — Run 49066270803

- Exact accepted source commit: `e0dcf99cfa87fe8e7980e364528ba03291d10fe7`.
- Python repository regressions: 312/312.
- Host Memory Core: 89 tests plus one compile-fail Doc Test.
- Telemetry Memory Core: 90 tests plus one compile-fail Doc Test.
- Hosted Platform: 33 tests.
- Dependency licenses: 86 packages, zero policy failures.
- All nine QEMU profiles passed.
- Maximum Bootstrap Stack high-water: 16,552 bytes.
- Minimum Bootstrap Stack headroom: 48,728 bytes.
- PMM peak allocated frames: 517.
- Buddy peak allocated frames: 15.
- Buddy peak occupied free-block slots: 59.
- Production CR3 activation remains NO-GO.

## Candidate local validation

- Python repository regressions: 322/322.
- `scripts/check-project-metadata.py`: passed.
- Python compilation: passed.
- Bash syntax validation: passed.
- Source-manifest SHA-256 validation: all packaged files verified.
- Platform Cargo lockfile preserved byte-for-byte.
- The local environment does not contain Rust, Cargo, Rustfmt, Clippy or QEMU. Therefore this candidate has not been compiled, formatted by the Rust toolchain, or executed in QEMU.
- Exact-commit Rustfmt, Cargo tests, Clippy, Kernel build, ELF/W^X, ISO and all nine QEMU profiles remain pending.

## Proposed commit

**Title**

```text
refactor(boot): extract capacity-only PMM reconstruction fallback
```

**Full message**

```text
refactor(boot): extract capacity-only PMM reconstruction fallback

- Extract reversible Buddy claim-set release and claim-word audit.
- Isolate recovery of the untransferred physical-memory handoff domain.
- Reconstruct PMM with the original reservations and BSS fallback workspace.
- Preserve exact accounting, frame-size and reservation parity checks.
- Preserve the PMM allocation/release recovery probe and diagnostics.
- Keep recovery exclusive to WorkspaceCapacity; fail closed otherwise.
- Preserve the one-way Buddy commit and production CR3 NO-GO boundary.
- Extend K-04E3 metadata and regression coverage.
```

## K-04E3 acceptance gate

Do not mark K-04E3 accepted until the exact pushed commit passes:

1. Strict Rustfmt for Kernel and Hosted Platform workspaces.
2. All Python repository regressions and project metadata checks.
3. Host and telemetry Memory Core tests, freestanding checks and Doc Tests.
4. Hosted Platform tests and the actual dependency-license audit.
5. Both Clippy jobs and the Kernel release build.
6. ELF inventory, W^X checks and production/validation separation.
7. ISO generation and all nine QEMU profiles.
8. All four capacity-fallback profiles must prove `committed=0 restored=1`, PMM accounting restoration and allocate/free recovery.
9. Normal profiles must still prove one-way Buddy commit; no PMM restoration is allowed after that commit.
10. Every profile must retain at least 16,384 bytes of Bootstrap Stack headroom.
11. Production CR3 activation remains NO-GO unless a separate activation-readiness gate clears every blocker.
