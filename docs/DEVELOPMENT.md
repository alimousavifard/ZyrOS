# Development guide

## 1. Supported environment

The supported and CI-matched development environment is Ubuntu 24.04, including WSL2 and the repository Dev Container.

Required host tools:

- Rust stable via rustup;
- `x86_64-unknown-none` Rust target;
- `binutils` and `readelf`;
- `make`, `curl`, `tar`, `sha256sum`;
- `xorriso`;
- `qemu-system-x86_64`;
- Python 3.

The repository pins the Rust channel to `stable` in `rust-toolchain.toml`. Limine binaries are downloaded by `scripts/fetch-limine.sh` from a pinned release and verified against a SHA-256 digest. They are not committed.

## 2. Initial setup

```bash
rustup toolchain install stable --profile minimal --target x86_64-unknown-none
rustup target add --toolchain stable x86_64-unknown-linux-gnu
rustup component add --toolchain stable rustfmt clippy
```

Install the host packages listed above using the package manager for your Linux distribution.

The Dev Container definition is in `.devcontainer/`. `rustfmt` and `clippy` are included for local quality checks.

## 3. Kernel build

Run from the repository root:

```bash
bash scripts/build.sh
bash scripts/make-iso.sh
```

The default target is `x86_64-unknown-none`. The kernel ELF is written to:

```text
target/x86_64-unknown-none/release/zyros-kernel
```

The normal ISO is written to:

```text
build/zyros.iso
```

PowerShell users may use `scripts/build.ps1` for the Rust kernel build. ISO creation and QEMU tests currently use the Linux shell scripts; WSL2 is the recommended Windows path.

## 4. Tests

### Platform-neutral memory core

```bash
cargo test --locked -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-memory-core --target x86_64-unknown-none
```

### Hosted platform contracts

The hosted workspace is separate from the freestanding Kernel workspace.
Its initial lockfile is not yet committed in the current baseline. Generate it
once with the helper below, review the resolved dependency versions, and commit
`platform/Cargo.lock`:

```bash
bash scripts/generate-platform-lock.sh
cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
```

The root Kernel workspace already uses a committed `Cargo.lock` and `--locked`.
Until `platform/Cargo.lock` is committed, platform dependency resolution is not
fully reproducible and the platform test command in CI intentionally does not
use `--locked`. Do not claim a reproducible hosted dependency graph before the
lockfile is committed.

### Kernel and QEMU

```bash
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

The CI workflow additionally builds and boots separate feature profiles for Exception, IST1, CR3 rollback and HHDM NX rollback. Use the same feature names and environment variables defined in `.github/workflows/ci.yml` and `scripts/test-qemu.sh`; do not invent a passing profile from a normal boot.

### Formatting and linting

Run both workspaces independently:

```bash
cargo fmt --all -- --check
cargo fmt --manifest-path platform/Cargo.toml --all -- --check
cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu
cargo clippy --manifest-path platform/Cargo.toml --workspace --all-targets --target x86_64-unknown-linux-gnu
```

These are maintainer checks, not yet CI acceptance gates. Establish and review
the existing warning baseline before adopting `-D warnings` or making Clippy a
required CI gate. Apply formatting only to files changed by your work, then
inspect the full diff.

## 5. Change workflow

1. Start from the exact latest accepted or explicitly selected baseline commit.
2. Create a dedicated branch for one coherent change.
3. Read the relevant ADR, current status and subsystem implementation before editing.
4. Keep kernel and hosted platform workspaces separate.
5. Add or update tests with the implementation.
6. Run metadata, whitespace, host, build, ELF, ISO and relevant QEMU checks.
7. Inspect diagnostics; do not rely on a green compile alone.
8. Update `STATUS.md`, `ROADMAP.md` and the relevant ADR when behavior or acceptance state changes.
9. Commit the source and documentation together.
10. Push and wait for CI on the exact commit.

## 6. Repository hygiene

Do not commit:

- generated patch files or per-run repair bundles;
- per-version ZIP apply guides;
- build outputs, ISO images, QEMU logs or temporary diagnostics;
- downloaded Limine binaries;
- local credentials, private keys, tokens or `.env` files;
- duplicate copies of canonical architecture/status/roadmap documents.

The repository ignores common generated artifacts. Review:

```bash
git status --short
git diff --check
python3 -m unittest discover -s tests -p 'test_*.py' -v
python3 scripts/check-project-metadata.py
```

The metadata checker enumerates repository files from `git ls-files --cached -z` when run in the repository root. It does not recursively inspect `.git` or arbitrary untracked build output. A source-only ZIP without a Git working tree uses a pruned filesystem fallback. Tracked generated directories and artifacts remain rejected; the regression tests explicitly verify that `.git` is ignored while a tracked `build/` artifact is still detected.

Run these checks before committing.

## 7. Full-source ZIP handling

A full-source ZIP is a distribution snapshot, not a replacement for a Git working tree.

- Extract it into a clean directory.
- Do not overwrite or delete `.git` in an existing clone.
- Copy the source into a clean branch only after reviewing the file list.
- Never apply a source ZIP over a dirty working tree.
- Do not commit the ZIP itself or generated bundle manifests unless a release process explicitly requires them.

## 8. Acceptance and reporting

Report only tests that actually ran. Distinguish:

- source/static checks;
- host unit tests;
- freestanding compilation;
- ELF validation;
- ISO generation;
- each QEMU profile;
- exact-commit GitHub Actions result.

A feature is not accepted merely because its code compiles or because an ISO artifact was uploaded. The relevant runtime test and diagnostics must pass.
