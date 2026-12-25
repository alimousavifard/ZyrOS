# ZyrOS

**An Operating System Built Around Intelligence.**

ZyrOS is an independent, experimental operating-system project exploring an **agent-native computing platform**: a system designed so intelligence, policy-controlled agents, and coordinated devices can become fundamental parts of the computing environment—not merely applications layered on top of it.

- **Website:** https://zyros.ir/
- **Repository:** https://github.com/alimousavifard/ZyrOS
- **Status:** Experimental development; not a production-ready operating system.
- **Primary implementation:** Rust, targeting x86-64.

## Vision

Traditional operating systems organize computing primarily around processes, applications, and interfaces. ZyrOS explores a different model: users express goals, and system-level agents help carry out approved work across services and devices.

The long-term direction is an operating system that is:

- **Agent-native:** agents are designed as first-class system entities, with explicit identity, lifecycle, resources, and permissions.
- **User-led:** interaction should feel calm, understandable, and approachable. Assistance is available without forcing conversation or demanding constant attention.
- **Model-independent:** intelligence services should not depend on one model vendor or require cloud connectivity for essential local system operation.
- **Secure by design:** agent actions are constrained by explicit capabilities, policy checks, isolation, auditability, and human approval where appropriate.
- **Device-oriented:** the platform is intended to evolve beyond a single computer toward coordinated servers, edge devices, and other connected systems.

This is a long-term architectural direction, not a claim that these capabilities are already implemented.

## What makes ZyrOS different?

ZyrOS is not intended to be a conventional desktop operating system with a chatbot added to it. Its goal is to establish system-level foundations for intelligent, policy-governed work.

The project separates the low-level kernel from higher-level intelligence and connectivity. The kernel does not require AI, networking, cloud services, RHELMA, or an external control plane to boot and operate its core mechanisms. The architecture does not take UNIX or POSIX compatibility as a foundational requirement.

## Architecture

The project is organized around five cooperating planes:

| Plane | Responsibility | Implementation status |
|---|---|---|
| **Kernel & hardware** | Boot, CPU and memory management, address spaces, interrupts, scheduling, and hardware foundations | Active x86-64 kernel development; production runtime milestones validated in QEMU |
| **System Platform** | Versioned system APIs, services, storage, networking, security, and observability | Architecture and hosted contracts; substantial runtime work remains |
| **Intelligence Core** | Model routing, context, planning, agents, policy, execution, and verification | Architectural direction and hosted contracts; agent runtime not yet implemented |
| **Device Fabric** | Device identity, inventory, capability exchange, and controlled cross-device operations | Protocol contracts and proposed device model; registry, transport, and runtime not yet implemented |
| **Experience** | The human-facing environment, including agent interaction and other interaction surfaces | Product direction; production experience environment not yet implemented |

See [Architecture](docs/ARCHITECTURE.md) and [Product Vision](docs/PRODUCT_VISION.md) for the design and boundaries of each plane.

## Current implementation status

The current engineering effort is concentrated on the kernel and its runtime foundations.

Validated milestones include:

- x86-64 boot and QEMU-based boot diagnostics.
- Physical memory management and Buddy allocator mechanisms.
- Page-table construction, address-space isolation, and production CR3 activation.
- Kernel threads, periodic timer operation, and preemptive kernel scheduling.
- Ring 3 entry and exit, process isolation, and syscall ABI v0.
- User-process timer preemption and sleep.
- A live production runtime with kernel workers and an embedded init process (PID 1).

The unified kernel-and-user dispatcher is being developed and validated as a separate candidate profile. It must not be confused with the currently accepted production scheduling path.

**Important limitations:** ZyrOS is not yet a generally usable desktop, mobile, or server operating system. The Intelligence Core runtime, Device Fabric runtime, production user experience, and several essential platform services remain future engineering work. QEMU validation is not equivalent to broad physical-hardware compatibility or production readiness.

For the latest accepted milestones, pending work, and exact validation boundaries, consult **[Current Engineering Status](docs/STATUS.md)**. That document is the authoritative source for implementation status; this README intentionally avoids duplicating the detailed CI history.

## Build and test

The supported development path is Linux, WSL2, or the GitHub Actions Ubuntu environment.

Install the stable Rust toolchain and the target:

```bash
rustup toolchain install stable --profile minimal --target x86_64-unknown-none
```

Build the kernel, create a bootable ISO, and run the QEMU test suite:

```bash
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

Run host-side Memory Core tests:

```bash
cargo test --locked -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-memory-core --target x86_64-unknown-none
```

Run hosted-platform contract tests and the dependency-license audit:

```bash
bash scripts/generate-platform-lock.sh
cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
python3 scripts/check_cargo_licenses.py
```

For prerequisites, profile-specific tests, diagnostics, and the contribution workflow, see [Development](docs/DEVELOPMENT.md).

## Documentation

| Document | Description |
|---|---|
| [Documentation index](docs/README.md) | Guide to project documentation |
| [Product Vision](docs/PRODUCT_VISION.md) | Goals, principles, and product scope |
| [Architecture](docs/ARCHITECTURE.md) | System planes, interfaces, and technical boundaries |
| [Current Status](docs/STATUS.md) | Accepted milestones, pending work, and validation evidence |
| [Roadmap](docs/ROADMAP.md) | Development stages and acceptance gates |
| [Project Completion Assessment](docs/PROJECT_COMPLETION.md) | Project-wide progress assessment |
| [Development](docs/DEVELOPMENT.md) | Build, test, and contribution workflow |
| [Security Model](docs/SECURITY_MODEL.md) | Security architecture and current limitations |
| [Device Model](docs/DEVICE_MODEL.md) | Proposed device and node contracts |
| [Resource Efficiency](docs/RESOURCE_EFFICIENCY.md) | Resource policy and efficiency goals |
| [Physical Memory Accounting](docs/RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md) | Memory accounting baseline |
| [Engineering Standards](docs/ENGINEERING_STANDARDS.md) | Engineering rules and work-breakdown conventions |
| [Work Breakdown Structure](docs/WORK_BREAKDOWN_STRUCTURE.md) | Work-package structure |
| [Implementation and Commit Plan](docs/IMPLEMENTATION_COMMIT_PLAN.md) | Implementation planning |
| [Architecture Decision Records](docs/decisions/README.md) | Recorded architectural decisions |
| [Changelog](CHANGELOG.md) | Project change history |
| [Historical Project Archive](docs/REFERENCE/PROJECT_HISTORY.md) | Detailed historical engineering record |

## Contributing

ZyrOS is under active development. Contributions, technical review, issue reports, and discussion are welcome.

Before proposing a change:

1. Read the [Architecture](docs/ARCHITECTURE.md) and relevant [Architecture Decision Records](docs/decisions/README.md).
2. Check the [Current Status](docs/STATUS.md) and [Roadmap](docs/ROADMAP.md) to understand existing work and constraints.
3. Follow the build, test, and review requirements in [Development](docs/DEVELOPMENT.md).

Please include reproducible test evidence for changes that affect kernel behavior, memory safety, scheduling, or boot flow.

## License

Project-authored ZyrOS code and documentation are dual-licensed under **MIT OR Apache-2.0**, at the recipient's choice. Both licenses permit commercial use, modification, and redistribution, subject to their respective terms and notice requirements.

This is a permissive, non-exclusive licensing model; it does not grant exclusive commercial rights. Third-party components remain subject to their own licenses. See [Commercial Use](docs/COMMERCIAL_USE.md), [Licensing](docs/LICENSING.md), [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), and [NOTICE](NOTICE).

---

ZyrOS is an ongoing research and engineering project. Its long-term vision is ambitious; its implementation status is documented separately and should be evaluated against the evidence linked above.
