# ZyrOS architecture

## 1. Product boundary and document authority

The product definition, pillars, deployment scope and product non-goals are maintained in [PRODUCT_VISION.md](PRODUCT_VISION.md). This document is the technical source of truth for subsystem boundaries and dependency rules.

The kernel is not an AI runtime. It must boot and provide fundamental local system operation without an AI model, network, cloud service, RHELMA, or external control plane.

ZyrOS does not adopt UNIX or POSIX as a required architectural foundation.

## 2. Non-negotiable principles

1. Keep the kernel small, deterministic and independently bootable.
2. Keep hardware mechanisms and privileged operations inside the kernel.
3. Keep policy, planning, model selection and agent orchestration outside the kernel.
4. Separate probabilistic AI decisions from deterministic authorization and enforcement.
5. Make model providers replaceable: local, remote and hybrid.
6. Keep a useful baseline available offline.
7. Preserve user control over data, permissions, actions and execution.
8. Require explicit capabilities, policy checks, audit and recovery for side effects.
9. Treat every device as an independently secured Node.
10. Do not claim a capability until its implementation and tests exist.
11. Optimize resource use across every plane using measured, adaptive budgets;
    never trade away security, correctness or required recovery behavior.

### 2.1 Resource efficiency is cross-cutting

Resource efficiency applies to the Kernel, memory core, system platform,
services, workloads, Intelligence Core, Device Fabric and build pipeline. It
covers RAM, CPU, storage I/O, network, power/thermal behavior and latency as
relevant to each workload. The objective is the best measured balance for a
declared device class, not minimum RAM at any cost. Components should use
bounded, observable and reclaimable resources, activate optional capabilities
on demand, and adapt to explicit budgets. Measurement requirements, security
guardrails and the staged resource roadmap are defined in
[RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md) and [ADR-038](decisions/ADR-038-resource-efficiency-and-adaptive-budgets.md).

Resource optimization must preserve deterministic Kernel behavior, ownership,
zero-before-exposure, W^X, isolation, checked arithmetic, TLB correctness,
rollback, authorization and audit. No minimum-RAM or hardware-support claim is
valid until a measured support matrix proves it.

System-significant subsystems and workloads must declare hierarchical Resource
Budget Contracts: owner, scope, device class, resource dimensions, minimum safe
working set, target, enforced maximum, emergency reserve, enforcement,
pressure response, recovery and measurement source. Admission control must
account for Kernel/device reservations and aggregate child budgets. Services
and Agents cannot evade parent quotas by spawning or delegating work.

Resource pressure, fairness and recovery are deterministic platform policies.
The Intelligence Core may propose bounded changes such as reducing concurrency
or selecting an eligible model, but a local policy manager must validate each
proposal and the Kernel independently enforces privileged limits. AI, remote
telemetry and network connectivity are never required for critical resource
decisions. Adaptive controls must use validated telemetry, hysteresis and
rate limits, and must fall back safely when observations are stale or absent.

## 3. System planes

### 3.1 Experience plane

The user-facing environment: shell, desktop, voice, visual interaction, notifications, application discovery and cross-device continuity.

**Foundational interaction principle:** ZyrOS must feel calm and immediately approachable before it feels intelligent. A user should be able to enter and begin using the system without first learning commands, application layouts or how to prompt an Agent. The default experience must not demand attention or force conversational interaction.

The Experience plane should make assistance available in context and at the user's pace. It may progressively adapt to demonstrated needs, but adaptation must preserve user choice, explain meaningful changes and never turn inferred preferences into authority. Direct interaction and user control remain valid; the Agent is an assistant, not a gatekeeper.

This principle is not a requirement for a particular login screen, desktop design, visual style or interaction widget. Those are replaceable product choices. It is an enduring constraint on the behavior of every Experience surface.

The Experience plane must also remain usable for essential local tasks when the Intelligence plane, model providers or network are unavailable. It consumes versioned system and fabric APIs and never bypasses their authorization boundaries.

**Current state:** product direction only. No production desktop or native application environment exists.

### 3.2 Intelligence plane

The model-independent Intelligence Core coordinates:

- model/provider routing;
- memory and context;
- planning and task decomposition;
- specialized Agents;
- capability discovery;
- policy evaluation;
- tool and operation brokering;
- verification, audit and recovery.

Models may propose plans and actions. They do not directly acquire kernel authority. All system operations must pass through a deterministic local authorization and execution boundary.

**Current state:** hosted contracts exist for capabilities, device protocol, intelligence profiles and model routing. A complete runtime, persistent memory, planner, Agent executor and execution broker remain future work.

### 3.3 System platform plane

The user-space system foundation:

- versioned System API;
- service and process management;
- identity and local authorization;
- storage and filesystem services;
- networking;
- observability and diagnostics;
- update, recovery and configuration services.

**Current state:** architecture and selected contracts; no complete service platform.

### 3.4 Workload platform plane

Application and workload execution, isolation, packaging, resource limits, lifecycle, and future workload sandboxes.

**Current state:** not implemented as a production runtime.

### 3.5 Kernel and hardware plane

The kernel owns boot, CPU state, physical and virtual memory, address spaces, interrupts, scheduling, process isolation, device access and privileged system calls.

The current implementation is an experimental x86-64 Rust `no_std` kernel using Limine as its boot adapter. The current validated foundations and limitations are listed in [STATUS.md](STATUS.md).

## 4. Device Fabric

The canonical proposed meanings and relationships of Node, Device, execution mode, deployment environment, inventory, capability and state are defined in [DEVICE_MODEL.md](DEVICE_MODEL.md). Since D-01 (ADR-119) the model also exists as the allocation-free `zyros-device-model` crate, and the kernel builds the native-node inventory from live devices/services for the operator `device` command; AGT-01 (ADR-120) makes policy/task/audit live for one bounded native agent job (observe/diagnose/policy-gated restart/audit, operator `agent`); no Fabric transport exists yet.

Device Fabric is the authenticated cross-Node coordination layer. Its intended responsibilities include:

- Node identity and trust enrollment;
- device discovery and capability exchange;
- signed, versioned messages;
- data classification and placement policy;
- replay protection;
- bounded work assignment;
- signed work receipts;
- policy enforcement on both source and destination Nodes.

A remote request is never sufficient authority to perform a local operation. The target ZyrOS Node must independently authenticate the requester, resolve the capability, apply local policy, obtain user confirmation when required, execute through an approved broker, and audit the result.

**Current state:** protocol and profile contracts exist. Discovery, transport, persistent replay protection and distributed execution are not production implementations.

## 5. Security and authority model

The architecture separates five concerns:

1. **Identity:** who or what is requesting the operation?
2. **Capability:** what operation is exposed by a service?
3. **Policy:** is this principal allowed to request this operation on this Node with this data classification?
4. **Execution:** which trusted component performs the operation?
5. **Verification and audit:** what happened, what changed, and can the result be verified or recovered?

An Agent or model may request an operation but cannot grant itself permission. A signed message proves possession of a trusted key; it does not override local authorization.

See [SECURITY_MODEL.md](SECURITY_MODEL.md) for current security boundaries and non-claims.

## 6. RHELMA relationship and ownership boundary

RHELMA and ZyrOS are complementary, independently useful products with shared contracts. They are not one monolithic product, and RHELMA is not a Kernel dependency.

| Capability | Primary owner |
|---|---|
| Kernel, memory, scheduling, process isolation and drivers | ZyrOS |
| Local System API and local authorization | ZyrOS |
| Local system Agent and execution broker | ZyrOS |
| Device Fabric and device-level identity | ZyrOS |
| Global human/workspace identity | RHELMA |
| Workstation, Realm and community services | RHELMA |
| RHELMA Agent services and RHELMA-specific governance | RHELMA |
| RHELMA Node Registry and federation | RHELMA |
| RHELMA Useful Work and value/economy services | RHELMA |

RHELMA may run as optional user-space software on ZyrOS and may continue to run on other supported hosts.

### 6.1 Hosted contracts adapted from RHELMA

The following owner-authorized, adapted contracts live in the separate `platform/` Cargo workspace:

| ZyrOS crate | Source design area | Responsibility |
|---|---|---|
| `zyros-capabilities` | `rhelma-capabilities` | Capability manifests, action schemas and registry resolution |
| `zyros-device-protocol` | `rhelma-node-protocol` | Signed envelopes, trust verification, classification, replay-guard contract and work receipts |
| `zyros-intelligence-profile` | `rhelma-native-intelligence` | Per-Node intelligence profiles and trusted-authority verification |
| `zyros-model-router` | RHELMA AI orchestrator router | Placement-aware provider selection and adaptive scoring |

The ZyrOS adaptations narrow product-specific concepts, require external trust anchors, and keep capability resolution separate from authorization and execution.

### 6.2 Components deliberately deferred

The following source components are not treated as completed ZyrOS production features:

- RHELMA work orchestration and persistence;
- in-memory Node Registry pilot paths;
- compatibility/intent-only Agent OS modules;
- patch/build-oriented sandbox runner as a general workload sandbox;
- stub/example TPM or SGX attestation adapters;
- profile managers without durable trusted-authority and rollback storage.

They may be reconsidered only after their persistence, authorization, classification, replay, receipt-binding and recovery requirements are met.

## 7. Workspace boundary

The repository has two independent Cargo workspaces:

- **Root workspace:** freestanding Kernel and `zyros-memory-core`.
- **`platform/` workspace:** hosted/user-space Rust contracts.

No `platform/*` crate may become a Kernel dependency. CI tests these workspaces separately.

## 8. Architecture references

- [Product vision and scope](PRODUCT_VISION.md)
- [Device and Node model](DEVICE_MODEL.md)
- [Current implementation status](STATUS.md)
- [Security model](SECURITY_MODEL.md)
- [Roadmap](ROADMAP.md)
- [RHELMA source provenance and license scope](LICENSING.md)
- [Architecture decisions](decisions/README.md)


## 9. Kernel source organization and boot ownership

The kernel source is organized around ownership and hardware boundaries rather
than file size alone:

| Module | Responsibility |
|---|---|
| `arch::x86_64::entry` | Limine entry trampoline, stack switch, linker-owned bootstrap stack |
| `arch::x86_64::debugcon` | Earliest QEMU debug-port output, independent of COM1 |
| `boot::limine` | Limine request markers, protocol ABI and base-revision validation |
| `boot::workspaces` | Fixed-capacity BSS metadata and the single-owner `BootWorkspaces` bundle |
| `boot::cpu_init` | Read-only CPUID capture, descriptor-table installation and IST1 bootstrap |
| `boot::capture` | Pointer-free boot snapshot, ACPI root snapshot and boot contract checks |
| `boot::reservations` | Translation of live virtual objects into physical reservation claims |
| `boot::buddy_handoff` | Reversible all-zone Buddy preparation and complete-set validation |
| `boot::activation` | Candidate page-table identity and HHDM permission checks |
| `boot::diagnostics` | Boot-map and fail-closed stack diagnostics |
| `boot::orchestrator` | Single-BSP boot lifecycle and fail-closed phase ordering |
| `boot::orchestrator::frame_smoke_test` | Real-PMM allocation/reuse, frame-token accounting, zero-fill and HHDM smoke tests |

The boot-workspace bundle is acquired once by the bootstrap processor. It is
non-Copy and exposes disjoint mutable slices for reservation, PMM rollback,
page-table inventory, Buddy preparation and critical mapping metadata. The
backing arrays remain in linker-defined writable image sections and must be
covered by image reservation and supervisor RW/NX audits before allocator
activation.

The crate root (`src/main.rs`) now owns only the stable
`zyros_kernel_main` assembly ABI wrapper, module registration and panic
handler. It delegates the boot lifecycle to `boot::orchestrator::run()`.

The orchestrator remains a large function, but the real-PMM frame smoke-test
phase has been extracted into `boot::orchestrator::frame_smoke_test`. Its typed
boundary borrows the active allocator and HHDM view and returns the three live
physical-frame tokens with their original domain lifetime. The caller retains
those tokens for later detached page-table tests and releases them only after
their final consumers complete.

Subsequent decomposition must use typed phase-state structures and explicit
ownership transitions. Do not split code mechanically if doing so obscures
allocator lifetimes, frame ownership, interrupt state, CR3 rollback, or failure
cleanup. Every phase extraction must preserve the five QEMU acceptance
profiles and fail-closed diagnostics. Stack-watermark improvement is not
claimed until the exact candidate is measured by QEMU.
