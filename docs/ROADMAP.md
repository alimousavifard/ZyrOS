# ZyrOS roadmap

This roadmap describes intended engineering order. A milestone is complete
only when its acceptance criteria pass on the exact pushed commit. It is not
a release-date promise.

## Track A — Repository and engineering foundation

| Milestone | Goal | Status | Acceptance gate / remaining work |
|---|---|---|---|
| A0 | Canonical documentation, explicit license, provenance, security policy and repository hygiene | **Accepted — CI #147** | Git-index inventory regression tests and full workflow pass on `9050443` |
| A1 | Hardware Accessed-bit correctness in detached page-table walks | **Accepted — CI #143, retained by #147** | Accessed-only policy test and all QEMU profiles pass |
| A2 | Post-resume candidate retention audit | **Accepted — CI #143, retained by #147** | CR3 profile reports zero failure mask; root, workspace, translations and PMM predicates pass |
| A3 | Reproducible hosted platform workspace | In progress | CI bootstraps `platform/Cargo.lock`, runs tests with `--locked`, and uploads the lockfile; commit the reviewed artifact to close this item |
| A4 | Automated source quality gates | In progress | Rustfmt is a required CI gate; Clippy runs to establish warning baseline before adopting `-D warnings` |
| A5 | Dependency and release governance | In progress | SPDX license audit added; complete advisory review, supported hardware matrix, release tags and artifact signing |

Track A is not release-ready until A3–A5 are closed. Kernel feature work must
not rely on unresolved production activation assumptions.

## Track B — Kernel execution foundation

| Milestone | Goal | Required evidence |
|---|---|---|
| B1 | Production Address Space design | Complete dependency inventory, activation contract, rollback and reclamation design, explicit NO-GO blockers |
| B2 | Interrupt controller and hardware timer | Hardware interrupt routing, timer calibration, exception/IRQ separation and QEMU tests |
| B3 | Kernel threads | Stack ownership, thread lifecycle, context switch, cancellation and resource reclamation |
| B4 | Scheduler | Deterministic run queues, preemption policy, timer integration and multi-thread tests |
| B5 | Process address spaces and User Mode | Enforced privilege separation, per-process mappings, safe entry/exit and teardown |
| B6 | System-call ABI and IPC | Versioned syscall contract, validation, capability checks and message lifecycle |
| B7 | Storage, filesystem and device framework | Device discovery, block I/O, persistent filesystem and failure recovery |
| B8 | Networking and service runtime | Network drivers, protocol stack, service lifecycle and observability |
| B9 | Minimal usable execution environment | Launchable user workload, storage, basic I/O, system services and recoverable shutdown/reboot |

## Track C — Intelligence Core (parallel hosted development)

This track can progress in a hosted environment without waiting for the kernel
scheduler or filesystem:

1. Model Gateway and provider adapters.
2. Policy and data-classification enforcement.
3. Persistent Memory/Context interfaces with user-controlled retention.
4. Planner and task graph.
5. Agent Runtime with bounded capabilities.
6. Tool Registry and deterministic Execution Broker.
7. Human confirmation, audit, verification and rollback contracts.
8. Local/offline baseline and optional remote providers.
9. Integration through a versioned ZyrOS System API.

The hosted runtime must not receive privileged Kernel authority merely because
it is part of the same product.

## Track D — Device Fabric

1. Stable Node identity and trust enrollment.
2. Authenticated discovery and capability exchange.
3. Persistent atomic replay protection.
4. Versioned transport and message lifecycle.
5. Classification-aware work placement.
6. Destination-side policy enforcement.
7. Signed receipts and cross-Node audit.
8. Failure recovery, retry and cancellation.

## Release gates

No milestone may be described as accepted until host tests, freestanding
checks, Kernel build, ELF permission checks, ISO creation, relevant QEMU
profiles, metadata and whitespace checks, dependency policy, and exact-commit
diagnostics pass. Production CR3 activation, SMP, process isolation, and
AI-controlled system execution each require independent security review and
acceptance evidence.


## C1.3.12 acceptance gate

- Format both independent Cargo workspaces in the CI bootstrap run.
- Verify both workspaces with rustfmt after formatting.
- Preserve a dependency-license report even when Cargo metadata fails.
- Produce a complete source ZIP whose manifest identifies working-tree formatting changes.
- After committing that formatted snapshot, restore strict `--check` mode.


## Repository governance and allocator acceptance gate — C1.3.14

Before moving to Production Address Space work, exact-commit CI must:
- pass the package-specific legacy license override regression tests;
- produce a zero-failure dependency report for the exact locked dependency set;
- pass strict Rustfmt checks for both independent workspaces;
- pass Host memory and Hosted Platform tests;
- build and inspect the Kernel ELF;
- generate the ISO and pass the complete existing QEMU profile matrix.

The two legacy license overrides are exact and checksum-bound. Any dependency
version, source, declaration or checksum change requires renewed review.


C1.3.14 additionally requires:
- `clippy::never_loop` is removed by a semantically equivalent single-pass branch;
- the reservation-aware PMM integration test proves the reserved frame is
  skipped and the next valid frame is issued;
- the exact-commit CI passes both Clippy jobs, Kernel build, ELF, ISO and the
  full QEMU matrix without weakening lint policy.
