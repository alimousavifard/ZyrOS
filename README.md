# ZyrOS

**Your World. One Intelligence.**
**AI-Native Computing Platform**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system and computing-platform research project. Its long-term architecture combines a small, modular Rust kernel, user-space system services, a model-independent Intelligence Core, secure autonomous execution and a federated Device Fabric.

The Kernel remains independent: boot and fundamental local operation must not depend on AI, RHELMA, networking, Cloud or an external control plane.

## Current source baseline

- **Kernel version:** 0.0.80 (accepted experimental development milestone; not a stable OS release).
- **Accepted source commit:** `f39187f6e2de6143121f605f9431e2a164431b6c`.
- **Accepted CI:** maintainer-reported GitHub Actions #114 passed for the exact commit and produced the 0.0.80 ISO (`sha256:ed2f426ff5310547e08675bc637a2b655eba9af40bae57646edbac5ea36bd6d9`) and boot diagnostics (`sha256:aed349d63e134d45282328a8d11b12e5feeef7d74af90144f4dea91682316a4e`).
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine boot adapter.
- **Memory boundary:** PMM remains the general normal-boot allocator. The accepted 0.0.80 batch API validates complete source-plan coverage and commits all prepared zones with one domain-wide ownership publication, but the normal boot path still performs a reversible construction rehearsal (`committed=0 restored=1`). In the normal QEMU diagnostics, the source-derived inventory contains 56 zones and 64,835 4 KiB frames, with 1,566,232 bytes of planned Buddy metadata. The separate Buddy page-table experiment uses a reserved 16-frame test zone and is not the global RAM allocator.
- **Next design milestone:** 0.0.81 proposes late-boot activation of a complete `ClaimedBuddyZoneManager` after all PMM-specific consumers are quiescent. PMM remains the bootstrap allocator; capacity or pre-commit failures keep/reconstruct PMM. After the irreversible commit, PMM rollback is forbidden.

The 0.0.80 QEMU diagnostics retain `decision=NO-GO` for production CR3 activation. The dedicated CR3 rollback scenario verifies a controlled rollback, but does not satisfy the independent activation-readiness gate. ZyrOS remains experimental and is not a stable or generally usable desktop, mobile or server operating system. Scheduler, process isolation, user mode, production IPC, filesystem, networking, broad drivers, service manager and native application runtime remain future work.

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
