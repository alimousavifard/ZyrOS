# ZyrOS

**Your World. One Intelligence.**
**Independent AI-native computing platform**

Official project home: <https://zyros.ir/>
Source repository: <https://github.com/alimousavifard/ZyrOS>

ZyrOS is an independent computing-platform research project. Its long-term design combines a small Rust kernel, a local system platform, a model-independent Intelligence Core, policy-controlled execution, and an authenticated Device Fabric.

The kernel is deliberately independent of AI, networking, cloud services, RHELMA, and external control planes. ZyrOS is not based on UNIX or POSIX as an architectural requirement.

## Current engineering status

- **Kernel package version:** `0.0.80` (experimental development version; not a stable release).
- **Latest passing exact-commit CI:** [GitHub Actions #143](https://github.com/alimousavifard/ZyrOS/actions/runs/47812394499), commit `ac547545deb0b1fef24d89cb12c3f9948b89c112` (all jobs passed).
- **Latest attempted validation:** run [47821744693](https://github.com/alimousavifard/ZyrOS/actions/runs/47821744693), commit `54d60dedadef0e2914e695bb0d32fccbeb7132ff`, stopped in the metadata gate because the checker recursively inspected Git's internal `.git` directory. Kernel build and QEMU did not run; this is a CI-checker regression, not a kernel result.
- **Validated source baseline:** C1.3.8 repository hygiene and intermediate-entry Accessed-bit correction; CI #143 passed in 4m 36s and produced the ISO plus boot diagnostics.
- **Resolved regression:** Previous failed run: GitHub Actions #142, commit `7dbbc59905425c8023a5eddeacb41aae2714578e`, exposed candidate kernel/stack translation failures (`failure_mask=0x14`). CI #143 accepted the hardware-managed Accessed bit on intermediate entries, retained rejection of unrelated flags, and passed the post-`IRETQ` audit with `failure_mask=0`.
- **Production address-space activation:** `NO-GO`. The CR3 transition remains a test-only probe; its successful rollback/retention test does not authorize production activation.
- **Repository hardening still open:** the separate hosted `platform/` workspace needs its own committed `Cargo.lock`; transitive dependency license/advisory review and CI formatting/lint gates remain pre-release work.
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

Hosted platform contract tests:

```bash
cargo test --manifest-path platform/Cargo.toml --workspace --target x86_64-unknown-linux-gnu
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
- [Architecture Decision Records](docs/decisions/README.md)
- [Historical implementation archive](docs/REFERENCE/PROJECT_HISTORY.md)
- [Buddy runtime design history](docs/REFERENCE/BUDDY_RUNTIME_HISTORY.md)

## License

Project-authored ZyrOS code is dual-licensed under **MIT OR Apache-2.0**. See [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), and [NOTICE](NOTICE). Third-party dependencies remain under their respective upstream licenses.
