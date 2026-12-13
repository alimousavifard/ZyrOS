# ZyrOS — K-04E3 Rustfmt correction candidate

## Snapshot and provenance

- Project: ZyrOS
- Base source commit: `225e48504fd446a5126c710ca389d4afb88e3da2`
- Failed candidate CI run: `49089595842`
- Candidate workstream: `K-04E3 — Capacity-only PMM reconstruction and fallback extraction`
- This ZIP is an uncommitted working-tree candidate based on the exact source snapshot uploaded by Run `49089595842`.
- The source manifest records the base commit and every modified path. It does not claim that a new Git commit exists.

## CI result and exact failure

Run `49089595842` passed:
- Python repository regressions: 322/322.
- Project metadata validation.
- Committed whitespace validation (`git show --check`).

The workflow then stopped in strict Kernel Rustfmt. The Hosted Platform formatting check passed.

Rustfmt reported exactly two formatting hunks:
1. `src/boot/orchestrator/buddy_capacity_fallback.rs` — canonical tuple destructuring and `match` indentation.
2. `src/boot/orchestrator/mod.rs` — canonical formatting of the `restore_pmm_after_capacity_failure` call.

No Rust compiler, Cargo tests, dependency-license audit, Clippy, Kernel build, ELF/W^X checks, ISO build or QEMU profiles ran after this formatting failure. The uploaded governance artifact contained only `platform/Cargo.lock`; the dependency-license report was not generated in this run.

## K-04E3 changes in this candidate

The K-04E3 implementation from the base snapshot is preserved:
- Extract reversible Buddy claim-set release and independent atomic claim-word audit.
- Extract recovery of the still-untransferred physical-memory handoff domain.
- Preserve exact late-PMM accounting, frame-size and reservation-count parity.
- Reconstruct PMM using the original reservation source and BSS-backed fallback workspace.
- Preserve the empty initial accounting check and real frame allocate/free probe.
- Preserve the `committed=0 restored=1` serial contract and existing failure marker.
- Keep the four compile-time capacity-fault injection profiles unchanged.
- Keep recovery callable only from `Err(BuddyBatchPreflightError::WorkspaceCapacity)`.
- Keep invalid plans/layout, arithmetic overflow, claim leaks, ownership failures and all other errors fail-closed.
- Keep the one-way Buddy commit in `buddy_commit.rs`; the fallback phase cannot commit Buddy ownership or activate CR3.

## Formatting correction

Only the two Rustfmt-reported layout changes were applied:
- Canonicalized tuple destructuring and nested `match` indentation in `buddy_capacity_fallback.rs`.
- Canonicalized the multi-line `restore_pmm_after_capacity_failure` call in `mod.rs`.

No runtime algorithm, ownership transition, fallback condition, diagnostic marker, allocation policy or memory layout was intentionally changed.

## Candidate local validation

- Python repository regressions: 322/322.
- `scripts/check-project-metadata.py`: passed.
- Python compilation: passed.
- Bash syntax validation: passed.
- Git diff whitespace validation in a temporary repository: passed.
- Source-manifest SHA-256 validation: all packaged source files verified.
- Platform Cargo lockfile preserved byte-for-byte.
- The local environment does not contain Rust, Cargo, Rustfmt, Clippy or QEMU. Therefore the Rustfmt correction has been applied to match the exact two hunks emitted by CI, but has not been independently executed by the Rust toolchain.
- Exact-commit CI must still run strict Rustfmt, the actual dependency-license audit, Memory Core and Hosted Platform tests, Clippy, Kernel build, ELF/W^X, ISO and all nine QEMU profiles.

## Proposed commit

**Title**

```text
style(boot): apply rustfmt output to capacity fallback phase
```

**Full message**

```text
style(boot): apply rustfmt output to capacity fallback phase

- Apply canonical Rustfmt layout to PMM domain recovery destructuring.
- Apply canonical Rustfmt layout to the capacity-fallback call site.
- Preserve capacity-only recovery and fail-closed error handling.
- Preserve PMM accounting, reservation parity and recovery probe behavior.
- Preserve Buddy one-way commit and production CR3 NO-GO boundary.
- Regenerate source manifest and record exact CI provenance.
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
