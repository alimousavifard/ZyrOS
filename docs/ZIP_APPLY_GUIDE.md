# Applying the ZyrOS C1.3.7 full-source ZIP

**Candidate:** Per-condition post-`IRETQ` candidate-retention diagnostics  
**Kernel package version:** `0.0.80` (no release version change)  
**Baseline:** failed C1.3.6 candidate commit `1235ec2`  
**Accepted predecessor:** CI #138, commit `f554f0631d45e1177cc3a04080856b60b3fcd463`

This is a complete source ZIP. Extract it and copy the contents of its
`ZyrOS/` directory into a clean clone at the baseline candidate commit.
Preserve the clone's `.git/` directory. No patch application is required.

## What changed

- Adds independent serial records for post-`IRETQ` root identity,
  candidate-workspace integrity, kernel translation, stack translation and
  permissions, and PMM accounting.
- Reports actual and expected values for candidate frame capacity, used and
  available slots, mapping count, token-slot count, active-slot count, frame
  uniqueness/alignment, candidate and active roots, post-resume RSP and stack
  bounds, translation physical addresses, page sizes, and effective
  permissions.
- Adds `[CR3-POST-RESUME-CHECKS]` with a stable failure bitmask.
- Emits a debug marker proving the diagnostic records were written.
- Updates the QEMU test script to print all post-resume records when the audit
  fails.
- Preserves every existing C1.3.6 audit predicate and the fail-closed behavior.

## Recommended workflow

1. Download and extract the complete ZIP into a temporary directory.
2. In a clean repository clone, check out the exact failed candidate baseline:

   ```bash
   git clone https://github.com/alimousavifard/ZyrOS.git
   cd ZyrOS
   git fetch origin
   git checkout 1235ec2
   git switch -c feature/c1-3-7-post-resume-retention-diagnostics
   ```

3. Copy the contents of the extracted `ZyrOS/` directory into the repository
   root. Preserve `.git/`.
4. Review and run the static checks:

   ```bash
   git status --short
   git diff --check
   python3 scripts/check-project-metadata.py
   bash -n scripts/test-qemu.sh
   ```

5. Run the full validation workflow in Linux, WSL2, or GitHub Actions:

   ```bash
   cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
   cargo check -p zyros-memory-core --target x86_64-unknown-none
   cargo test --manifest-path platform/Cargo.toml --workspace --target x86_64-unknown-linux-gnu
   bash scripts/build.sh
   bash scripts/make-iso.sh
   bash scripts/test-qemu.sh
   ```

6. Commit and push the complete source update. Inspect the exact-commit CI
   result and download the boot-diagnostics artifact even if the CR3 retention
   profile fails. The new records are specifically intended to reveal which
   unchanged predicate failed.

## Diagnostic interpretation

The CR3 profile should emit these serial records before the audit decision:

- `[CR3-POST-RESUME-ROOT]`
- `[CR3-POST-RESUME-WORKSPACE]`
- `[CR3-POST-RESUME-KERNEL]`
- `[CR3-POST-RESUME-STACK]`
- `[CR3-POST-RESUME-PMM]`
- `[CR3-POST-RESUME-CHECKS]`

The failure-mask bit assignments are documented in
`docs/decisions/ADR-029-post-resume-retention-diagnostics.md`.

A nonzero failure mask is an expected diagnostic outcome for this candidate
if the underlying issue remains. Do not remove or bypass the failing predicate
to make CI green. The exact failure must be diagnosed and corrected in a
subsequent reviewed change.

## Safety boundary

C1.3.7 is diagnostic-only. It does not free candidate page-table frames,
authorize production CR3 activation, mark the production rollback mechanism
verified, or change the normal-boot `NO-GO` decision. It does not prove SMP
TLB shootdown or general process isolation.
