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

Optimization follows a strict priority order:

1. **Security and safety invariants:** never weakened or traded for a benchmark.
2. **Functional correctness and required deadlines:** the workload must still
   produce correct results and meet its declared safety/latency contract.
3. **Reliability and recovery:** retain required reserves, bounded failure and
   recoverability.
4. **Isolation and fairness:** one workload must not degrade unrelated or
   higher-criticality workloads beyond their declared contracts.
5. **Resource/performance optimization:** among candidates that satisfy the
   preceding constraints, select the best measured trade-off for the device and
   workload.

Do not collapse these dimensions into one universal score. Treat security,
correctness, hard deadlines and required recovery reserves as constraints;
compare RAM, CPU, latency, throughput, I/O, energy and storage costs within the
remaining feasible set. A change that improves one metric but violates a hard
constraint is rejected, not scored as a trade-off.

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
- boot-time peak from a boot-complete/quiescent snapshot; report steady-state
  workload usage only for runtimes that actually execute sustained workloads,
  and mark it unavailable for the current boot-only Kernel;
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

### 4.1 Resource Budget Contract

Every independently managed subsystem or workload must have a documented
resource-budget contract before it is allowed to consume unbounded or
system-significant resources. The contract should identify:

| Field | Required meaning |
|---|---|
| Owner | The component accountable for enforcing and reporting the budget |
| Scope | Node, subsystem, service, workload, user, Agent or child workload |
| Device class/capabilities | The declared resource profile and required platform features |
| Resource dimensions | RAM, CPU time, storage, I/O, network, accelerator memory and/or energy as applicable |
| Minimum | The minimum safe working set required for admission; not a universal support guarantee |
| Target | Expected working set or service level for the declared workload |
| Maximum | Enforced ceiling, quota or admission limit |
| Emergency reserve | Resources unavailable to ordinary workloads and retained for defined recovery/critical paths |
| Enforcement | The deterministic mechanism that applies the limit |
| Pressure response | Ordered actions when the budget or system-wide resource is under pressure |
| Recovery | Conditions for returning to normal operation and restoring deferred work |
| Measurement | Units, source, collection method, freshness, overhead and auditability |

A budget may be **hard** (enforced ceiling or reservation) or **soft** (target
used for scheduling and adaptation). The contract must say which. A target is
not a guarantee, and a configured maximum is not proof that the platform can
safely provide it. Admission must fail or degrade explicitly when the minimum
safe working set and required reserves cannot be met. Use the
[Resource Budget Contract Template](RESOURCE_BUDGET_CONTRACT_TEMPLATE.md) when
specifying a subsystem; the template is documentation, not runtime policy data.

Budgets are hierarchical. Child workloads, Agents and delegated tasks share the
parent's aggregate limit; creating additional children must not bypass the
parent quota. System-wide admission must account for Kernel reservations,
device-pinned memory, fragmentation margin and emergency reserves before
accepting workload commitments. Per-subsystem limits must not add up to more
than the resources actually available to that device class.

### 4.2 Adaptive policy stability

Adaptive controllers must avoid oscillation and resource thrashing. They should
use measured thresholds, hysteresis, minimum dwell/cooldown intervals,
rate-limited changes and bounded decision frequency. Thresholds must be
validated against real workloads; this policy does not prescribe arbitrary
global percentages. Stale, missing or contradictory telemetry must cause a
safe deterministic fallback, not optimistic admission.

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

### 8.1 Resource pressure and exhaustion

Resource pressure is tracked independently for each constrained dimension.
Memory pressure must distinguish at least **normal**, **elevated**, **critical**
and **exhausted** states. Transition thresholds and hysteresis are derived from
measurements and device requirements, not copied as universal constants.

The memory-recovery order should prefer actions that are safe, reversible and
least disruptive:

1. Reclaim clean, reconstructible caches and other explicitly reclaimable data.
2. Shrink optional buffers and queues, applying back-pressure to producers.
3. Reduce optional concurrency, prefetching, model batch sizes or other
   workload-controlled reservations.
4. Suspend or stop explicitly optional workloads using their lifecycle contract.
5. Reject new non-critical admissions and return a bounded resource error.
6. Preserve emergency reserves for critical diagnostics, interrupt handling,
   recovery and safe shutdown.

This order is a policy preference, not permission to reclaim a resource whose
ownership or lifetime is uncertain. Active page tables, Kernel stacks, pinned
DMA buffers, in-flight I/O, security state and any memory still reachable by a
CPU or device must not be reclaimed merely to satisfy a budget. Reclamation
requires proven quiescence, ownership and the relevant invalidation protocol.

At exhaustion, allocation and privileged transitions must fail safely and
predictably. The system must not corrupt state, silently overcommit a hard
limit, reuse live memory or disable security checks. A panic is not a general
memory-pressure strategy; fatal handling is reserved for violated Kernel
invariants or unrecoverable states. Recovery must have explicit retry and
backoff conditions.

### 8.2 Fairness, priority and anti-starvation

Resource control must prevent one service, user, workload or Agent from
monopolizing shared resources. Use hierarchical quotas and admission control;
apply fair or weighted scheduling to divisible resources such as CPU and I/O;
and define priority, reservation and aging rules for critical or waiting work.
A workload cannot assign itself a trusted priority or enlarge its quota by
delegating work to child Agents.

Memory is not fully interchangeable with CPU time: memory limits and admission
must be enforced separately from scheduling weights. Critical reserves and
deadline-bound workloads require explicit trusted policy and must not be
displaced by best-effort work. Fairness must not delay interrupt, recovery or
other safety-critical paths.

### 8.3 Intelligence authority boundary

The Intelligence Core may observe approved resource telemetry and propose
bounded actions such as reducing concurrency, evicting eligible caches,
selecting a smaller model or choosing an approved execution location. It must
not directly mutate Kernel allocator state, page tables, reservations,
interrupt budgets, emergency reserves or security policy.

Every proposal must pass a deterministic local policy and resource manager
that checks identity, capability, scope, budget, current state and safety
invariants. The Kernel enforces privileged limits independently. If AI, the
network or remote telemetry is unavailable, stale or incorrect, deterministic
local policy remains sufficient for safe operation. AI recommendations are
advisory and must never be a prerequisite for critical resource decisions.

Resource telemetry must be minimized, access-controlled and bounded. Do not
expose process contents, secrets, model prompts or user data merely to improve
resource prediction. Record only the measurements and audit evidence needed
for enforcement, diagnosis and user-visible control.

### 8.4 Compute, I/O, power and latency

CPU and I/O policies must account for fairness, priority inversion, starvation,
interrupt overhead, queueing and tail latency. Deadline-sensitive or
safety-critical workloads require explicit scheduling contracts; general
throughput optimization must not violate their deadlines. Storage and network
limits must include bounded queues, back-pressure, retry limits and recovery
behavior. Power and thermal adaptation must not silently violate workload
correctness or device safety constraints.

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

Resource class and platform capability are separate dimensions. The hardware
matrix must record architecture/ABI, MMU and page-size features, CPU topology,
NUMA where applicable, IOMMU/DMA constraints, accelerator availability and
memory, storage/network capabilities, firmware/boot path, power/thermal
constraints and the tested device configuration. Two devices with equal RAM
are not interchangeable if their execution or isolation capabilities differ.
Discovered hardware data must be validated before it influences privileged
decisions. Unsupported or unknown capabilities use a safe fallback.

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
   introduced;
8. an explicit budget contract, pressure response, fairness rule and recovery
   path for any subsystem that enforces runtime limits;
9. evidence that adaptive decisions are stable under noisy/stale telemetry and
   cannot bypass deterministic authorization or Kernel invariants;
10. evidence that telemetry collection is bounded, privacy-aware and does not
    become a new unbounded resource consumer.

The CI roadmap should grow from reporting to enforcement in stages:

- establish a trustworthy ELF/section/BSS/workspace and runtime baseline;
- add constrained-RAM QEMU profiles and explicit OOM/fallback cases;
- track static and dynamic memory, allocator metadata and Stack high-water;
- introduce hierarchical budget contracts, admission control, pressure
  transitions, fairness and recovery tests as runtime enforcement exists;
- add repeatable CPU, boot-time, I/O, network, power and service working-set
  benchmarks as those subsystems become runnable;
- add model/Agent residency, concurrency, context and placement budget tests
  before enabling local Intelligence workloads;
- validate each resource profile against a separately recorded platform
  capability matrix.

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

R-01 is now an active measurement workstream. R-01A ELF/load-image inventory
was accepted by exact-commit CI #234, and R-01B static-workspace inventory by
CI #235. R-01C physical-memory accounting is being added as a host-side
collector over existing normal-QEMU diagnostics; its exact-commit CI acceptance
is still pending. None of these reports alone establishes total runtime RAM,
peak allocator occupancy or a minimum-RAM support target.

R-01 must then extend the baseline without changing allocator capacities,
Stack sizes, paging policy or security checks. R-02 validates constrained-memory
boot and failure behavior; only after those results may metadata or paging
changes be considered. Runtime budget enforcement, fairness and AI-assisted
adaptation must be introduced only alongside their owning service/runtime
boundaries. Subsequent optimizations must be small, measured, reviewable and
independently reversible.


## 12. R-01 measurement progress

### R-01A — ELF/load-image inventory (accepted by CI #234)

The exact-commit CI #234 baseline (`00279fc9d85cd194a615dd07106138a75169aa60`)
records the ELF identity, PT_LOAD ranges, allocated sections, linker map,
toolchain and complete raw `nm` output. CI #243 revalidated the inventory after
the Buddy slot compaction. The current run measured:

- ELF file: 548,736 bytes; this is an on-disk metric, not runtime RAM.
- PT_LOAD memory union: 1,998,431 bytes (1.906 MiB).
- Allocated `.bss`: 1,544,192 bytes (1.473 MiB).
- Dedicated `.bootstrap_stack`: 65,536 bytes (64 KiB).
- Allocated NOBITS: 1,609,728 bytes (1.535 MiB).
- QEMU guest memory: 256 MiB; this is test configuration, not a minimum-RAM
  support claim.

The full machine-readable and human-readable baseline is published as the
`zyros-resource-footprint-baseline` CI artifact.

### R-01B — Static workspace inventory (accepted by CI #235)

Exact-commit CI #235 (`47a99f74d80e5cbf7d418b902d67923e8789158e`)
accepted the curated 23-object registry and CI symbol-accounting check.
CI #243 revalidated it after R-01D3: the 23 objects now total 1,556,136
symbol bytes. The Buddy free-block storage is 65,536 slots × 16 bytes = 1 MiB.
The two one-shot Buddy page-table experiment objects still account for 136 KiB
in the #243 default ELF; R-01D4 moves them to explicit validation builds.

The registry matches the complete `nm` output, checks capacity × element size,
symbol uniqueness, alignment and non-overlapping ranges, and rejects an
unregistered static BSS/data symbol at or above 4 KiB. These figures describe
linked static capacity, not live occupancy. No Kernel runtime behavior or
workspace capacity changed.

See [RESOURCE_WORKSPACE_INVENTORY.md](RESOURCE_WORKSPACE_INVENTORY.md).

### R-01C — Physical-memory accounting (accepted by CI #236)

See [RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md](RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md)
for the numeric CI #235 reference snapshot, CI #236 acceptance and accounting
rules.

`scripts/physical_memory_accounting.py` reads existing normal-QEMU serial
diagnostics, the ELF footprint JSON and the static workspace registry. It
reconciles normalized memory-map ranges, reservation-record counts, aligned
PMM frame totals, bootloader reclaim, active page-table ownership, HHDM
coverage, Buddy metadata element sizes, late PMM quiescence and committed
Buddy-zone totals. It also compares available runtime counts and preflight
requirements with registered workspace capacities.

The collector is host-side: it adds no Kernel allocation, serial logging,
runtime counter or ownership transition. It emits JSON and Markdown into the
existing `zyros-resource-footprint-baseline` artifact and the CI job summary.
The report keeps map-address bytes, reservation claim sums, PMM frames, HHDM
coverage and static ELF/workspace sizes separate. In particular, reservation
claim bytes may overlap, `RESERVED` map bytes may include MMIO, and HHDM
coverage is not consumed RAM.

The exact source commit `297a3e3f889b83a161424bd1faffdfccacef230e` passed
GitHub Actions run `48767814294` / CI #236 in 1m 40s. CI #243 revalidated the
collector with 64,898 allocatable PMM frames and free-block slots. Run
`49119570605` revalidated the production normal profile with 64,952 allocatable
PMM frames, 58 Buddy zones and 64,952 source-derived free-block slots. The
65,536-slot capacity leaves 584 slots (99.11% utilization). The collector does
not change allocator capacities, page-table behavior, Stack sizes,
reclamation, security checks or production boot behavior.

### R-01D1 — Cross-profile Bootstrap Stack high-water report (accepted by CI #237)

See [RESOURCE_STACK_HIGH_WATER.md](RESOURCE_STACK_HIGH_WATER.md). The host-side
collector reuses the existing Stack telemetry validator and aggregates all
nine QEMU profiles. Run `49119570605` reports a 15.87 KiB maximum observed
watermark and 47.88 KiB minimum headroom across 598 phase observations, with
complete per-phase records and exact build provenance. Missing or inconsistent
profiles fail closed.

R-01D1 is read-only and does not change Stack size, allocator policy or
ownership. R-01D5 separately adds QEMU-only PMM/Buddy peak-concurrent telemetry;
static workspace occupancy and steady-state workload memory remain distinct
measurement gaps.

### Measurement boundary

R-01A, R-01B, R-01C, R-01D1, R-01D2A, R-01D3 and R-01D4 are accepted
measurement baselines. R-01D5 ([ADR-041](decisions/ADR-041-runtime-allocator-high-water-telemetry.md))
is also accepted and was revalidated by exact-commit Run `49119570605`. The
nine-profile telemetry reports operation/event balance, rollback lifetime,
per-zone and aggregate peaks, and production feature isolation. None of these
reports establishes minimum-RAM support or steady-state workload memory. Do
not reduce any capacity, reclaim any workspace, resize any stack or change
allocator behavior until worst-case occupancy, memory-map diversity, failure
fallback and ownership lifetimes are measured and tested.


### R-01D3 — Compact Buddy free-block metadata (accepted by CI #243; [ADR-039](decisions/ADR-039-compact-buddy-free-block-slots.md))

CI #242 (`eb7ec8ed4101945cfc195fbbf256cf6baf51a504`) reported 64,769
source-derived Buddy free-block slots, a 65,536-slot static capacity and a
24-byte `BuddyFreeBlockSlot`. CI #243 (`2e46d1aff65e8a6ae9b89e308859f51499923207`)
accepted the 16-byte explicit-occupancy representation; CI #245 revalidated it
with the smaller default production image.

| Measurement | CI #242 baseline | CI #243 accepted |
|---|---:|---:|
| Slot bytes | 24 | 16 |
| Static slot array | 1,572,864 B | 1,048,576 B |
| Static array saving | — | 524,288 B (512 KiB) |
| Current source-derived slots | 64,769 | 64,898 |
| Current slot capacity | 65,536 | 65,536 |
| Remaining slots | 767 | 638 |
| Current utilization | 98.83% | 99.03% |
| Buddy metadata requirement | 1,564,800 B | 1,048,720 B |

The slot count increased between runs because the smaller Kernel Image made
additional physical frames available to PMM. CI #245 normal profile now
requires 64,952 slots, leaving 584 (99.11%); the eight specialized validation
profiles retain their earlier per-profile requirements. These are
source-derived capacity requirements, not live occupancy or temporal peaks.
The accepted representation preserves every `u8` order value, split/merge
behavior, metadata validation, ownership and the deterministic PMM fallback.
It does not reduce capacity or establish support for larger or different memory
maps.

### R-01D4 — Isolate Buddy page-table validation storage (accepted; [ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md))

R-01D4 was accepted by exact-commit CI #245. The `qemu-buddy-page-table-test`
feature gates the experiment module and orchestrator call; all eight specialized
QEMU test features depend on it. The default production build excludes the
128 KiB test backing pool and 8 KiB alias inventory, while specialized QEMU
profiles continue to run the complete experiment and HHDM NX rollback
validation where applicable.

Run `49119570605` published separate production and validation ELF/workspace
inventories. The default production ELF is 446,720 bytes with 1,421,312
allocated NOBITS bytes; the validation ELF is 563,720 bytes with 1,609,728
allocated NOBITS bytes. Their PT_LOAD memory unions are 1,805,775 and
2,062,991 bytes respectively. The 136 KiB named workspace removal and
184 KiB NOBITS delta are separate measurements, not additive savings.

### R-01D5 — Runtime PMM/Buddy high-water telemetry (accepted; [ADR-041](decisions/ADR-041-runtime-allocator-high-water-telemetry.md))

R-01D5 was accepted by exact-commit CI Run `49028232128` and revalidated by
Run `49119570605`. It adds QEMU-only operation-boundary counters for current
and peak PMM live tokens, PMM reuse workspace occupancy, per-zone Buddy
allocated frames/blocks and occupied free-block metadata slots. Multi-zone
aggregate peaks are tracked directly at manager operations rather than by
summing per-zone maxima. PMM observations persist across reversible allocator
reconstruction through the physical-domain owner.

The default production build compiles out telemetry fields and reporters. The
normal QEMU profile uses a separate telemetry-enabled ISO without the Buddy
page-table experiment; the eight specialized profiles retain telemetry and
their existing experiments. The nine-profile report records PMM peak allocated
frames of 517, Buddy peak allocated frames of 15 across 5 blocks, and peak
occupied Buddy free-block slots of 58. CR3 rollback retains 512 frames at its
final snapshot; this is not an additional peak. No allocator capacity or
ownership policy change is authorized by this measurement.
