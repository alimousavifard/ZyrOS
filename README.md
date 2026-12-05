# ZyrOS

**A New Kind of Operating System**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research project. Its long-term
direction is a small, modular operating-system core with infrastructure
products above it. Any future AI coordination service remains outside the
kernel; boot and basic operation must not depend on a network or AI model.

## Current status

- **Development candidate:** 0.0.76 — Buddy-backed detached page-table experiment.
- **Last accepted milestone:** 0.0.75 — Buddy HHDM admission audit.
- **Accepted CI evidence:** GitHub Actions #99 passed on commit
  `4a85e00cbc3da1cb370b04f05017a53d221fd04e` and produced the 0.0.75 ISO
  (1.43 MB) and boot diagnostics (23.6 KB), as reported by the maintainer.
- **Previous accepted milestone:** GitHub Actions #98 passed on commit
  `1488371e73c77129957492f41c683a981425448d` and produced the 0.0.74 ISO.
- **Current target:** x86-64 in QEMU; Rust `no_std`; Limine boot adapter.

The 0.0.75 accepted milestone audits the source-derived Buddy inventory
against active and detached HHDM mappings. The 0.0.76 candidate adds a real
Buddy-backed detached page-table lifecycle experiment using a dedicated,
kernel-reserved test pool. It allocates page-table and backing frames through
claimed Buddy tokens, maps and unmaps a test page, then verifies that the
complete test pool is returned. This does not activate Buddy for normal boot,
load the detached root into CR3, or replace PMM as the normal-boot allocator.
ZyrOS remains experimental and is not yet a usable desktop, mobile, or
general-purpose server OS.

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
