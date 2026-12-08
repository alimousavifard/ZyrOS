# ZyrOS

**Your World. One Intelligence.**
**Independent AI-native computing platform**

Official project home: <https://zyros.ir/>
Source repository: <https://github.com/alimousavifard/ZyrOS>

ZyrOS is an independent computing-platform research project. Its long-term design combines a small Rust kernel, a local system platform, a model-independent Intelligence Core, policy-controlled execution, and an authenticated Device Fabric.

The kernel is deliberately independent of AI, networking, cloud services, RHELMA, and external control planes. ZyrOS is not based on UNIX or POSIX as an architectural requirement.

## Current engineering status

- **Kernel package version:** `0.0.80` (experimental development version; not a stable release).
- **Latest passing exact-commit CI:** [GitHub Actions #175](https://github.com/alimousavifard/ZyrOS/actions/runs/48106751917), commit `5518319691fe8651b01a402c178f2360d9b676ec` (all jobs passed in 1m 46s).
- **Latest validated kernel behavior:** CI #175 passed strict Rust formatting, repository metadata, dependency audit, memory-core and platform tests, both Clippy jobs, freestanding kernel build, ELF/W^X audits, ISO generation, and all five QEMU profiles. QMP shutdown and full post-exit acceptance checks passed in every profile.
- **CI performance:** observed wall-clock time fell from 17m 16s in #174 to 1m 46s in #175 (89.7% lower). CI #175 did not publish exact cache-hit state or per-step timings, so the improvement is not attributed solely to caching or QMP. The next CI change adds those measurements before any parallel-job redesign.
- **QEMU coverage:** Normal, Exception, IST1, CR3 rollback and HHDM NX rollback remain enabled. No acceptance profile was removed.
- **Dependency governance:** CI #175 inspected 86 resolved packages with zero policy failures.
- **Historical repository regression:** run [47821744693](https://github.com/alimousavifard/ZyrOS/actions/runs/47821744693), commit `54d60dedadef0e2914e695bb0d32fccbeb7132ff`, stopped because the metadata checker traversed `.git`; GitHub Actions #147 (`905044332dfa15ea3229cb32557a98ed7707a985`) validated the Git-index inventory correction.
- **Historical kernel regression:** GitHub Actions #142 (`7dbbc59905425c8023a5eddeacb41aae2714578e`) exposed candidate translation failures with `failure_mask=0x14`; GitHub Actions #143 (`ac547545deb0b1fef24d89cb12c3f9948b89c112`) accepted the hardware-managed Accessed bit policy and passed with a zero failure mask.
- **HHDM alias W^X:** remediation remains deferred until active aliases, page sizes, ownership, TLB invalidation and rollback are fully covered by an accepted mutation design; see ADR-022.
- **Historical governance:** C1.3.14 was accepted by GitHub Actions #152 (`28d1daf118f310ebd8a9751f6d7e1582cdd02d20`) and C1.3.15 by GitHub Actions #153 (`f92488b53e6ae694016f3d5a63d529f8b6240402`); dependency review remains tied to exact lockfile checksums.
- **CI maintenance follow-up:** #175 reported the Node.js 20 deprecation warning for `actions/cache@v4`; the next change upgrades the cache action to its Node.js 24 line and adds explicit performance telemetry.
- **Production address-space activation:** `NO-GO`. The CR3 transition remains a test-only probe; its successful rollback/retention test does not authorize production activation.
- **Release status:** experimental kernel and hosted contracts; not a generally usable desktop, mobile, or server operating system.

The authoritative current state and validation boundary are in [docs/STATUS.md](docs/STATUS.md).

## Architecture at a glance

| Plane | Responsibility | Current state |
|---|---|---|
| Kernel & hardware | Boot, CPU, memory, page tables, interrupts, scheduling, drivers | Early x86-64 foundation |
| System platform | System API, services, storage, networking, security, observability | Architecture and contracts |
| Intelligence Core | Model routing, context, planning, agents, policy, execution and verification | Hosted contracts; runtime not yet implemented |
| Device Fabric | Node identity, capability exchange and controlled cross-device work | Protocol contracts; transport/runtime not yet implemented |
| Experience | Shell, desktop, voice and application interaction | Design direction; not implemented |

See [Architecture](docs/ARCHITECTURE.md) for boundaries and the RHELMA relationship.

## Build and test

The supported development path is Linux, WSL2, or the GitHub Actions Ubuntu runner.

```bash
rustup toolchain install stable --profile minimal --target x86_64-unknown-none
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

Host-side memory-core tests:

```bash
cargo test --locked -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-memory-core --target x86_64-unknown-none
```

Hosted platform contract tests and dependency audit:

```bash
bash scripts/generate-platform-lock.sh
cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
python3 scripts/check_cargo_licenses.py
```

Full prerequisites, profile-specific QEMU tests, and contribution workflow are documented in [Development](docs/DEVELOPMENT.md).

## Documentation

- [Changelog](CHANGELOG.md)
- [Documentation index](docs/README.md)
- [Current status and implementation matrix](docs/STATUS.md)
- [System and product architecture](docs/ARCHITECTURE.md)
- [Roadmap and acceptance gates](docs/ROADMAP.md)
- [Development and CI workflow](docs/DEVELOPMENT.md)
- [Security model and current limits](docs/SECURITY_MODEL.md)
- [Licensing and provenance](docs/LICENSING.md)
- [Commercial use and licensing strategy](docs/COMMERCIAL_USE.md)
- [Architecture Decision Records](docs/decisions/README.md)
- [Historical implementation archive](docs/REFERENCE/PROJECT_HISTORY.md)
- [Buddy runtime design history](docs/REFERENCE/BUDDY_RUNTIME_HISTORY.md)

## License and commercial use

Project-authored ZyrOS code and documentation are dual-licensed under **MIT OR Apache-2.0**. Both options permit commercial use, modification, redistribution and sale, subject to their notice conditions. This is a non-exclusive permissive license: other recipients may also commercialize covered code. See [Commercial Use](docs/COMMERCIAL_USE.md), [Licensing](docs/LICENSING.md), [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), and [NOTICE](NOTICE). Third-party dependencies and trademarks remain under their own terms.

- **C1.3.14:** accepted by CI #152; the physical-frame allocator Clippy failure is fixed, both Clippy jobs pass, all five QEMU profiles pass, and the CR3 post-resume retention audit has a zero failure mask.
- **C1.3.15:** documentation and IRQ architecture plan accepted by CI #153.
- **C1.3.16/C1.3.17:** B2.0A ACPI RSDP discovery and unaligned root-header correction accepted by CI #157.
- **C1.3.18:** B2.0B.1 root-table parser candidate; read-only, bounded and fail-closed. It does not parse MADT/FADT or enable APIC, MMIO or interrupts.
- **Next kernel milestone:** validate the root-table catalog on exact-commit CI, then parse MADT/FADT into immutable snapshots. CPU exceptions remain separate from hardware IRQs; normal boot continues to keep interrupts disabled.
