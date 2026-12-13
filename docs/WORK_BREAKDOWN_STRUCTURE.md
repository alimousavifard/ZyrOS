# ZyrOS Work Breakdown Structure

**Baseline:** 2026-12-13
**Governing policy:** [ENGINEERING_STANDARDS.md](ENGINEERING_STANDARDS.md)
**Reference:** ISO 21511:2026

This is the product-oriented WBS dictionary. It decomposes the defined ZyrOS
scope into uniquely identified deliverables. It is progressively elaborated:
near-term work is detailed enough to implement and verify; later work remains at
a higher level until its dependencies and design are understood.

## 1. Level-1 workstreams

| WBS | Workstream | Primary output |
|---|---|---|
| `ZYR.01` | Product, requirements and architecture | Product scope, architecture descriptions, ADRs and contracts |
| `ZYR.02` | Native Kernel, boot and hardware | Bootable x86-64 Kernel and hardware mechanisms |
| `ZYR.03` | Memory and resource management | Physical/virtual memory, allocators and resource services |
| `ZYR.04` | Native system platform and services | System API, identity, storage, filesystem and networking services |
| `ZYR.05` | Intelligence Core | Model-independent planning, memory, agents and controlled execution |
| `ZYR.06` | Device Fabric and Managed Nodes | Device identity, enrollment, inventory, transport and management |
| `ZYR.07` | Experience, shell and applications | User interaction, shell, desktop, voice and apps |
| `ZYR.08` | Quality, security, verification and release | Test strategy, security assurance, CI, packaging and release gates |
| `ZYR.09` | Resource efficiency, performance and observability | Resource baselines, budgets, telemetry and measured optimization |

## 2. Kernel and hardware decomposition — `ZYR.02`

| WBS | Element | Current state / dependency |
|---|---|---|
| `ZYR.02.01` | Boot and firmware discovery | Early boot and ACPI discovery foundations accepted |
| `ZYR.02.01.01` | ACPI discovery and immutable firmware snapshots | B2.0A, B2.0B.1 and B2.0B.2 accepted; PAT/MMIO is next |
| `ZYR.02.01.01.001` | RSDP capture and validation | Accepted; legacy alias B2.0A |
| `ZYR.02.01.01.002` | RSDT/XSDT root-table catalog | Accepted; legacy alias B2.0B.1 |
| `ZYR.02.01.01.003` | MADT/FADT bounded snapshots | Accepted by exact-commit CI Run `49159012712`; legacy alias B2.0B.2 |
| `ZYR.02.01.01.004` | PAT discovery and UC MMIO mapping | Planned; requires safe cache-attribute and alias contracts |
| `ZYR.02.01.02` | Interrupt and timer architecture | Planned; requires MADT/FADT and PAT/MMIO |
| `ZYR.02.01.02.001` | xAPIC/IOAPIC, IRQ vectoring and dispatch | Planned; legacy alias B2.1 |
| `ZYR.02.01.02.002` | Hardware timer calibration and one-shot timer | Planned; legacy alias B2.2 |
| `ZYR.02.01.02.003` | Timer/IRQ QEMU proof and route enablement | Planned; legacy aliases B2.3/B2.4 |
| `ZYR.02.02` | CPU execution and concurrency | Boot-time BSP only; SMP/threading/scheduling remain future work |
| `ZYR.02.03` | Process, address-space and syscall architecture | Experimental address-space mechanisms; production user-mode isolation not accepted |

## 3. Memory and resource management — `ZYR.03`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.03.01` | Physical memory discovery and PMM | Early implementation and CI contracts accepted |
| `ZYR.03.02` | Buddy allocator and metadata lifecycle | Bounded implementation with capacity fallback |
| `ZYR.03.03` | Virtual memory and address-space lifecycle | Construction and test paths exist; production CR3 remains NO-GO |
| `ZYR.03.04` | Runtime memory service and Kernel Heap | Planned after ACPI/IRQ baseline |
| `ZYR.03.05` | Resource budgets, pressure and recovery | Policy and measurement foundations; runtime enforcement future work |

## 4. Native system platform — `ZYR.04`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.04.01` | Versioned System API | Contract design required |
| `ZYR.04.02` | Identity and local authorization | Hosted contracts and architecture; native runtime future work |
| `ZYR.04.03` | Storage and filesystem services | Not implemented |
| `ZYR.04.04` | Networking and service lifecycle | Not implemented |
| `ZYR.04.05` | Update, recovery and observability services | Partial diagnostics only; service runtime future work |

## 5. Intelligence Core — `ZYR.05`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.05.01` | Provider/model gateway and routing | Hosted model-router contracts exist |
| `ZYR.05.02` | Memory and context | Planned |
| `ZYR.05.03` | Planner and task decomposition | Planned |
| `ZYR.05.04` | Agent runtime and capability discovery | Planned |
| `ZYR.05.05` | Policy, execution broker, verification and audit | Architecture boundary defined; runtime planned |

## 6. Device Fabric and Managed Nodes — `ZYR.06`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.06.01` | Canonical Node/Device model | Proposed contract |
| `ZYR.06.02` | Identity, enrollment and trust lifecycle | Hosted protocol contracts; production enrollment future work |
| `ZYR.06.03` | Inventory, capability discovery and health | Planned |
| `ZYR.06.04` | Authenticated transport, replay protection and receipts | Contract foundations; production transport future work |
| `ZYR.06.05` | Two-Node management MVP | Planned; may prototype on Linux before native OS services |

## 7. Experience — `ZYR.07`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.07.01` | Shell and command environment | Planned |
| `ZYR.07.02` | Desktop and window system | Planned |
| `ZYR.07.03` | Applications and packaging | Planned |
| `ZYR.07.04` | Voice and multimodal interaction | Product direction only |

## 8. Quality and resource efficiency — `ZYR.08` / `ZYR.09`

`ZYR.08` owns the verification, security and release deliverables. `ZYR.09`
owns distinct resource-measurement and optimization deliverables. Both apply
acceptance attributes to all other workstreams without duplicating their code
or effort.

| WBS | Element | Acceptance focus |
|---|---|---|
| `ZYR.08.01` | Repository, build and CI integrity | Exact commit, reproducible toolchain and artifact provenance |
| `ZYR.08.02` | Security and trust-boundary assurance | Privilege, memory safety, authorization and recovery |
| `ZYR.08.03` | Verification and test infrastructure | Unit/contract, integration, fault injection and QEMU |
| `ZYR.08.04` | Release, packaging and compatibility | Versioning, changelog, SBOM/license evidence and recovery |
| `ZYR.09.01` | Static and runtime resource baselines | ELF, BSS, stack, PMM/Buddy and profile measurements |
| `ZYR.09.02` | Resource budget contracts | Per-device-class budgets and emergency reserves |
| `ZYR.09.03` | Pressure, fairness and recovery | Bounded response, hysteresis and deterministic enforcement |
| `ZYR.09.04` | Performance and power benchmarks | Workload-specific repeatable measurements |

## 9. Active work-package dictionary

### `ZYR.02.01.01.003` — B2.0B.2: MADT/FADT bounded snapshots

**Objective:** capture the x86 platform's interrupt-controller and PM-timer
facts into immutable ZyrOS-owned data, without activating hardware.

| Child ID | Deliverable | Acceptance evidence |
|---|---|---|
| `ZYR.02.01.01.003-WP01` | Common SDT header/range/checksum validation | Header, length, address-overflow, memory-range and checksum tests |
| `ZYR.02.01.01.003-WP02` | MADT parser | Processor, IOAPIC, ISO, NMI, LAPIC override, x2APIC and unknown-entry tests |
| `ZYR.02.01.01.003-WP03` | FADT parser | Legacy/extended PM timer, HW-reduced, length and checksum tests |
| `ZYR.02.01.01.003-WP04` | Immutable bounded BSS snapshots | No firmware pointers, no heap, bounded capacities and measured BSS delta |
| `ZYR.02.01.01.003-WP05` | Boot diagnostics and regression integration | Normal QEMU snapshot evidence and all existing profiles pass |

**Non-goals:** PAT programming, MMIO mapping, APIC/IOAPIC register access,
PIC masking, IRQ enablement, timer reads, scheduling or production CR3 changes.

**Dependencies:** accepted RSDP and root-table catalog (`.001` and `.002`).

**Test identifiers:**

- `ZYR.02.01.01.003-T001` — SDT header and declared-length bounds.
- `ZYR.02.01.01.003-T002` — Child-table ACPI-memory coverage and HHDM overflow.
- `ZYR.02.01.01.003-T003` — MADT checksum and fixed-header validation.
- `ZYR.02.01.01.003-T004` — MADT supported records, unknown records and capacities.
- `ZYR.02.01.01.003-T005` — MADT malformed lengths, reserved fields and interrupt flags.
- `ZYR.02.01.01.003-T006` — FADT legacy and extended PM timer descriptions.
- `ZYR.02.01.01.003-T007` — FADT HW-reduced and truncated-field behavior.
- `ZYR.02.01.01.003-T008` — Snapshot lifetime, BSS inventory and no-firmware-pointer contract.
- `ZYR.02.01.01.003-T009` — QEMU normal boot diagnostics and regression suite.

**Definition of Done:** exact-commit CI passes; all nine existing QEMU profiles
pass; new synthetic parser contracts pass; no APIC/IRQ/MMIO side effect exists;
BSS and Stack deltas are reported; production CR3 remains NO-GO.
