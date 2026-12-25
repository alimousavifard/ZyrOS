# Contributing to ZyrOS

Thank you for considering a contribution to ZyrOS.

ZyrOS is an independent, experimental operating-system project exploring an agent-native computing platform. We are building the foundations in the open and welcome code contributions, technical reviews, testing, documentation, design feedback, and collaboration.

You do not need to work on the kernel to make a useful contribution. The project spans low-level systems, hosted platform contracts, AI and agent architecture, security, device management, infrastructure, and developer experience.

## Find a useful starting point

Before choosing a task, review:

- [Product Vision](docs/PRODUCT_VISION.md) — what ZyrOS is trying to become.
- [Architecture](docs/ARCHITECTURE.md) — system boundaries and design principles.
- [Current Engineering Status](docs/STATUS.md) — what is implemented, accepted, or still pending.
- [Roadmap](docs/ROADMAP.md) — development tracks and acceptance criteria.
- [Development Guide](docs/DEVELOPMENT.md) — environment, build, tests, and validation.
- [Security Model](docs/SECURITY_MODEL.md) — security boundaries and current limitations.
- [Licensing and Commercial Use](docs/LICENSING.md) — project licensing terms.

Choose one focused task with a clear outcome. If a proposed change affects architecture, security boundaries, public interfaces, or roadmap sequencing, open an issue or discussion before implementing it.

## Where help is useful

We welcome contributions in the following areas:

- **Kernel:** Rust, x86-64, boot, memory management, address spaces, scheduling, interrupts, and QEMU tests.
- **System Platform:** versioned APIs, hosted Rust services, storage, networking, observability, and service lifecycle.
- **Intelligence Core:** model adapters, context and memory interfaces, agent runtime design, policy enforcement, tool execution, and evaluation.
- **Device Fabric:** device identity, enrollment, capability exchange, trust, and managed-node contracts.
- **Security and reliability:** threat modeling, capability boundaries, isolation, failure handling, auditability, and recovery.
- **Developer experience:** build tooling, CI, reproducible tests, documentation, examples, and onboarding.
- **Product and ecosystem:** use-case research, UX principles, infrastructure feedback, and integration proposals.

The roadmap identifies intended work; it does not imply that a planned subsystem is already implemented. Confirm current status before building on an assumed interface.

## Development workflow

1. Check the latest accepted baseline and relevant open work.
2. Create a dedicated branch for one coherent change.
3. Keep the change as small and reviewable as practical.
4. Add or update focused tests and documentation.
5. Run the checks relevant to the affected subsystem.
6. Describe the design choice, trade-offs, test commands, and actual results in your pull request.

Do not report tests as passing unless they were actually run. Do not mark a milestone accepted until the exact pushed commit passes its required CI checks.

The supported environment and commands are documented in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). For kernel behavior, memory safety, scheduling, boot flow, or security-sensitive changes, include reproducible test evidence and explain what the tests do not cover.

## Architectural and security expectations

Contributions should preserve these project boundaries:

- Keep the freestanding Kernel independent from hosted platform crates, AI runtimes, networking, and external control planes.
- Do not give an Agent ambient or implicit Kernel authority. Privileged operations require explicit capabilities and policy enforcement.
- Preserve fail-closed behavior for security and correctness checks.
- Treat QEMU results as virtualized validation, not proof of broad hardware compatibility.
- Distinguish implemented behavior from proposals, candidates, and future plans.
- Prefer versioned interfaces and explicit compatibility rules for cross-component contracts.

If a change appears to conflict with an Architecture Decision Record, explain the conflict and propose an intentional decision update rather than silently bypassing it.

## Pull request checklist

Before requesting review, make sure your pull request:

- [ ] Explains the problem and the intended outcome.
- [ ] Is scoped to one coherent change.
- [ ] Identifies relevant architecture decisions or interfaces.
- [ ] Includes focused tests or explains why tests are not applicable.
- [ ] Reports commands and results accurately.
- [ ] Updates documentation when behavior, status, or architecture changes.
- [ ] Calls out limitations, risks, and follow-up work.
- [ ] Includes the required DCO sign-off on every commit.

## Contribution certification (DCO)

Every commit must include a Developer Certificate of Origin sign-off:

```bash
git commit -s -m "Describe the change"
```

The sign-off certifies that you have the right to submit the work under the project's public license. See the root [DCO](DCO).

Project contributions are currently accepted under **MIT OR Apache-2.0**. The [CLA template](CONTRIBUTOR_LICENSE_AGREEMENT_TEMPLATE.md) preserves a possible future option for additional commercial or proprietary relicensing. It is not active: the rights-holder identity, legal review, and a signing process have not been completed or announced. Do not assume that DCO sign-off alone grants proprietary relicensing rights.

## Communication

For a substantial proposal, start with a concise issue or discussion that covers:

- The problem or use case.
- The proposed approach.
- Which system area it affects.
- Security, compatibility, and operational implications.
- How the result could be tested.

For smaller changes, a focused pull request is welcome. Be respectful, specific, and open to technical review. Good-faith disagreement and evidence-based criticism are valuable to the project.

We appreciate every contribution—code, testing, documentation, review, and thoughtful feedback all help move ZyrOS forward.
