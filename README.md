# ZyrOS

**Your World. One Intelligence.**
**AI-Native Computing Platform**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system and computing-platform research project. Its long-term architecture combines a small, modular Rust kernel, user-space system services, a model-independent Intelligence Core, secure autonomous execution and a federated Device Fabric.

The Kernel remains independent: boot and fundamental local operation must not depend on AI, RHELMA, networking, Cloud or an external control plane.

## Current source baseline

- **Kernel version:** 0.0.80 (the source remains an experimental development candidate; no 0.0.81 release tag has been cut).
- **Latest accepted source commit:** `d3802279f8286e72ac875e9a62cb53ab219656d9`.
- **Latest accepted CI:** GitHub Actions #122 passed for that commit and produced the 0.0.80 ISO (`sha256:45df173556f050ff308dd58fb058ce6f350d0b0b6e530e80294bc4f1fc165ece`) and boot diagnostics (`sha256:e1d5ede1265629d3788f3f33c0b2ac110b5cefcac0995476d67e2897b91ca224`).
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine boot adapter.
- **Memory boundary:** PMM remains the general normal-boot allocator. Phase B now simultaneously prepares and audits all 55 source-derived Buddy zones covering 64,804 4 KiB frames. The batch manager preflight succeeds; each descriptor arena requires 8,800 bytes of its 65,536-byte capacity. The boot path deliberately drops the prepared batch and restores PMM (`manager_preflight=1 committed=0 restored=1`). The separate Buddy page-table experiment still uses a reserved 16-frame test zone and is not the global RAM allocator.
- **Latest unaccepted source candidate:** commit `5d55e55` (QEMU run `47672836317` built the kernel, inspected ELF and produced ISO, but normal boot correctly stopped at the PMM quiescence gate with 533 outstanding frame tokens).
- **Next candidate:** Phase C0.2 returns the 21 native paging test-fixture tokens and, in normal/IST/exception profiles, zeroes and returns the 512-frame detached candidate page-table workspace before the strict PMM gate. The CR3 rollback-only profile explicitly retains that candidate and defers the zero-token gate because it must load the candidate root. No Buddy ownership commit is performed.

The #122 diagnostics retain `decision=NO-GO` for production CR3 activation: the normal boot does not execute the test-only rollback probe. The dedicated CR3 rollback scenario verifies a controlled rollback but does not by itself establish production activation readiness. The Buddy page-table experiment also reports 16 active HHDM pages as writable and executable under the Limine root; the detached candidate HHDM is separately audited RW/NX. ZyrOS remains experimental and is not a stable or generally usable desktop, mobile or server operating system. Scheduler, process isolation, user mode, production IPC, filesystem, networking, broad drivers, service manager and native application runtime remain future work.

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
