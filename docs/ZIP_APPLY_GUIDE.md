# Applying the ZyrOS C1.3.2 source overlay

This archive is a **source-only overlay** based on ZyrOS commit:

`34c7265dea2b80c8f1a5f5245083252b41487d5b`

It contains the C1.3.2 candidate for complete active physical-alias inventory
before any HHDM NX permission mutation. It intentionally excludes `.git/`,
`target/`, `build/`, generated ISOs and local credentials.

## Recommended GitHub workflow

1. Download and extract the ZIP into a temporary directory.
2. Clone the existing GitHub repository into a separate clean directory.
3. Create a feature branch, for example:

   ```bash
   git switch -c hardening/c1-3-2-physical-alias-inventory
   ```

4. Copy the extracted source files into the clean clone, preserving the clone's
   `.git/` directory. Do not replace or delete `.git/`.
5. Review the complete change set:

   ```bash
   git status --short
   git diff --check
   python3 scripts/check-project-metadata.py
   bash -n scripts/test-qemu.sh
   ```

6. Run the complete validation workflow in Linux/WSL2:

   ```bash
   cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
   cargo check -p zyros-memory-core --target x86_64-unknown-none
   cargo test --manifest-path platform/Cargo.toml --workspace --target x86_64-unknown-linux-gnu
   bash scripts/build.sh
   bash scripts/make-iso.sh
   bash scripts/test-qemu.sh
   ```

7. Push the branch and inspect the exact-commit GitHub Actions result before
   accepting the candidate.

## Validation status of this overlay

The packaging environment did not contain `rustc`, `cargo`, or QEMU, and
network access was unavailable. The Python metadata checker, shell syntax
checks, Python bytecode checks, and `git diff --check` passed locally. Rust
compilation, hosted Rust tests, ELF inspection, ISO generation, and QEMU boot
profiles have **not** been run for this candidate. CI #133 is the accepted
baseline; this overlay requires its own exact-commit CI run.

## Safety boundary

C1.3.2 remains read-only. It inventories active physical aliases and verifies
writable supervisor access to the page-table pages containing executable
leaves. It does not write active PTEs, execute INVLPG/INVPCID, change CR3, or
claim W^X remediation. Do not add active permission mutation until a separate
NX-only transaction, complete TLB invalidation plan, post-change audit, and
exact rollback/fail-stop path have been reviewed and tested.
