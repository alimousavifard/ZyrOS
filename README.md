# ZyrOS

**Your World. One Intelligence.**
**AI-Native Computing Platform**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system and computing-platform research project. Its long-term architecture combines a small, modular Rust kernel, user-space system services, a model-independent Intelligence Core, secure autonomous execution and a federated Device Fabric.

The Kernel remains independent: boot and fundamental local operation must not depend on AI, RHELMA, networking, Cloud or an external control plane.

## Current source baseline

- **Kernel version:** 0.0.80 (the source remains an experimental development candidate; no 0.0.81 release tag has been cut).
- **Latest accepted source commit:** `0c6e93bd9978c39de0ff0acf4c49373c6a06dd5b` (Phase C0.3).
- **Latest accepted CI:** GitHub Actions #126 passed for that commit and produced the 0.0.80 ISO (`sha256:1239742180d62214125d173a86edb4fde32d5737aaf59df1e24891297b1cc785`) and boot diagnostics (`sha256:a1d0e7628fd50420483c5ee69c458fd069c45b05481df88a276d31a940bf62d8`).
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine boot adapter.
- **Memory boundary:** Phase C0.3 passed all four configured QEMU profiles. Normal boot reclaimed its paging fixtures and detached candidate tables, then passed PMM token quiescence with zero outstanding PMM tokens. All 56 source-derived Buddy zones were simultaneously prepared and audited, but commit was not yet performed in the accepted baseline.
- **Latest unaccepted source candidate:** Phase C1.0 adds a final post-quiescence re-handoff, rebuilds and validates the complete 56-zone prepared batch, commits all zones in one infallible manager operation, then audits and exercises a one-frame allocate/free cycle. The committed manager is retained on the non-returning bootstrap stack; no system-wide allocator API is published yet. Exact-commit CI is pending.
- **Next candidate:** validate the actual PMM-to-Buddy ownership commit and runtime allocation/free on Normal, IST and Exception QEMU profiles. The CR3 rollback-only profile intentionally remains a separate non-commit test because it must retain the PMM-owned candidate page-table frames for its controlled CR3 transition.

The #126 diagnostics retain `decision=NO-GO` for production CR3 activation: the normal boot does not execute the test-only rollback probe. The dedicated CR3 rollback scenario verifies a controlled rollback but does not by itself establish production activation readiness. The Buddy page-table experiment also reports 16 active HHDM pages as writable and executable under the Limine root; the detached candidate HHDM is separately audited RW/NX. ZyrOS remains experimental and is not a stable or generally usable desktop, mobile or server operating system. Scheduler, process isolation, user mode, production IPC, filesystem, networking, broad drivers, service manager and native application runtime remain future work.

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
