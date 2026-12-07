# Applying the ZyrOS C1.3.6 full-source ZIP

This archive contains the complete ZyrOS source tree for the C1.3.6
post-`IRETQ` candidate-retention audit. It is based on the accepted C1.3.5
baseline: GitHub Actions CI #138, commit
`f554f0631d45e1177cc3a04080856b60b3fcd463`.

The ZIP intentionally excludes `.git/`, `target/`, `build/`, generated ISO
images, temporary QEMU diagnostics, and local credentials. It is a complete
source tree, not a patch. Do not combine it with earlier patch files.

## Recommended GitHub workflow

1. Download and extract the complete ZIP into a temporary directory.
2. Clone the repository into a separate clean directory and check out the
   accepted baseline:

   ```bash
   git clone https://github.com/alimousavifard/ZyrOS.git
   cd ZyrOS
   git fetch origin
   git checkout f554f0631d45e1177cc3a04080856b60b3fcd463
   git switch -c feature/c1-3-6-post-resume-retention-audit
   ```

3. Copy the contents of the extracted `ZyrOS/` directory into the repository
   root. Preserve the clone's `.git/` directory; do not replace or delete it.
4. Review the complete source change set:

   ```bash
   git status --short
   git diff --check
   python3 scripts/check-project-metadata.py
   bash -n scripts/test-qemu.sh
   ```

5. Run the complete validation workflow in Linux or WSL2:

   ```bash
   cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
   cargo check -p zyros-memory-core --target x86_64-unknown-none
   cargo test --manifest-path platform/Cargo.toml --workspace --target x86_64-unknown-linux-gnu
   bash scripts/build.sh
   bash scripts/make-iso.sh
   bash scripts/test-qemu.sh
   ```

6. Commit and push the branch, then inspect the exact-commit GitHub Actions
   result and its five QEMU diagnostic profiles before accepting the candidate.

## Candidate validation status

The metadata checker, shell syntax validation, TOML/YAML parsing, archive
integrity checks, and source whitespace checks passed in the packaging
environment. This environment does not provide `rustc`, `cargo`, `rustfmt`,
or QEMU, so Rust compilation, ELF inspection, ISO generation, and QEMU tests
have **not** been run for C1.3.6. CI must validate this candidate.

## Safety boundary

C1.3.6 changes only the dedicated `qemu-cr3-rollback-test` profile and its
acceptance checks. After `IRETQ`, it rechecks candidate page-table frame-token
retention, workspace geometry and unique frame identities, candidate-root
identity, kernel-entry and resumed-stack physical translations and permissions,
PMM accounting, Buddy claims, and interrupt state.

Candidate page-table frames remain retained until the test profile halts.
This candidate does not reclaim them, set production
`rollback_mechanism_verified` evidence, enable production CR3 activation, or
change the ordinary boot `NO-GO` decision. It does not establish SMP or remote
TLB-shootdown safety.
