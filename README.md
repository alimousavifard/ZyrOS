# ZyrOS

**Your World. One Intelligence.**
**AI-Native Computing Platform**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system and computing-platform research project. Its long-term architecture combines a small, modular Rust kernel, user-space system services, a model-independent Intelligence Core, secure autonomous execution and a federated Device Fabric.

The Kernel remains independent: boot and fundamental local operation must not depend on AI, RHELMA, networking, Cloud or an external control plane.

## Current source baseline

- **Kernel version:** 0.0.79 (experimental development candidate; validation pending).
- **Base commit:** `4491398a3d2b2cf3ff785434f2639bee530c27bc`.
- **Accepted base CI:** GitHub Actions #109 passed for the exact base commit and produced the 0.0.78 ISO and boot diagnostics.
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine boot adapter.
- **Memory boundary:** PMM remains the normal-boot allocator. The 0.0.79 candidate constructs and audits each source-derived Buddy zone against bounded kernel-image BSS workspaces, drops every uncommitted prepared allocator, and restores PMM. Buddy is not activated for normal RAM.

The #109 result validates the 0.0.78 base commit, not the unpushed 0.0.79 candidate. The new candidate still requires hosted tests, freestanding checks, Kernel build, ELF inspection, ISO generation and all QEMU boot-test variants. ZyrOS remains experimental and is not a stable or generally usable desktop, mobile or server operating system. Scheduler, process isolation, user mode, production IPC, filesystem, networking, broad drivers, service manager and native application runtime remain future work.

## Architecture direction

- **Kernel:** independent, small, modular and hardware-focused.
- **System Platform:** versioned System API, services, storage, networking, security, observability and recovery.
- **Intelligence Core:** model routing, memory/context, planning, Agent runtime, governance, execution broker and verification.
- **Device Fabric:** authenticated device discovery, capability exchange and controlled cross-Node work.
- **RHELMA:** optional, independently useful user-space intelligent-network platform; not a Kernel dependency.

See [Master Architecture](docs/architecture/MASTER_ARCHITECTURE.md) and [RHELMA Integration](docs/integration/RHELMA_INTEGRATION.md).

## Build and test

Use Linux, WSL2 or GitHub Actions with the toolchain in `rust-toolchain.toml` and the required host tools installed.

Kernel and memory core:

```bash
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check -p zyros-memory-core --target x86_64-unknown-none
```

Hosted platform contracts (separate workspace; not a Kernel dependency):

```bash
cargo test --manifest-path platform/Cargo.toml --workspace --target x86_64-unknown-linux-gnu
```

## Documentation

- [Project Manual](docs/PROJECT_MANUAL.md) — canonical kernel status, implementation matrix, history and contribution rules.
- [Master Architecture](docs/architecture/MASTER_ARCHITECTURE.md) — consolidated product and system architecture.
- [RHELMA Integration](docs/integration/RHELMA_INTEGRATION.md) — ownership boundary, code reuse map and integration sequence.
- [Architecture Decision Records](docs/decisions/) — proposed decisions requiring approval.
- [Platform Workspace](platform/README.md) — hosted Rust contracts and test commands.
- [ZIP Apply Guide](docs/ZIP_APPLY_GUIDE.md) — safe steps for applying this source-only bundle to a Git branch.

## Repository hygiene

Do not commit generated patch files, per-run repair patches, local build outputs, ISO images, temporary diagnostics, credentials or private keys. Keep the root Kernel workspace independent from the hosted platform workspace. Use a clean clone/branch and review `git status --short` before committing.
