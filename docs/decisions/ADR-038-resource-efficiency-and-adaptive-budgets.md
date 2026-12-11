# ADR-038: Resource efficiency and adaptive resource budgets

- **Status:** Proposed for review
- **Date:** 2026-12-11
- **Decision owners:** ZyrOS project maintainers
- **Related documents:** [Resource efficiency policy](../RESOURCE_EFFICIENCY.md), [Architecture](../ARCHITECTURE.md), [Security model](../SECURITY_MODEL.md), [Roadmap](../ROADMAP.md)

## Context

ZyrOS is intended to run across heterogeneous hardware, including constrained
embedded and edge devices as well as general-purpose and high-performance
systems. Resource efficiency therefore affects every product plane: Kernel,
memory management, system services, workloads, Intelligence Core, Device
Fabric and the build/release pipeline.

Optimizing only for minimum RAM would be incomplete. A design that saves memory
by increasing CPU time, latency, storage writes, network traffic, energy use or
security risk may be worse for the target device and workload. Conversely,
large fixed reservations and always-resident optional services can make a
capable system unnecessarily expensive on constrained devices.

The current CI baseline provides strong functional boot evidence but not a
low-memory support claim. CI #231 runs QEMU with a 256 MiB guest. Its final
Bootstrap Stack headroom is measured, while the complete Kernel runtime
footprint and lower-RAM limits have not yet been established.

## Decision

Adopt **resource efficiency as a cross-cutting architecture requirement**.
ZyrOS components must use adaptive, explicit and measurable resource budgets
while preserving security, correctness, reliability and workload performance.

The decision has these rules:

1. **Measure before optimizing.** Every material optimization must identify its
   workload/device class and provide reproducible before/after evidence.
2. **Optimize the system trade-off, not one metric.** Account for RAM, CPU,
   storage, network, power/thermal behavior, latency and throughput as
   applicable.
3. **Adapt to device capability.** Optional services, caches, concurrency,
   metadata and AI models must be bounded and selected according to explicit
   resource budgets.
4. **Keep the Kernel small and deterministic.** The Kernel remains independently
   bootable and does not depend on AI, networking, cloud services or hosted
   components.
5. **Prefer on-demand and reclaimable resources.** Avoid unnecessary fixed
   reservations, duplicate copies, unbounded queues and always-resident optional
   functionality. Early boot remains bounded and deterministic.
6. **Preserve security invariants.** Resource pressure or optimization must not
   weaken ownership, zeroing, W^X, isolation, checked arithmetic, TLB
   correctness, rollback, authorization, cryptography or audit.
7. **Fail safely under pressure.** Privileged transitions fail closed;
   non-critical workloads may degrade or shed optional work under an explicit
   recoverable policy.
8. **Do not invent minimum hardware claims.** Minimum RAM/CPU/storage targets
   require a measured support matrix and complete workload validation.

## Consequences

### Positive

- Low-resource devices are first-class design targets rather than late ports.
- Resource costs become visible at subsystem boundaries.
- Fixed-capacity workspaces, caches, queues and model residency require explicit
  justification and occupancy evidence.
- Future service and AI runtimes can adapt to available hardware without
  changing Kernel security authority.

### Costs and constraints

- More measurement, telemetry and benchmark maintenance are required.
- Resource profiles need explicit budgets and validation.
- Some optimizations may be rejected when they reduce one resource while
  materially worsening another or weakening security.
- A single universal minimum-RAM target is intentionally deferred.

## Initial implementation sequence

1. **R-01 — Resource baseline:** split ELF sections and fixed BSS workspaces;
   measure boot peak, steady-state memory, allocator metadata, page tables and
   Stack high-water. No allocator behavior change.
2. **R-02 — Constrained-memory validation:** add QEMU RAM-size profiles and
   memory-pressure/fallback tests; establish a support matrix from evidence.
3. **R-03 — Adaptive Kernel metadata:** evaluate dynamically sized or
   on-demand metadata only after R-01 measurements, retaining bounded
   bootstrap behavior and PMM fallback.
4. **R-04 — Runtime budgets:** add bounded service/workload memory, CPU, I/O and
   concurrency policies as those runtimes are implemented.
5. **R-05 — Resource-aware Intelligence:** bound model residency, context,
   retrieval and Agent concurrency; route local/remote/hybrid work under
   resource and security policy.
6. **R-06 — Cross-device benchmarks:** track performance, energy and resource
   use across declared hardware classes.

## Validation boundary

This ADR is an architecture policy proposal. It does not claim that low-RAM
profiles, dynamic metadata, service resource enforcement, local AI model
management, production CR3 activation or any listed future runtime capability
is implemented. Exact-commit CI and subsystem-specific security/functional
evidence remain mandatory.
