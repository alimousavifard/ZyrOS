# ZyrOS

**Your World. One Intelligence.**
**AI-Native Computing Platform**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system and computing-platform research project. Its long-term architecture combines a small, modular Rust kernel, user-space system services, a model-independent Intelligence Core, secure autonomous execution and a federated Device Fabric.

The Kernel remains independent: boot and fundamental local operation must not depend on AI, RHELMA, networking, Cloud or an external control plane.

## Current source baseline

- **Kernel version:** 0.0.80 (the source remains an experimental development candidate; no 0.0.81 release tag has been cut).
- **Latest accepted source commit:** `179af84` (Phase C1.3.3; CI #135).
- **Latest accepted CI:** GitHub Actions #135 passed for `179af8419bbf9a90219f5300b205ab3bff36527d`; the bounded active HHDM NX transaction updated 16 PTEs, executed 16 local TLB invalidations, and verified zero executable and zero W+X aliases across the 32-record inventory for the reserved 16-frame zone.
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine boot adapter.
- **Memory boundary:** CI #135 Normal and Exception profiles commit 58 Buddy zones covering 64,795 frames; IST commits 58 zones covering 64,796 frames. All three pass PMM quiescence, ownership commit, one-frame allocate/free, multi-order stress and zone-inventory audits. The CR3 rollback-only profile reports 59 planned zones/64,793 frames and intentionally retains candidate page-table frames instead of committing Buddy. These profile-specific memory-map counts are diagnostics and are not normalized.
- **Latest accepted memory hardening:** Phase C1.3.3 is accepted by CI #135 and commits the narrowly scoped NX-only transition for the 16 reserved HHDM leaves, with retained local TLB plans and a complete post-transition alias audit. The C1.3.4 candidate adds a dedicated fault-injection profile: after all PTEs are published and five invalidations execute, it forces rollback, verifies all 16 original PTE mappings and permission/software bits (with hardware A/D bits masked), all 16 rollback invalidations, then repeats the normal NX commit.
- **Historical exact-commit baseline:** GitHub Actions #132 accepted the preceding `970bbff19832a6665185a816dd53c0ed88887172` milestone; it remains part of the recorded C1.1.2 validation history.
- **Known profile difference:** CI #130 Normal/IST/Exception report 58 zones and 64,792 frames; CR3 Rollback intentionally does not commit Buddy and retains its candidate resources. Per-profile inventory remains diagnostic evidence and is not normalized.


Production CR3 activation remains `decision=NO-GO`: the normal boot does not execute the test-only CR3 rollback probe, and the dedicated rollback scenario alone does not establish production activation readiness. CI #135 verifies the C1.3.3 NX-only transaction on the reserved 64 KiB Buddy test zone: all 16 HHDM PTEs were updated, 16 local invalidations executed, and the complete 32-alias post-audit found zero executable and zero W+X aliases. The transaction's failure path is implemented but has not yet been forced by fault injection. C1.3.4 adds a dedicated QEMU profile to inject a failure after five of the 16 invalidations, verify restoration of all 16 original PTE mappings and permission/software bits plus all 16 rollback invalidations, and then repeat the successful NX commit. The change remains a candidate until exact-commit CI validates it. The scope remains only the reserved test zone; it does not claim global HHDM W^X completion or SMP shootdown safety. ZyrOS remains experimental and is not a stable or generally usable desktop, mobile or server operating system. Scheduler, process isolation, user mode, production IPC, filesystem, networking, broad drivers, service manager and native application runtime remain future work.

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


## Current accepted phase — C1.3.1 NX transition preflight

Accepted baseline: CI #133, commit `34c7265`.
The HHDM test-zone alias consists of 16 distinct 4 KiB leaves covering
64 KiB at physical `0xFE90000` and virtual `0xFFFF80000FE90000`.

C1.3.1 adds a read-only preflight for a future NX-only permission transition.
It checks that NX is supported and EFER.NXE is enabled, maskable interrupts
are disabled, the active mapping still has the expected physical identity and
RW/supervisor/executable permissions, and all 16 addresses have a valid
global-safe local TLB invalidation plan for the current PCID. It does not write
any active PTE and does not execute TLB invalidation. The actual mutation is
deferred until a separately reviewed transaction and rollback path is ready.


## Current candidate — C1.3.2 complete physical-alias inventory

The next candidate extends the read-only inspector to enumerate every active
leaf mapping that overlaps the reserved 16-frame physical test zone. It records
the owning table frame, entry index and exact raw entry, verifies complete
kernel-image and HHDM coverage, rejects user aliases and executable large
leaves, and proves writable supervisor HHDM access to every page-table page
that contains an executable leaf. Shared executable leaf slots are rejected
until a deduplicated mutation transaction is designed.

This candidate still does not write active PTEs or execute TLB invalidation.
Its QEMU and metadata gates require the complete alias-inventory diagnostic;
exact-commit Rust build and QEMU validation remain pending. See ADR-024.
