# ZyrOS — K-04E3 E0502 borrow-boundary correction candidate

## Snapshot and provenance

- Project: ZyrOS
- Kernel package: `0.0.80`
- Base source commit: `4eeaaf62199ae38764d46c72fdeaa0ff0504caea`
- Failed candidate CI run: `49091159629`
- Candidate workstream: `K-04E3 — Capacity-only PMM reconstruction and fallback extraction`
- This ZIP is an uncommitted working-tree candidate based on the exact source snapshot packaged by Run `49091159629`.
- `SOURCE_MANIFEST.json` records the base commit, all packaged files, their sizes and SHA-256 hashes, and the modified paths. It does not claim that a new Git commit exists.

## Exact CI result

Run `49091159629` checked out source commit
`4eeaaf62199ae38764d46c72fdeaa0ff0504caea`.

The run passed:
- Python repository regressions: 322/322.
- Project metadata and committed-whitespace checks.
- Strict Rustfmt for Kernel and Hosted Platform workspaces.
- Actual dependency-license audit: 86 packages inspected, 0 policy failures.
- Host Memory Core tests: 89 passed plus one compile-fail Doc Test.
- QEMU telemetry-feature Memory Core tests: 90 passed plus one compile-fail Doc Test.
- Freestanding Memory Core checks.
- Hosted Platform contract tests.
- Both Clippy jobs (existing warnings remain).

The Kernel build stopped with one Rust compiler error:

```text
error[E0502]: cannot borrow `*handoff_claim_words` as immutable
because it is also borrowed as mutable
```

The conflicting accesses were at `src/boot/orchestrator/mod.rs`:
- `claim_zone_plans(..., &mut handoff_claim_words[..])` created the exclusive claim-workspace borrow retained by `final_claim_set`.
- The capacity-fallback call then passed both `final_claim_set` and `&handoff_claim_words[..]` to `release_and_audit_claim_set`, attempting an immutable borrow while the claim set still held the exclusive borrow.

The Kernel did not compile. ELF/W^X, ISO generation and all QEMU profiles did not run. No K-04E3 Runtime acceptance is claimed from this CI.

## Correction applied in this candidate

The ownership sequence is now split into sequential calls:

1. `release_and_audit_claim_set(final_claim_set)` consumes and drops the claim-set value. It first checks `claimed_count() == 0`. The claim-set Drop implementation independently checks all words before reopening the domain claim-set gate.
2. After that function returns and its exclusive workspace borrow has ended, the caller invokes `audit_released_claim_words_or_halt(&handoff_claim_words[..])` to independently verify every atomic claim word is still zero.
3. Only after both steps does the caller invoke `restore_pmm_after_capacity_failure(...)` and consume the still-untransferred handoff domain.

This preserves the required ordering:
- claim-set accounting check;
- claim-set drop;
- post-drop atomic-word audit;
- PMM domain reconstruction.

No `unsafe`, raw pointers, weakened checks, skipped audits, altered fallback eligibility, or changed Buddy commit semantics are introduced.

## Runtime and ownership invariants preserved

- Only `BuddyBatchPreflightError::WorkspaceCapacity` may enter PMM recovery.
- Corruption, invalid plans/layout, arithmetic overflow, claim leaks and ownership errors remain fail-closed.
- The original reservation source, frame size and late-PMM accounting must match exactly.
- Reconstructed PMM starts with zero allocated/issued/reusable frames.
- The real PMM allocate/free probe and post-probe accounting remain required.
- The four QEMU capacity-fault profiles remain unchanged.
- Capacity fallback must report `committed=0 restored=1`.
- One-way Buddy commit remains in `buddy_commit.rs`.
- PMM restoration remains forbidden after Buddy commit.
- Production CR3 activation remains NO-GO.

## Candidate local validation

The correction candidate is prepared for CI. Python regression and metadata checks are expected to be rerun on the complete candidate package. The local execution environment does not contain Rust, Cargo, Rustfmt, Clippy or QEMU; therefore no local Rust compilation or Runtime result is claimed.

The exact pushed commit must pass strict Rustfmt, both workspace dependency/license checks, all Python and Cargo tests, both Clippy jobs, Kernel release build, ELF/W^X, ISO and all nine QEMU profiles. All four capacity-fallback profiles must prove `committed=0 restored=1`, PMM accounting restoration and allocate/free recovery. Every profile must retain at least 16,384 bytes of Bootstrap Stack headroom.

## Proposed commit

**Title**

```text
fix(boot): end Buddy claim-set borrow before post-drop audit
```

**Full message**

```text
fix(boot): end Buddy claim-set borrow before post-drop audit

- Consume and drop the final Buddy claim set before reborrowing its workspace.
- Keep the claim-set accounting check before Drop.
- Perform the independent atomic claim-word audit after the exclusive borrow ends.
- Preserve the required drop, audit, then PMM-reconstruction order.
- Keep capacity-only recovery and fail-closed handling unchanged.
- Preserve Buddy one-way commit and production CR3 NO-GO boundaries.
- Extend K-04E3 regression and metadata guards.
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
