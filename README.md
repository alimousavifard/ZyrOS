# ZyrOS

**Your World. One Intelligence.**
**AI-Native Computing Platform**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system and computing-platform research project. Its long-term architecture combines a small, modular Rust kernel, user-space system services, a model-independent Intelligence Core, secure autonomous execution and a federated Device Fabric.

The Kernel remains independent: boot and fundamental local operation must not depend on AI, RHELMA, networking, Cloud or an external control plane.

## Current source baseline

- **Kernel version:** 0.0.80 (the source remains an experimental development candidate; no 0.0.81 release tag has been cut).
- **Latest accepted source commit:** `cca1273e9999cc03382cd82a63c21f7227ce61e8` (Phase C1.2; CI #131).
- **Latest accepted CI:** GitHub Actions #131 passed for `cca1273`; the claimed-zone metadata-exhaustion integration test and compile-fail move-only-token contract passed. Normal/IST/Exception boot profiles committed 58 Buddy zones covering 64,792 frames; the CR3 rollback profile remained an isolated test-only transition.
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine boot adapter.
- **Memory boundary:** Phase C1.0 passed all four configured QEMU profiles. Normal, IST and Exception profiles transferred ownership of 57 Buddy zones covering 64,790 frames, audited the committed manager and completed a real allocate/free test. The CR3 rollback-only profile remains a separate non-commit test because it retains the PMM-owned candidate page-table frames for its controlled CR3 transition.
- **Latest accepted memory hardening:** Phase C1.2 is accepted by CI #131. Its host integration test verifies invalid-order and missing-class behavior, atomic `MetadataFull` failure with unchanged accounting, and complete coalescing after release. The compile-fail doctest verifies the move-only claimed-token contract.
- **Known profile difference:** CI #130 Normal/IST/Exception report 58 zones and 64,792 frames; CR3 Rollback intentionally does not commit Buddy and retains its candidate resources. Per-profile inventory remains diagnostic evidence and is not normalized.


The #131 diagnostics retain `decision=NO-GO` for production CR3 activation: the normal boot does not execute the test-only rollback probe. The dedicated CR3 rollback scenario verifies a controlled rollback but does not by itself establish production activation readiness. The Buddy page-table experiment reports 16 reserved test-zone HHDM pages as writable and executable under the Limine root; the detached candidate HHDM for allocatable ranges is separately audited RW/NX. The inherited alias remains an explicit W+X hardening item. Phase C1.3 first records the exact physical/virtual alias range and active page-table leaf geometry; no active-root permission mutation or production CR3 activation is permitted in this diagnostic phase. ZyrOS remains experimental and is not a stable or generally usable desktop, mobile or server operating system. Scheduler, process isolation, user mode, production IPC, filesystem, networking, broad drivers, service manager and native application runtime remain future work.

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


## Current next phase — C1.3 HHDM alias geometry

The accepted CI #131 baseline reports 16 pages in the reserved Buddy test-zone
HHDM alias as writable and executable under the Limine-inherited active root.
The original kernel-image virtual mapping for the same backing storage is
verified writable, supervisor-only and non-executable. This is a physical
alias permission mismatch, not evidence that the entire HHDM is RWX.

The C1.3 diagnostic candidate adds the physical base, HHDM virtual base,
covered byte range, number of distinct active leaf entries, and minimum /
maximum leaf sizes to serial diagnostics. It deliberately does not edit active
page tables, split large leaves, change CR3, or claim W^X remediation. Those
operations require a separately reviewed active-page-table mutation and TLB
invalidation design.
