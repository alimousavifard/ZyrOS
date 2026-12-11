# ZyrOS resource efficiency and adaptive resource budgets

- **Status:** Proposed engineering policy; implementation and target-device support remain unclaimed.
- **Scope:** Kernel, memory core, system platform, services, workloads, Intelligence Core, Device Fabric and build/release pipeline.
- **Decision record:** [ADR-038](decisions/ADR-038-resource-efficiency-and-adaptive-budgets.md).

## 1. Objective

ZyrOS must use hardware resources deliberately and efficiently across heterogeneous
devices, from constrained embedded and edge systems to high-performance
workstations and servers. Resource efficiency is a cross-cutting quality
attribute, not a late optimization pass and not a Kernel-only concern.

The objective is **the best measured balance of resource use, security,
reliability and workload performance for a declared device class**. The goal is
not to minimize one number at any cost. A smaller memory footprint is not an
improvement if it causes unsafe reuse, excessive CPU work, unacceptable
latency, storage wear, network amplification or weaker isolation.

ZyrOS should scale up when resources are available and degrade gracefully when
they are constrained. Optional capabilities must not impose mandatory costs on
a device that does not use them.

## 2. Resource dimensions

Every subsystem should account for the dimensions that materially affect it:

| Dimension | Required view |
|---|---|
| RAM | File-backed image, static data, BSS, reserved physical memory, boot peak, steady-state working set, per-workload memory, caches, metadata, page tables, stacks, fragmentation and reclaimable memory |
| CPU | Idle and active utilization, execution time, scheduling/context-switch overhead, interrupt rate, wakeups, throughput and tail latency |
| Storage | Kernel/package size, resident file cache, read/write volume, write amplification, durability costs and recovery footprint |
| Network | Bytes and packets transferred, retries, connection lifetime, buffering and offline behavior |
| Power and thermal | Idle/peak power where measurable, wakeups, duty cycle, thermal throttling and energy per completed workload |
| Accelerators | GPU/NPU memory, transfer costs, utilization, model residency and fallback behavior |
| Time | Boot, resume, service-start, recovery and workload completion latency |

Metrics must have explicit units, scope, collection method and provenance. Do
not combine unlike quantities into one unqualified “memory used” or
“performance” number.

## 3. Measurement before optimization

Optimization claims must be supported by reproducible before/after evidence.

1. Identify the workload, device class, build profile, toolchain and hardware
   configuration.
2. Measure baseline and candidate under the same conditions.
3. Separate cold-start, warm-cache, idle, steady-state and peak behavior where
   relevant.
4. Record both typical behavior and worst-case or tail behavior. Use repeated
   runs and report variance where timing noise matters.
5. Include failure paths, memory pressure and recovery behavior, not only the
   successful fast path.
6. State trade-offs explicitly: RAM saved versus CPU, latency, power, storage,
   complexity or security cost.
7. Keep historical measurements; do not claim an optimization from a single
   noisy run or from a change in test conditions.

The first measurement baseline (R-01) must distinguish at least:

- ELF file size from loaded memory size;
- `.text`, `.rodata`, `.data`, `.bss` and dedicated stacks;
- fixed workspaces and their actual occupancy;
- reserved, usable, allocated, free and reclaimable physical frames;
- boot-time peak from post-boot steady-state usage;
- allocator metadata from payload memory;
- page-table frames from mapped physical memory.

A CI cache directory size, ISO size, HHDM mapped range or QEMU guest RAM
capacity is not itself a measurement of the Kernel's runtime RAM consumption.

## 4. Adaptive resource budgets

Resource budgets are defined per subsystem and supported device class rather
than by one universal constant. A budget should distinguish:

- **minimum:** the smallest safe allocation required for the subsystem to
  operate;
- **target:** the normal expected working set for the declared workload;
- **maximum:** a hard bound or policy ceiling;
- **emergency reserve:** memory or other resources retained for recovery,
  critical interrupts, diagnostics or safe shutdown.

Budgets must be derived from measurements and safety requirements. The project
does not yet declare a minimum-RAM support target. The current QEMU boot runner
uses a 256 MiB guest; lower-memory support must be demonstrated by a dedicated
memory-size matrix before it is claimed.

A resource-aware component may select a smaller cache, defer optional services,
reduce concurrency, choose a smaller model or use a remote/alternate provider
when policy permits. It must not silently exceed its budget or convert resource
pressure into weaker authorization or isolation.

## 5. Kernel and memory-management rules

The Kernel must remain small, deterministic, independently bootable and
independent of AI, network connectivity and hosted services.

- Prefer bounded and explicitly owned early-boot storage. Audit every fixed
  BSS workspace for capacity, lifetime, actual occupancy and the devices that
  require it.
- Size metadata from validated memory-map and allocator requirements where
  practical. Any dynamic metadata arena must have checked arithmetic,
  reservations, ownership accounting, a bounded failure mode and a tested
  fallback.
- Do not introduce heap dependence into early boot merely to make storage
  dynamic. Bootstrap allocation must remain deterministic and recoverable.
- Allocate optional runtime structures on demand; reclaim temporary boot
  workspaces only after all users are quiescent and ownership has been proven.
- Avoid duplicate copies of large inventories. Prefer borrowed, typed views
  when their lifetime and mutability contracts are clear.
- Bound caches, queues, descriptor pools, page-table workspaces and per-CPU
  structures. Report both capacity and occupancy.
- Use huge pages only when alignment, mapping permissions, alias safety,
  fragmentation, TLB behavior and rollback requirements make them beneficial.
  Retain smaller-page paths where finer protection or reclamation is required.
- Consider lazy mapping and deferred initialization only where faults are
  deterministic, recoverable and fully covered by validation. Memory must be
  initialized before it becomes observable to a less-trusted consumer.
- Measure stack high-water and retain explicit emergency headroom. Do not
  shrink a stack based only on average use.
- Keep diagnostics sufficient to explain resource failures; instrumentation
  overhead must itself be bounded and measured.

## 6. System platform, services and workloads

Efficiency must continue beyond the Kernel boundary:

- Start optional services on demand and stop or suspend them when unused.
- Give each service and workload explicit memory, CPU, I/O and concurrency
  limits where the runtime supports enforcement.
- Use bounded queues and back-pressure instead of unbounded buffering.
- Avoid permanent polling when an event-driven or interrupt-driven mechanism is
  appropriate and safe.
- Share immutable data where practical; avoid repeated serialization,
  allocation and copying across local service boundaries.
- Make caches size-bounded, observable and reclaimable under pressure.
- Define graceful degradation and restart/recovery behavior for service
  resource exhaustion.
- Keep the base system useful without a desktop, network, cloud connection or
  AI model.

## 7. Intelligence Core and Device Fabric

The Intelligence Core must be resource-aware without becoming a Kernel
dependency or receiving ambient privilege.

- Model/provider selection should consider available RAM, accelerator memory,
  compute capacity, latency, energy, network availability, privacy
  classification, policy and cost.
- Local models are optional capabilities. Model loading must be explicit,
  bounded and reclaimable; smaller or quantized models, remote providers and
  hybrid execution may be selected only when policy permits.
- Bound context windows, retrieval batches, agent concurrency, tool output,
  intermediate artifacts and retained memory.
- Agents must not bypass local resource limits or security policy.
- Device resource observations must include units, source and freshness.
  Remote telemetry is advisory and must not replace local admission checks.
- Distributed placement must account for transfer cost, data classification,
  trust, availability and the possibility of disconnection. A remote node's
  reported free memory is not a guarantee or authorization.

## 8. Security and reliability invariants

Resource optimization must never weaken:

- memory ownership, lifetime and reservation accounting;
- zero-before-exposure rules for newly allocated or reused memory;
- bounds checks, checked arithmetic and fail-closed validation;
- W^X, NX, supervisor/user permission boundaries and alias audits;
- TLB invalidation, quiescence, rollback and safe reclamation requirements;
- cryptographic verification, authentication, authorization, replay protection
  or audit requirements;
- emergency stack, interrupt and recovery reserves.

Do not trade away required tests, diagnostics, security checks or recovery
mechanisms to improve a benchmark. Do not reuse memory while a CPU, device,
mapping or other consumer may still reference it. On exhaustion, privileged
transitions fail closed; non-critical services may shed optional work and
recover according to an explicit policy.

## 9. Device classes and support claims

The architecture should support resource profiles such as:

- **Constrained:** limited RAM, CPU, storage or power; only essential services
  are resident.
- **General-purpose:** balanced interactive and background workloads.
- **Performance:** larger caches, higher concurrency and optional local
  acceleration.
- **Specialized:** appliance, industrial, virtualized or accelerator-specific
  profiles with explicit safety and availability requirements.

These are policy classes, not current hardware-support claims. Exact RAM/CPU
thresholds and supported architectures belong in a validated hardware matrix.
Do not publish a minimum RAM figure until the complete boot and required
workload pass at that capacity with reserves, fragmentation and failure paths
accounted for.

## 10. Resource-efficiency acceptance gates

A resource-affecting change should provide:

1. a named baseline and workload;
2. before/after measurements with units and collection method;
3. a clear explanation of the trade-off and expected device classes;
4. correctness, security and failure-path tests;
5. evidence that resource exhaustion remains bounded and recoverable;
6. confirmation that no unrelated device class regresses beyond its approved
   budget;
7. updated documentation and machine-readable budgets when those are
   introduced.

The CI roadmap should grow from reporting to enforcement in stages:

- establish a trustworthy ELF/section/BSS/workspace and runtime baseline;
- add constrained-RAM QEMU profiles and explicit OOM/fallback cases;
- track static and dynamic memory, allocator metadata and Stack high-water;
- add repeatable CPU, boot-time, I/O and service working-set benchmarks as
  those subsystems become runnable;
- add model/agent resource-budget tests before enabling local Intelligence
  workloads.

A benchmark gate must not replace functional, security, licensing, formatting,
or exact-commit QEMU acceptance gates.

## 11. Current evidence and open work

CI #231 accepted K-04D3 on exact commit
`ff6d7d103142d3b46db93bd5d4e63832c03eb2c7`. Its nine QEMU profiles used the
existing 256 MiB guest configuration and reported final Bootstrap Stack
headroom from 48,600 to 49,784 bytes. This is useful boot-path and Stack
evidence, not proof of a minimum-RAM target or total runtime footprint.

The CI ELF report contains four `PT_LOAD` segments. The final writable segment
contains `.data`, `.bss` and `.bootstrap_stack`; its file size is `0xa0` bytes
and memory size is `0x20b000` bytes. This combined segment must be split into
section- and symbol-level contributors before attributing its memory to BSS
workspaces or claiming a reduction.

R-01 is therefore the next measurement task. It must first establish the
current baseline without changing allocator capacities, Stack sizes, paging
policy or security checks. Subsequent optimizations must be small, measured,
reviewable and independently reversible.
