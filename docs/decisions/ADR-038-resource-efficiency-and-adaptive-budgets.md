# ADR-038: Resource efficiency and adaptive resource budgets

- **Status:** Proposed for review
- **Date:** 2026-12-11
- **Decision owners:** ZyrOS project maintainers
- **Related documents:** [Resource efficiency policy](../RESOURCE_EFFICIENCY.md), [Budget contract template](../RESOURCE_BUDGET_CONTRACT_TEMPLATE.md), [Architecture](../ARCHITECTURE.md), [Security model](../SECURITY_MODEL.md), [Roadmap](../ROADMAP.md)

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
2. **Optimize within hard constraints, not by one score.** Security, functional
   correctness, required deadlines, recovery reserves, isolation and fairness
   are constraints, not negotiable score weights. Among candidates that satisfy
   them, compare RAM, CPU, storage, network, power/thermal behavior, latency and
   throughput for the declared device and workload.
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
9. **Require a Resource Budget Contract.** Every system-significant subsystem,
   service or workload must identify its owner, scope, device class, resource
   dimensions, minimum safe working set, target, enforced maximum, emergency
   reserve, enforcement method, pressure response, recovery and measurement
   source. Budgets are hierarchical and child workloads cannot bypass parent
   limits.
10. **Make pressure handling explicit.** Resource pressure is tracked per
    dimension. Memory recovery uses ordered, reversible reclamation and
    admission control; it never reclaims live, pinned or ambiguously owned
    memory. Hard-limit exhaustion fails safely and predictably.
11. **Prevent resource monopolization.** Services, users, workloads and Agents
    are subject to quotas and admission rules. CPU and I/O use fair or weighted
    scheduling where appropriate; critical reserves and trusted deadlines are
    protected from best-effort work.
12. **Keep AI advisory.** Intelligence may propose bounded resource actions,
    but deterministic local policy and resource managers validate them. AI,
    remote telemetry and network connectivity are not required for safe
    resource decisions and cannot change Kernel invariants or emergency
    reserves.
13. **Stabilize adaptive control.** Adaptive decisions use validated
    measurements, hysteresis, cooldowns and rate limits; stale or missing
    telemetry falls back to deterministic policy.
14. **Separate resource class from platform capability.** Hardware support
    claims must record architecture, memory/CPU topology, MMU/IOMMU/DMA,
    accelerator, firmware and other relevant platform capabilities, not RAM
    size alone.
15. **Protect telemetry.** Resource observations are minimized, access
    controlled and bounded; resource optimization does not justify collecting
    unrelated user content or secrets.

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
- More policy and measurement work is required before adaptive resource
  enforcement can be claimed as implemented.
- The Kernel remains the final enforcement boundary for privileged memory and
  device operations; the hosted Resource Policy Manager cannot override it.
- Resource budgets, pressure handling and telemetry introduce their own
  overhead, which must be measured and bounded.

## Initial implementation sequence

1. **R-01 — Resource baseline:** split ELF sections and fixed BSS workspaces;
   measure boot peak, boot-complete/quiescent memory, allocator metadata, page
   tables and Stack high-water. Measure steady-state workload memory only when
   a sustained runtime exists; mark it unavailable for the current boot-only
   Kernel. This is measurement-only.
2. **R-02 — Constrained-memory validation:** add QEMU RAM-size profiles,
   admission/fallback and explicit exhaustion tests; establish supported
   minimums only from complete evidence.
3. **R-03 — Kernel metadata and paging efficiency:** evaluate compact or
   dynamically sized metadata, workspace sizing and page-table overhead only
   after R-01/R-02, retaining bounded bootstrap behavior and PMM fallback.
4. **R-04 — Runtime budget and pressure enforcement:** define hierarchical
   contracts, admission control, per-service/workload quotas, fairness,
   back-pressure, ordered reclamation and recoverable exhaustion as the
   process/service runtime becomes available.
5. **R-05 — Compute, I/O and power efficiency:** add CPU scheduling budgets,
   starvation/priority-inversion handling, bounded storage/network queues and
   energy/thermal-aware policies where the platform exposes reliable controls.
6. **R-06 — Resource-aware Intelligence:** bound model residency, context,
   retrieval, tool output and Agent concurrency; route local/remote/hybrid work
   under deterministic resource and security policy.
7. **R-07 — Cross-device validation:** maintain a platform-capability matrix
   and repeatable RAM, CPU, storage, network, power and latency benchmarks
   across declared device classes.

The sequence is dependency-aware. For example, AI-assisted resource placement
must wait for trustworthy telemetry, a local policy manager, workload identity,
resource contracts and recovery semantics. Distributed placement is advisory
until destination-side admission and authorization are independently enforced.

## Validation boundary

This ADR is an architecture policy proposal. It does not claim that low-RAM
profiles, dynamic metadata, service resource enforcement, local AI model
management, production CR3 activation or any listed future runtime capability
is implemented. Exact-commit CI and subsystem-specific security/functional
evidence remain mandatory.
