# ZyrOS

**Your World. One Intelligence.**
**AI-Native Computing Platform**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system and computing-platform research project. Its long-term architecture combines a small, modular Rust kernel, user-space system services, a model-independent Intelligence Core, secure autonomous execution and a federated Device Fabric.

The Kernel remains independent: boot and fundamental local operation must not depend on AI, RHELMA, networking, Cloud or an external control plane.

## Current source baseline

- **Kernel version:** 0.0.80 (experimental development source; no 0.0.81 release tag has been cut).
- **Latest accepted source commit:** `f554f06` (Phase C1.3.5; CI #138).
- **Latest accepted CI:** GitHub Actions #138 passed for `f554f0631d45e1177cc3a04080856b60b3fcd463` and produced the 0.0.80 ISO (1.46 MB) and boot diagnostics (39.8 KB).
- **Historical exact-commit baseline:** GitHub Actions #132 accepted commit `970bbff19832a6665185a816dd53c0ed88887172` as the preceding C1.1.2 validation milestone.
- **Accepted memory hardening:** C1.3.4 verifies a forced HHDM NX transaction rollback after five local TLB invalidations: all 16 original PTEs are restored, all 16 rollback invalidations execute, the alias audit matches its original state, and the subsequent NX commit leaves zero executable and zero W+X aliases in the reserved 64 KiB test zone.
- **Accepted CR3 rollback probe:** C1.3.5 verifies candidate-root activation in the dedicated QEMU profile, restoration of the exact old CR3 after a controlled `#UD`, and continuation through `IRETQ`. Candidate page-table frames remain intentionally retained until the test profile halts.
- **QEMU coverage:** Normal, Exception, IST1, CR3 Rollback, and HHDM NX Rollback profiles pass. The CR3 continuation remains test-only; production Address Space activation remains disabled.
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine boot adapter.
- **Memory boundary:** the Buddy manager commits its source-derived zones and passes bounded allocation/free and multi-order stress tests in Normal, Exception and IST profiles. The CR3 rollback-only profile retains candidate page-table frames for its transition and post-resume audit.
- **C1.3.6 validation result:** candidate commit `1235ec2` passed build and the first three boot profiles, but the dedicated CR3 rollback profile failed the post-`IRETQ` candidate-retention audit. The available log confirms CR3 restoration and IRETQ continuation, but did not identify which individual retention predicate failed.
- **Next candidate:** C1.3.7 adds per-condition diagnostics for root identity, workspace geometry and frame uniqueness, kernel and stack translations/permissions, PMM accounting, Buddy claims, and interrupt state. It preserves every C1.3.6 acceptance predicate and the production `NO-GO` boundary; no audit condition is weakened or removed.

Production CR3 activation remains `decision=NO-GO`. The test-only rollback probe is not production transition evidence. Scheduler, process isolation, user mode, production IPC, filesystem, networking, broad drivers, service manager and native application runtime remain future work. ZyrOS remains experimental and is not a stable or generally usable desktop, mobile or server operating system.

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
- [Architecture Decision Records](docs/decisions/) — accepted and proposed architecture decisions.
- [Platform Workspace](platform/README.md) — hosted Rust contracts and test commands.
- [ZIP Apply Guide](docs/ZIP_APPLY_GUIDE.md) — safe steps for applying this source-only bundle to a Git branch.

## Repository hygiene

Do not commit generated patch files, per-run repair patches, local build outputs, ISO images, temporary diagnostics, credentials or private keys. Keep the root Kernel workspace independent from the hosted platform workspace. Use a clean clone/branch and review `git status --short` before committing.


## Historical phase — C1.3 HHDM alias geometry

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
