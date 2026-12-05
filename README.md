# ZyrOS

**A New Kind of Operating System**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research project. Its long-term
direction is a small, modular operating-system core with infrastructure
products above it. Any future AI coordination service remains outside the
kernel; boot and basic operation must not depend on a network or AI model.

## Current status

- **Development candidate:** 0.0.75 — Buddy HHDM admission audit.
- **Last accepted milestone:** 0.0.74 — generic registered address-space teardown.
- **Accepted CI evidence:** GitHub Actions #98 passed on commit
  `1488371e73c77129957492f41c683a981425448d` and produced the 0.0.74 ISO
  (1.43 MB) and boot diagnostics (23.4 KB), as reported by the maintainer.
- **Previous accepted milestone:** GitHub Actions #97 passed on commit
  `a5d55b8a36f6cb797b2153bf21a3d5b4e3d32284` and produced the 0.0.73 ISO.
- **Run #96:** the metadata/whitespace failure was resolved by consolidating
  project documentation and removing the stale `ZyrOS_0.0.72.patch` artifact.
- **Current target:** x86-64 in QEMU; Rust `no_std`; Limine boot adapter.

The 0.0.75 candidate adds a boot-time admission audit that recomputes the
source-derived Buddy zone summary from the PMM's exact memory map and
reservation ledger, then checks the active and detached HHDM mappings for all
allocatable ranges. It does not construct or activate a Buddy allocator. PMM
remains the normal-boot physical allocator; Buddy remains detached. ZyrOS is
experimental and is not yet a usable desktop, mobile, or general-purpose server
OS.

## Build and test

Use Linux, WSL2, or GitHub Actions with the toolchain in
`rust-toolchain.toml` and the required host tools installed.

```bash
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

Host tests and freestanding memory-core check:

```bash
cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check -p zyros-memory-core --target x86_64-unknown-none
```

## Documentation

The canonical project documentation is consolidated in
[`docs/PROJECT_MANUAL.md`](docs/PROJECT_MANUAL.md). It contains development
status, implementation matrix, architecture, product strategy, roadmap,
release history, contribution rules, build-environment notes, and Limine
dependency information.

Contribution entry point: [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Repository hygiene

Do not commit generated patch files, per-run repair patches, per-version apply
instructions, local build outputs, ISO images, or temporary diagnostics into
the source repository. Keep such artifacts outside the repository and ensure
`git show --check --oneline HEAD` passes before pushing.
