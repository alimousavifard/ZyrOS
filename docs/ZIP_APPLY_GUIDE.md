# Applying the ZyrOS integration ZIP

This archive is a **source-only overlay** based on ZyrOS commit:

`5225d4a32b457ca4b16ae5efc66355d70cf1ac8e`

It intentionally excludes `.git/`, `target/`, `build/`, generated ISOs and local credentials.

## Recommended GitHub workflow

1. Download and extract the ZIP into a temporary directory.
2. Clone the existing GitHub repository into a separate clean directory.
3. Create a feature branch, for example:

   ```bash
   git switch -c integration/rhelma-platform
   ```

4. Copy the extracted source files into the clean clone, preserving the clone's `.git/` directory. Do not replace or delete `.git/`.
5. Review the complete change set:

   ```bash
   git status --short
   git diff --check
   python3 scripts/check-project-metadata.py
   ```

6. Run the Kernel and hosted-platform checks in Linux/WSL2:

   ```bash
   cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
   cargo check -p zyros-memory-core --target x86_64-unknown-none
   cargo test --manifest-path platform/Cargo.toml --workspace
   bash scripts/build.sh
   bash scripts/make-iso.sh
   bash scripts/test-qemu.sh
   ```

7. Push the feature branch and inspect GitHub Actions before merging.

## Important validation note

The packaging environment used for this ZIP did not have `rustc` or `cargo` installed. Python metadata checks, TOML/JSON/YAML parsing, whitespace checks and `git diff --check` passed. Rust compilation, platform crate tests and QEMU tests were **not rerun locally** during ZIP creation. The updated GitHub Actions workflow now includes the hosted-platform test command so the first push can validate the new crates.
