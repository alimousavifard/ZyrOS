# ZyrOS roadmap

This roadmap describes intended engineering order. A milestone is complete only when its acceptance criteria pass on the exact pushed commit. The roadmap is not a release-date promise.

## Track A — Repository and engineering foundation

| Milestone | Goal | Status | Acceptance gate / remaining work |
|---|---|---|---|
| A0 | Canonical documentation, explicit license, provenance, security policy and repository hygiene | Baseline established; metadata-checker correction awaiting exact-commit CI | Checker must enumerate Git-index paths, ignore `.git` metadata, reject tracked generated artifacts, and pass regression tests; platform lockfile, dependency license inventory and CI quality gates remain open |
| A1 | Hardware Accessed-bit correctness in detached page-table walks | **Accepted — CI #143** | Accessed-only policy test and all QEMU profiles passed on `ac54754` |
| A2 | Post-resume candidate retention audit | **Accepted — CI #143** | CR3 profile reports zero failure mask; root, workspace, translations and PMM predicates pass |
| A3 | Reproducible hosted platform workspace | Open | Generate/commit `platform/Cargo.lock`; run platform tests with `--locked` |
| A4 | Automated source quality gates | Open | Establish formatting baseline and add `cargo fmt --check`; define and adopt Clippy warning policy |
| A5 | Dependency and release governance | Open | Review transitive licenses/advisories; define hardware support, release tags and artifact signing |

Do not treat Track A as release-ready until A3–A5 are closed. Kernel feature development may continue only where it does not rely on unresolved production activation assumptions.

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

This track can progress in a hosted environment without waiting for the kernel scheduler or filesystem.

1. Model Gateway and provider adapters.
2. Policy and data-classification enforcement.
3. Persistent Memory/Context interfaces with user-controlled retention.
4. Planner and task graph.
5. Agent Runtime with bounded capabilities.
6. Tool Registry and deterministic Execution Broker.
7. Human confirmation, audit, verification and rollback contracts.
8. Local/offline baseline and optional remote providers.
9. Integration through a versioned ZyrOS System API.

The hosted runtime must not be granted privileged kernel access merely because it is part of the same product.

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

No milestone may be described as accepted until:

- host tests pass;
- freestanding target checks and kernel build pass;
- ELF permission checks pass;
- ISO creation passes;
- all relevant QEMU profiles pass;
- metadata and whitespace checks pass;
- diagnostics match the claimed acceptance criteria;
- documentation reflects the exact tested commit.

Production CR3 activation, SMP, process isolation, or AI-controlled system execution must not be enabled by roadmap pressure. Each requires its own security review and acceptance evidence.
