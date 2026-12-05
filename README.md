# ZyrOS

**A New Kind of Operating System**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research project. Its long-term
direction is a small, modular operating-system core with infrastructure
products above it. Any future AI coordination service remains outside the
kernel; boot and basic operation must not depend on a network or AI model.

## Current status

- **Development candidate:** 0.0.78 — reversible PMM-to-Buddy handoff rehearsal.
- **Last accepted milestone:** 0.0.77 — full-capacity Buddy metadata workspace preflight.
- **Accepted CI evidence:** GitHub Actions #105 passed on commit
  `d393b41e71869a6448c478266c69fd38b6b628b1` and produced the 0.0.77 ISO
  (1.44 MB) and boot diagnostics (24.4 KB), as reported by the maintainer.
- **Previous accepted evidence:** GitHub Actions #103 passed on commit
  `7078cbbe2a984a05312c9dcbb93e06c95415e037` and produced the 0.0.76 ISO.
- **Previous accepted milestone:** GitHub Actions #98 passed on commit
  `1488371e73c77129957492f41c683a981425448d` and produced the 0.0.74 ISO.
- **Current target:** x86-64 in QEMU; Rust `no_std`; Limine boot adapter.

The accepted 0.0.75 milestone audits Buddy HHDM admission. The accepted
0.0.76 milestone completes a real Buddy-backed detached page-table lifecycle
experiment using a dedicated, kernel-reserved test pool. The accepted 0.0.77
milestone adds a source-derived, full-capacity metadata preflight for every
planned Buddy zone. GitHub Actions #105 passed the exact 0.0.77 commit and
produced its ISO and boot diagnostics. The 0.0.78 candidate rehearses the
reversible PMM-to-Buddy domain handoff: it revalidates all zone plans, tests
exclusive single-use claims and duplicate rejection, then restores PMM without
constructing or committing a Buddy allocator. Production Buddy activation and
CR3 switching remain disabled.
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
