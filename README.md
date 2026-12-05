# ZyrOS

**A New Kind of Operating System**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research project. Its long-term
direction is a small, modular operating-system core with infrastructure
products above it. Any future AI coordination service remains outside the
kernel; boot and basic operation must not depend on a network or AI model.

## Current status

- **Development candidate:** 0.0.73 — generic detached page-table backend.
- **Last accepted milestone:** 0.0.72 — generic kernel frame provider.
- **Accepted CI evidence:** GitHub Actions #95 passed on commit
  `5ac8b3a850b2b748276d738e6c27dd111c62437e` and produced the 0.0.72 ISO
  (1.43 MB) and boot diagnostics (23.4 KB), as reported by the maintainer.
- **Run #96:** stopped at metadata/whitespace validation because an obsolete
  tracked `ZyrOS_0.0.72.patch` contained trailing whitespace. The workflow did
  not reach Rust tests, kernel compilation, ISO generation, or QEMU. That
  obsolete patch artifact is removed from this cleaned source package.
- **Current target:** x86-64 in QEMU; Rust `no_std`; Limine boot adapter.

PMM remains the normal-boot physical allocator. Buddy is not activated in the
normal boot path. The 0.0.73 detached page-table generic backend is a candidate
change and still requires exact-commit CI validation. ZyrOS is experimental;
it is not yet a usable desktop, mobile, or general-purpose server OS.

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
