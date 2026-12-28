# ZyrOS Work Breakdown Structure

**Baseline:** 2026-12-15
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
| `ZYR.02.01` | Boot, platform discovery and hardware mapping | Early boot and ACPI snapshots accepted; PAT/MMIO candidate in progress |
| `ZYR.02.01.01` | Platform discovery and memory-attribute foundations | ACPI snapshots accepted; PAT/MMIO candidate in progress |
| `ZYR.02.01.01.001` | RSDP capture and validation | Accepted; legacy alias B2.0A |
| `ZYR.02.01.01.002` | RSDT/XSDT root-table catalog | Accepted; legacy alias B2.0B.1 |
| `ZYR.02.01.01.003` | MADT/FADT bounded snapshots | Accepted by exact-commit CI Run `49159012712`; legacy alias B2.0B.2 |
| `ZYR.02.01.01.004` | PAT discovery and UC MMIO mapping | Accepted by exact-commit CI Run `49213185875` |
| `ZYR.02.01.02` | Interrupt and timer architecture | Planned; requires MADT/FADT and PAT/MMIO |
| `ZYR.02.01.02.001` | APIC resources, xAPIC/IOAPIC, IRQ vectoring and dispatch | In progress — WP01–WP04 and WP05 Gate A accepted in their QEMU scopes through Run 358. Run 359 confirmed replay. B.1 accepted in Run 360. B.2–B.3 accepted in Run 361. B.4 accepted in Run 362. WP06-01 accepted in Run 363. WP06-02 accepted in Run 364. WP06-03 accepted in Run 365. WP06-04 accepted in Run 366. WP06-05 and WP06-06 accepted on the host in Run 367. WP06-07 masked LAPIC restoration accepted in Run 368. WP06-08 masked countdown and host tick budget accepted in Run 369. WP06-09 PM clock accepted in Run 370. WP06-10 masked calibration accepted in Run 371. WP06-11 masked one-shot prediction and expiry accepted in CI run 51276198068 (PR #5, squash-merged to main as 95c4b27). WP06-12 delivery preparation accepted in CI run 51282631768 (PR #6, squash-merged to main as a3fe51f). WP06-13 live delivery accepted in CI run 51356611838 (PR #7, squash-merged to main as b18adc7); WP06 closed |
| `ZYR.02.01.02.002` | Hardware timer calibration and one-shot timer | Calibration/one-shot substance accepted via WP06-10…13; TM-01 periodic mode accepted in CI run 51390568106 (PR #10, merged dab0fcc, ADR-075, 26th profile), discharging the periodic-mode note (legacy alias B2.2) |
| `ZYR.02.01.02.003` | Timer/IRQ QEMU proof and route enablement | QEMU proof accepted via WP06-10…13; route enablement (IOAPIC device routing, production-boot interrupts) remains future (legacy aliases B2.3/B2.4) |
| `ZYR.02.02` | CPU execution and concurrency | KT-01 cooperative kernel threads accepted in CI run 51377921106 (PR #9, merged 79485b7, ADR-074), first package under this row; KS-01a preemptive scheduling mechanism accepted in CI run 51408585145 (PR #11, merged 10dafd2, ADR-076, 27th profile); KS-01b scheduler policy accepted in CI run 51415155561 (PR #12, merged 87be57d, ADR-077, 28th profile); SMP remains future work |
| `ZYR.02.03` | Process, address-space and syscall architecture | UM-01 ring-3 entry/exit accepted in CI run 51467032414 (PR #15, merged 7b29480, ADR-080, 31st profile); UM-02a processes and syscall ABI v0 accepted in CI run 51517096910 (PR #16, merged d3d14e9, ADR-081, 32nd profile); UM-02b timer preemption and sleep accepted in CI run 51523387283 (PR #17, merged 1b533ac, ADR-082, 33rd profile); GATE-02a live production tick and scheduler accepted in CI run 51652696895 (PR #19, merged c76f036, ADR-084); GATE-02b embedded init process accepted in CI Run #407 (51658720873, PR #20, merged 80df462, ADR-085); NV-01a unified kernel+user dispatcher accepted in CI Run #412 (51743834001, PR #21, merged 6914536, ADR-086, 34th profile); NV-01b production flip accepted in CI Run #429 (51761846321, PR #23, merged 5677a34); NV-02 spawn/wait/reap accepted in CI Run #438 (PR #25, merged b5310da, ADR-087, ABI v0.2); NV-03 IPC + console service accepted in CI Run #442 (PR #26, merged 46297a7, ADR-088, ABI v0.3); NV-04 ELF loader accepted (PR #27, merged 8107443, ADR-089); NV-05 service supervision accepted in CI Run #446 (PR #28, merged 72033aa, ADR-090); NV-06 operator commands/shutdown accepted (PR #29, merged 9bc3353, ADR-091, ABI v0.5); NV-07 persistent storage accepted (PR #30, merged f761b0c, ADR-092, ABI v0.6, Buddy delta 100); NV-08 node identity/health/demo gate accepted Run #455 (PR #31, merged 8f0c208, ADR-093, ABI v0.7, version 0.1.0) |

## 3. Memory and resource management — `ZYR.03`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.03.01` | Physical memory discovery and PMM | Early implementation and CI contracts accepted |
| `ZYR.03.02` | Buddy allocator and metadata lifecycle | Bounded implementation with capacity fallback |
| `ZYR.03.03` | Virtual memory and address-space lifecycle | Construction and test paths exist; CR3-01 sustained candidate-root operation accepted in CI run 51450276350 (PR #13, merged e6b4245, ADR-078, 29th profile); CR3-02 scheduler under candidate root accepted in CI run 51457931590 (PR #14, merged cec4166, ADR-079, 30th profile); GATE-01 production CR3 activation accepted in CI run 51638438635 (PR #18, merged efa5f47, ADR-083, normal-boot rollback probe every boot, Go mask 0, commit with IF=0, retained live table frames used=9 of capacity 512, no post-commit rollback); GATE-02a live production tick and scheduler accepted in CI run 51652696895 (PR #19, merged c76f036, ADR-084); GATE-02b embedded init accepted in CI Run #407 (51658720873, PR #20, merged 80df462, ADR-085, cloned init root, permanent descriptors/rsp0/syscall gate, Buddy delta 95); NV-01a unified dispatcher accepted in CI Run #412 (51743834001, PR #21, merged 6914536, ADR-086, one queue 2 workers + 2 cloned-root users + boot idle, 34th profile); NV-01b production flip accepted in CI Run #429 (51761846321, PR #23, merged 5677a34, 4 workers + init pid 1 concurrent, Buddy delta 95); NV-02 spawn/wait/reap accepted in CI Run #438 (PR #25, merged b5310da, ADR-087, child frames 10, exact Buddy reclaim); NV-03 IPC + console accepted in CI Run #442 (PR #26, merged 46297a7, ADR-088); NV-04 ELF loader accepted (PR #27, merged 8107443, ADR-089); NV-05 service supervision accepted in CI Run #446 (PR #28, merged 72033aa, ADR-090); NV-06 operator commands/shutdown accepted (PR #29, merged 9bc3353, ADR-091, ABI v0.5); NV-07 persistent storage accepted (PR #30, merged f761b0c, ADR-092, ABI v0.6, Buddy delta 100); NV-08 node identity/health/demo gate accepted Run #455 (PR #31, merged 8f0c208, ADR-093, ABI v0.7, version 0.1.0) |
| `ZYR.03.04` | Runtime memory service and Kernel Heap | KH-01 bounded heap core accepted in CI run 51364507606 (PR #8, merged c8a9c5a, ADR-073); KH-02 IRQ-save lock discipline accepted in CI run 51415155561 (PR #12, merged 87be57d, ADR-077, 28th profile); GlobalAlloc remains deferred |
| `ZYR.03.05` | Resource budgets, pressure and recovery | Policy and measurement foundations; runtime enforcement future work |

## 4. Native system platform — `ZYR.04`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.04.01` | Versioned System API | Contract design required |
| `ZYR.04.02` | Identity and local authorization | Hosted contracts and architecture; native runtime future work |
| `ZYR.04.03` | Storage and filesystem services | Implemented (bounded): NV-07 persistent note store accepted (ADR-092, PR #30, merged `f761b0c`); FS-01 named objects accepted (ADR-118, merged `c8884ab`, up to 8 objects, 0..=192 bytes, crash-safe whole-state append); no directories/general filesystem yet |
| `ZYR.04.04` | Networking and service lifecycle | In progress: NW-01 net protocol model accepted (ADR-094, PR #32, Run #457, merged `488d217`); NW-02 virtio-net device + grant-gated frame pipe accepted (ADR-095, PR #33, Run #459, merged `349136f`); NW-03 supervised ring-3 net service + ping accepted (ADR-096, PR #35, CI green, merged `25101b2`, ARP/ICMP 4/4, kill/restart, absent-NIC demo still passes, 34 profiles, version 0.1.0); NW-04 UDP echo + Node v0.1 demo gate accepted (ADR-097, PR #36, CI green, merged `2a8cd1f`, byte-exact UDP echo via loopback hostfwd peer, malformed drops=4, kill/restart recovery, ABI v0.10 versioned net_status, 34 profiles, version 0.2.0); AD-05+06 persistent runtime + production isolation accepted (ADR-098, PR #37, merged `a09df2d`, operational serial/diagnostic geometry workers=0 tick_cap=0 progress watchdog, validation demo unchanged, operational Buddy delta 84/100); no TCP/DHCP/DNS/IPv6/sockets |
| `ZYR.04.05` | Update, recovery and observability services | Partial diagnostics only; service runtime future work |

## 5. Intelligence Core — `ZYR.05`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.05.01` | Provider/model gateway and routing | Hosted model-router contracts exist |
| `ZYR.05.02` | Memory and context | Planned |
| `ZYR.05.03` | Planner and task decomposition | Planned |
| `ZYR.05.04` | Agent runtime and capability discovery | First bounded agent implemented locally (AGT-01, ADR-120, on `9fcaf51`; exact-commit CI pending): operational observe/diagnose/policy-gated restart/audit; planner/model/memory/tool registry still planned |
| `ZYR.05.05` | Policy, execution broker, verification and audit | Local policy gate + audit live for the AGT-01 restart action (ADR-120; epoch/nonce staleness, denial provenance, evidence manifest, bounded audit ring); general execution broker/verification still planned |

## 6. Device Fabric and Managed Nodes — `ZYR.06`

| WBS | Element | Current state |
|---|---|---|
| `ZYR.06.01` | Canonical Node/Device model | Implemented: `zyros-device-model` crate + native inventory accepted (D-01, ADR-119, merged `ee9d121`, released 0.3.0); wire format/Fabric still future |
| `ZYR.06.02` | Identity, enrollment and trust lifecycle | Hosted protocol contracts; production enrollment future work |
| `ZYR.06.03` | Inventory, capability discovery and health | Native inventory/health implemented (D-01 operator `device`; AGT-01 agent observation, ADR-120 local); managed-node inventory/discovery still planned |
| `ZYR.06.04` | Authenticated transport, replay protection and receipts | FAB-01 protocol accepted (ADR-121, `6eeaa58`) and FAB-02 on the native node (ADR-122 local): netsvc fabric window UDP 7778, HMAC-SHA-256 frames, replay guard, remote observe only; encryption/enrollment future work |
| `ZYR.06.05` | Two-Node management MVP | FAB-02 two-QEMU-node inventory exchange proven (operator windows, TOFU peer, public test key); management actions/enrollment planned |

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

### `ZYR.02.01.01.004` — B2.0C: PAT discovery and detached UC MMIO mapping

**Objective:** discover the active processor PAT layout, reject unsafe cache
aliases, and construct a bounded 4 KiB UC/NX MMIO mapping in a detached page
table without activating CR3 or touching device registers.

| Child ID | Deliverable | Acceptance evidence |
|---|---|---|
| `ZYR.02.01.01.004-WP01` | CPUID PAT capability and read-only IA32_PAT capture | CPUID bit test, feature-gated RDMSR and boot diagnostics |
| `ZYR.02.01.01.004-WP02` | Typed PAT memory types and selector codec | All eight PAT indices round-trip for 4 KiB and large leaves |
| `ZYR.02.01.01.004-WP03` | Complete physical-alias audit and PAT-bound UC token | Reject non-UC, executable, user-accessible, malformed and mismatched aliases |
| `ZYR.02.01.01.004-WP04` | Detached 4 KiB UC MMIO mapping | QEMU map/translate/unmap, selector retention and empty-workspace restoration |

**Non-goals:** PAT writes, MTRR changes, active HHDM mutation, real device
access, APIC/IOAPIC activation, interrupts, timer reads, TLB shootdown, SMP or
Production CR3 activation. The QEMU synthetic audit fixture validates PTE
construction only and is not a production alias-safety proof.

**Dependencies:** accepted platform snapshots (`.001` through `.003`), active
page-table inspection and detached page-table builder.

**Test identifiers:**

- `ZYR.02.01.01.004-T001` — Module registration, no-allocation boundary and dependency direction.
- `ZYR.02.01.01.004-T002` — CPUID.PAT bit 16 feature decoding.
- `ZYR.02.01.01.004-T003` — IA32_PAT read is gated by CPUID and never writes the MSR.
- `ZYR.02.01.01.004-T004` — All architectural PAT encodings and reserved-entry handling.
- `ZYR.02.01.01.004-T005` — Exact UC selection and non-default PAT layouts.
- `ZYR.02.01.01.004-T006` — 4 KiB and large-page PWT/PCD/PAT selector round-trips.
- `ZYR.02.01.01.004-T007` — Active page-table inspector reports the correct PAT selector.
- `ZYR.02.01.01.004-T008` — Detached page-table translation preserves the PAT selector.
- `ZYR.02.01.01.004-T009` — Alias audit accepts exact-UC supervisor NX aliases.
- `ZYR.02.01.01.004-T010` — Alias audit rejects non-UC, executable and user-accessible aliases.
- `ZYR.02.01.01.004-T011` — Audit token binds the physical page and raw PAT snapshot.
- `ZYR.02.01.01.004-T012` — MMIO mapping requires a matching audit token and PAT snapshot.
- `ZYR.02.01.01.004-T013` — 4 KiB PAT bit 7 is not misinterpreted as a large-page PS bit.
- `ZYR.02.01.01.004-T014` — QEMU detached UC map/translate/unmap and workspace restoration.

**Definition of Done:** exact-commit CI passes; all nine QEMU profiles pass;
PAT discovery and detached mapping diagnostics are present; resource and Stack
deltas are reported; the synthetic device address is never dereferenced;
Production CR3 remains NO-GO.

### `ZYR.02.01.02.001` — B2.1: APIC resources, xAPIC/IOAPIC and IRQ dispatch

**Objective:** discover and validate the platform's APIC resources, establish
safe cache/alias and ownership preconditions, then incrementally bring up
xAPIC/IOAPIC and IRQ dispatch without weakening the interrupt-disabled normal
boot contract.

| Child ID | Deliverable | Acceptance evidence |
|---|---|---|
| `ZYR.02.01.02.001-WP01` | Bounded candidate APIC resource registry | Accepted — exact-commit CI Run `49253447815`, commit `c86157c3d39fa257b4497f7309a04935e60fc057` |
| `ZYR.02.01.02.001-WP02` | Complete active-root alias inventory for APIC pages | Accepted — exact-commit CI Run `49262902548`, commit `2c0d2572b37373f5941bac6a5b6c76935d516908` |
| `ZYR.02.01.02.001-WP03` | Read-only APIC-base mode snapshot | Accepted — exact-commit CI Run `49281404088`, commit `e1b0646aa23f17ea579a9b8846f863e4a100e74b` |
| `ZYR.02.01.02.001-WP04` | Detached test-only APIC UC mapping transaction | Accepted — exact-commit CI Run `49309782137`, commit `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`; eight specialized QEMU profiles passed |
| `ZYR.02.01.02.001-WP05` | xAPIC/IOAPIC discovery and safe initialization | Gate A.1/A.2.1/A.2.2.1 and read-only A.2.2.2-01 accepted; Run `49611166261` passed all nine QEMU profiles with four target-plus-guard plans; 02a, 02b and local linked-token checks passed CI through 02c-2c; terminal publication passed Run 353. Run 354 accepted matrix publication and clean unmap. Run 355 accepted controlled resume. Run 356 accepted endpoint cancellation. Run 357 accepted post-install cuts. Run 358 accepted final invalidation on single-BSP q35. B.1 passed Run 360. B.2–B.3 accepted in Run 361. B.4 accepted in Run 362 on single-BSP q35 |
| `ZYR.02.01.02.001-WP06` | IRQ entry and dispatch contract | WP06-01 software INT 0xff, separate frame, register preservation and IRETQ accepted in Run 363. WP06-02 software INT 0x40 and mock EOI accepted in Run 364. WP06-03 read-only ISR check accepted in Run 365. WP06-04 masked timer and IRR accepted in Run 366. WP06-05 and WP06-06 accepted on the host in Run 367. WP06-07 masked LAPIC restoration accepted in Run 368. WP06-08 masked countdown and host tick budget accepted in Run 369. WP06-09 PM clock accepted in Run 370. WP06-10 masked calibration accepted in Run 371. WP06-11 masked one-shot prediction and expiry accepted in CI run 51276198068 (PR #5, squash-merged to main as 95c4b27). WP06-12 delivery preparation accepted in CI run 51282631768 (PR #6, squash-merged to main as a3fe51f). WP06-13 live delivery accepted in CI run 51356611838 (PR #7, squash-merged to main as b18adc7); WP06 closed. TM-01 periodic mode accepted in CI run 51390568106 (PR #10, merged dab0fcc, ADR-075); route enablement (IOAPIC device routing, production-boot interrupts) remains future work |

**WP01 state:** Accepted by exact-commit CI Run `49253447815` on source
commit `c86157c3d39fa257b4497f7309a04935e60fc057`. It creates a descriptive
registry from the validated MADT, BSP CPU snapshot and normalized memory map.
It does not access APIC hardware or grant mapping authority.

**WP02 objective:** collect every active-root alias for each candidate APIC
page after a successful page-table frame inventory, then reconcile every
overlapping alias against one read-only IA32_PAT snapshot. Exact UC,
supervisor-only and NX policy is mandatory. A complete empty alias set is
valid; incomplete inventory is never valid.

**WP02 accepted implementation:** `ApicResourceRegistry::audit_active_aliases`
uses the existing `PageTableInspector::collect_physical_aliases` API and
`PatSnapshot::audit_mmio_page_aliases`. The boot integration uses 32
`PageTableLeafRecord` slots on a bounded non-inlined stack frame, reusing the
same storage sequentially for the Local APIC and IOAPIC pages. No permanent
BSS workspace or heap allocation is added. The returned `ApicAliasAuditSet`
retains the PAT snapshot and page-bound tokens for a later detached mapping
transaction.

**WP02 failure policy:** active-table inventory mismatch, alias-storage
exhaustion, malformed page-table data, missing PAT/UC entry, non-UC alias,
executable alias or user-accessible alias returns no audit set. This keeps
APIC unavailable but does not halt otherwise-valid normal boot.

**Non-goals for WP01/WP02:** IA32_APIC_BASE access, APIC register access,
MMIO mapping, PIC/LINT masking, interrupt enablement, timer access, CR3
changes, SMP startup or production device-driver activation.

**Dependencies:** accepted ACPI platform snapshots (`ZYR.02.01.01.001`
through `.003`), accepted B2.0C PAT/UC mapping foundation, CPU
feature/topology snapshot and normalized boot memory map.

**Test identifiers:**

- `ZYR.02.01.02.001-T001` — APIC CPU capability and enabled BSP identity.
- `ZYR.02.01.02.001-T002` — 4 KiB alignment and CPU physical-address-width bounds.
- `ZYR.02.01.02.001-T003` — memory-map ordering, overflow and resource-class conflicts.
- `ZYR.02.01.02.001-T004` — duplicate IOAPIC IDs, GSI bases and overlapping pages.
- `ZYR.02.01.02.001-T005` — fixed-capacity registry and indexed access bounds.
- `ZYR.02.01.02.001-T006` — Normal QEMU candidate-only registry diagnostics.
- `ZYR.02.01.02.001-T007` — Complete active page-table frame inventory precedes alias collection.
- `ZYR.02.01.02.001-T008` — Alias workspace exhaustion fails closed without issuing tokens.
- `ZYR.02.01.02.001-T009` — Empty and exact-UC supervisor/NX aliases produce page-bound tokens.
- `ZYR.02.01.02.001-T010` — Write-back, executable and user-accessible aliases are rejected.
- `ZYR.02.01.02.001-T011` — Local APIC and each IOAPIC token bind to the same PAT snapshot.
- `ZYR.02.01.02.001-T012` — Normal QEMU reports complete per-page alias inventory and stack workspace.

**Definition of Done for WP01:** exact-commit CI passes; registry is built from
validated MADT and CPU facts; unsafe or ambiguous resources fail closed;
Normal Boot remains interrupt-disabled; no APIC register or MMIO access occurs;
static BSS/Stack deltas and QEMU diagnostics are reported.

**Definition of Done for WP02:** exact-commit CI passes; active table-frame
inventory completes before alias collection; every Local APIC/IOAPIC page has
a complete alias inventory; capacity exhaustion and PAT conflicts issue no
token; exact-UC audit tokens bind each physical page and one PAT snapshot;
Normal Boot remains interrupt-disabled; no APIC register or MMIO access occurs;
Stack high-water and workspace bytes are reported.

**WP02 acceptance evidence:** exact-commit CI Run `49262902548` on
`2c0d2572b37373f5941bac6a5b6c76935d516908`. All 391 Python regressions,
Rustfmt, dependency-license audit, Memory Core, Hosted Platform, Clippy,
Kernel Release, ELF/W^X, resource inventory and all nine QEMU profiles passed.
Normal QEMU reported complete empty alias sets for the Local APIC and IOAPIC,
with UC selector 3 and a 1,792-byte bounded stack workspace.

### `ZYR.02.01.02.001-WP03` — Read-only IA32_APIC_BASE mode snapshot

**Objective:** capture the bootstrap processor's current Local APIC mode and
reconcile its IA32_APIC_BASE physical address with the validated MADT address,
without changing APIC state or accessing device registers.

| Child ID | Deliverable | Acceptance evidence |
|---|---|---|
| `ZYR.02.01.02.001-WP03-T001` | CPUID.APIC-gated IA32_APIC_BASE read | No RDMSR when APIC capability is absent; read-only capture on BSP |
| `ZYR.02.01.02.001-WP03-T002` | EN/EXTD mode decoder | Disabled, xAPIC and x2APIC states; invalid `EN=0, EXTD=1` rejected |
| `ZYR.02.01.02.001-WP03-T003` | Reserved-bit and physical-width validation | Fixed APIC Base field `[35:12]`; bits `[63:36]` reserved; zero/unaligned/out-of-width addresses rejected |
| `ZYR.02.01.02.001-WP03-T004` | BSP and x2APIC capability reconciliation | BSP flag required; x2APIC mode requires CPUID.x2APIC |
| `ZYR.02.01.02.001-WP03-T005` | MADT address reconciliation | IA32_APIC_BASE address equals validated MADT Local APIC address |
| `ZYR.02.01.02.001-WP03-T006` | Normal QEMU mode diagnostics | Mode, raw MSR, physical base and successful reconciliation reported |

**Implementation boundary:** `interrupts::apic_base` owns the register
definition, read-only capture, typed mode snapshot, validation errors and
pure decode contract. Boot integration retains an optional snapshot and
continues normal boot if it is unavailable.

**Non-goals:** no WRMSR, x2APIC register access, xAPIC MMIO mapping, APIC/IOAPIC
register reads, PIC/LINT masking, timer access, IRQ dispatch, IF enablement,
CR3 transition, page-table mutation, SMP startup or driver activation.

**Definition of Done for WP03:** exact-commit CI passes; the read is gated by
CPUID.APIC; all four architectural EN/EXTD combinations are handled; the APIC
Base field is restricted to bits `[35:12]` and bits `[63:36]` are rejected as
reserved regardless of MAXPHYADDR; physical width, BSP identity and MADT
address reconciliation are checked; the typed snapshot is reported on QEMU;
no hardware state is changed.

**WP03 acceptance evidence:** exact-commit CI Run `49281404088` on source
commit `e1b0646aa23f17ea579a9b8846f863e4a100e74b`. All 395 Python regressions,
both Rustfmt workspaces, dependency governance (86 packages; zero policy
failures), Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X,
ISO, resource inventories and all nine QEMU profiles passed. Every profile
reported `mode=xapic`, raw `IA32_APIC_BASE=0x00000000fee00900`,
`physical_base=0x00000000fee00000`, `bsp=1` and `madt_reconciliation=match`.
The production ELF contains 22 registered static objects and no new permanent
APIC workspace. This acceptance does not authorize MMIO mapping or register
access.

### `ZYR.02.01.02.001-WP04` — Detached test-only APIC UC mapping transaction

**Objective:** use the live WP02 page-bound alias tokens, WP03 enabled-xAPIC
snapshot and matching PAT snapshot to map the validated Local APIC and IOAPIC
pages into a detached candidate root, verify their translations and effective
permissions, then remove every mapping and restore an empty workspace.

| Child ID | Deliverable | Acceptance evidence |
|---|---|---|
| `ZYR.02.01.02.001-WP04-T001` | xAPIC-only candidate composition | Reject Disabled/x2APIC, missing snapshots, resource mismatch and unsupported CPU features |
| `ZYR.02.01.02.001-WP04-T002` | Fresh page-bound UC audit and mapping | Re-inventory active table frames after HHDM NX commit; re-capture PAT and all APIC aliases immediately before `map_mmio_4k` |
| `ZYR.02.01.02.001-WP04-T003` | Translation and permission verification | Exact physical page, 4 KiB leaf, exact UC selector, writable, supervisor-only and NX |
| `ZYR.02.01.02.001-WP04-T004` | Duplicate-map failure and rollback | Existing mapping remains intact after duplicate rejection; rollback removes the mapped prefix |
| `ZYR.02.01.02.001-WP04-T005` | Complete teardown | All pages unmap, translations disappear, intermediate tables are reclaimed and workspace validates empty |
| `ZYR.02.01.02.001-WP04-T006` | Detached-root/TLB safety | Candidate root differs from active root; no CR3 write and zero TLB invalidations |
| `ZYR.02.01.02.001-WP04-T007` | QEMU live-evidence integration | Eight applicable Buddy-validation profiles report the APIC detached mapping transaction; Normal Boot intentionally omits the Buddy experiment |

**Implementation boundary:** `interrupts::apic_mapping` is compiled only with
`qemu-buddy-page-table-test`. It receives stable BSP/xAPIC and registry facts,
then, after the Buddy HHDM NX transition, freshly inventories the active table
frames, captures IA32_PAT and collects all Local APIC/IOAPIC aliases into the
existing 32-record (1,792-byte) bounded stack workspace. The generic
`DetachedPageTable::map_mmio_4k` remains the only PTE installation path. The
experiment reuses the existing reserved Buddy page-table pool and active-table
inventory workspace; it adds no permanent BSS or heap allocation.

**Freshness and TLB rules:** the active table-frame inventory and PAT-bound
alias audit are refreshed after the HHDM NX transaction and immediately before
mapping; no active-root PTE or PAT mutation occurs between that refresh and the
detached map/unmap. The candidate root is never loaded into CR3, so no TLB
invalidation is required or performed. This proves detached construction and
teardown only; it does not prove the invalidation protocol for a future active
root or production device mapping.

**Non-goals:** no APIC/IOAPIC register dereference, volatile MMIO access,
WRMSR, PAT write, MTRR change, active-root PTE mutation by the APIC mapping
substep, CR3 transition,
`INVLPG`, interrupt masking/enabling, PIC/LINT access, timer access, IRQ
dispatch, SMP startup or production driver activation.

**Definition of Done for WP04:** exact-commit CI passes; evidence is accepted
only for enabled xAPIC mode and matching resource/PAT tokens; every registered
APIC page is mapped in the detached root with exact UC, RW, supervisor and NX
permissions; translation matches the physical resource; duplicate-map failure
and rollback are exercised; all mappings are removed and the workspace is
empty; active CR3 is unchanged during the APIC mapping substep and that substep
performs zero TLB invalidations; all eight
applicable Buddy-validation QEMU profiles pass; the Normal Boot profile
continues to omit the Buddy experiment; production BSS remains unchanged.


### `ZYR.02.01.02.001-WP05` — xAPIC/IOAPIC discovery and fail-closed initialization

**Objective:** derive trusted APIC register facts and IOAPIC GSI topology from
bounded, read-only register snapshots, then proceed through independently
reviewed active-root mapping and hardware-access gates. No external interrupt
route may be enabled by WP05.

| Child ID | Deliverable | Gate | Current state |
|---|---|---|---|
| `ZYR.02.01.02.001-WP05-T001` | Pure Local APIC Version decoder: version, maximum LVT entry, EOI-broadcast suppression and reserved-bit validation | A.1 | Accepted by exact-commit CI #300; full 8-bit Max LVT corrected |
| `ZYR.02.01.02.001-WP05-T002` | Pure IOAPIC ID/Version decoders, supported-version policy and MADT ID reconciliation | A.1 | Accepted by exact-commit CI #300 |
| `ZYR.02.01.02.001-WP05-T003` | Checked inclusive GSI interval derivation, selector ceiling and overlap rejection | A.1 | Accepted by exact-commit CI #300 |
| `ZYR.02.01.02.001-WP05-A2.1` | Fixed active-root APIC window and guard-page read-only preflight | A.2.1 | Accepted by exact-commit CI Run `49361261614` |
| `ZYR.02.01.02.001-WP05-A2.2.1` | Active-root transaction plan: table inventory/HHDM audit, zero-alias PAT evidence, exact frame budget and local INVLPG plans | A.2.2.1 | **Accepted — Run `49592809932`**; A/D-safe CAS probe, 11-frame NX commit, five-invalidation rollback, all nine QEMU profiles and resource gates passed |
| `ZYR.02.01.02.001-WP05-A2.2.1-NX` | Audit and harden every active page-table HHDM alias to RW/Supervisor/NX; reject large or multiply aliased leaves pending a separate design | A.2.2.1 prerequisite | **Accepted — Run `49592809932`**; 11/11 NX updates, A/D-safe CAS and rollback verified; 41,544 B minimum Stack headroom; Production ELF bit-identical to CI #313 |
| `ZYR.02.01.02.001-WP05-T004` | Active-root APIC mapping transaction: exact path model, offline subtree, publication and local invalidation | A.2.2.2 | A.2.2.2-01 accepted by Run `49611166261`; A.2.2.2-02a accepted by Run `49631331514`; 02b accepted by Run `49718908271`. Run 354 accepted q35 publication and clean unmap |
| `ZYR.02.01.02.001-WP05-A2.2.2-02a` | Read-only exact parent-slot path model, ordered missing table levels, target/guard leaf slots, full paging/NXE and APIC-base revalidation | A.2.2.2-02a | **Accepted — Run `49631331514`**; exact parent paths and CPU/APIC state revalidated; no active-root PTE write or INVLPG execution |
| `ZYR.02.01.02.001-WP05-A2.2.2-02b` | Build and audit the private APIC page-table suffix offline while retaining Buddy ownership tokens | A.2.2.2-02b | **Accepted in Run `49718908271`** · offline build, audit and reclaim |
| `ZYR.02.01.02.001-WP05-A2.2.2-02c` | Atomic active-root parent/leaf publication, exact-UC leaves and local target-plus-guard INVLPG | A.2.2.2-02c | 02c-3g terminal publication passed Run `50140332596` · 02c-4 accepted eight-profile publication in Run `50238124140` |
| `ZYR.02.01.02.001-WP05-T005` | Partial-failure rollback, IF/CR3/CR4 revalidation, unmap and post-unmap alias proof | A.2.2.3 | A.2.2.3-01 accepted in Run 354. Run 355 accepted A.2.2.3-02 single-pause resume. Run 356 accepted A.2.2.3-03 at both endpoints. Run 357 accepted A.2.2.3-04. Run 358 accepted A.2.2.3-05 on q35. Ambiguous failures retain tokens and halt |
| `ZYR.02.01.02.001-WP05-T006` | Local APIC Version and IOAPIC ID/Version register reads through reviewed volatile accessor | B | B.1 accepted in Run 360. B.2–B.3 accepted in Run 361 on single-BSP q35 under ADR-058 |
| `ZYR.02.01.02.001-WP05-T007` | Enumerate every IOAPIC RTE, set mask bit and verify read-back without changing vector/destination or writing high dwords | B | Accepted in Run 362 on single-BSP q35 under ADR-059 |
| `ZYR.02.01.02.001-WP05-T008` | Detach only transaction-owned empty tables, invalidate, reclaim frames and prove post-unmap alias absence | A.2.2.3 | Run 354 accepted bottom-up detach and reclamation on the verified path. B.1 passed Run 360. B.2–B.3 accepted in Run 361. B.4 accepted in Run 362 on single-BSP q35 |

**Gate A.1 implementation boundary:** `interrupts::apic_discovery` is compiled
only with `qemu-buddy-page-table-test`. It contains allocation-free pure
register decoders and a fixed-capacity GSI range set. The Local APIC accepted
version policy is `0x10..=0x15`; the current IOAPIC implementation whitelist is
`0x11` and `0x20`; the PCH-only ID Scratchpad and Version PRQ bit 15 fields are
captured separately while bit 15 remains reserved on `0x11`; the maximum
supported zero-based IOAPIC redirection index is exactly 23 for `0x11` and
119 for `0x20`. Every version-specific reserved bit, unsupported version,
wrong version-specific table size, index above 119, ID/MADT mismatch,
GSI overflow, count mismatch or overlapping inclusive interval fails closed.
The contract tests run in the eight specialized QEMU profiles; Normal Boot and
the default Production ELF do not include this QEMU-only module.

**Gate A.1 non-goals:** no MMIO mapping, volatile access, RDMSR/WRMSR, page-table
mutation, TLB invalidation, CR3/CR4 changes, interrupt masking/enabling, IOAPIC
selector write, Local APIC register access, PIC/LINT operation, timer, IRQ,
SMP or driver activation.

**Gate A.1 Definition of Done:** exact-commit CI passes both Rustfmt workspaces,
repository regressions, metadata, dependency governance, Memory Core, Hosted
Platform, Clippy, Kernel Release, ELF/W^X, ISO and all nine QEMU profiles. The
new contract marker must appear in all eight applicable specialized profiles
and remain absent from Normal Boot. Boundary tests cover all decoder fields,
reserved bits, supported/unsupported versions, the exact 82093AA index 23,
PCH index 119 and rejection of larger values, ID reconciliation, inclusive
adjacent and overlapping GSI ranges, and checked-add overflow. Default Production ELF/BSS must remain
unchanged by the QEMU-only candidate.



**Gate A.2.1 Definition of Done:** fixed base `0xffff_fe00_0000_0000` is
canonical and 2 MiB aligned for four-/five-level paging; one leading and one
trailing guard plus all one-to-nine APIC page slots are proven unmapped through
the active-root inspector; CR3/CR4/paging features are unchanged and IF remains
clear. The read-only preflight marker is required in all eight specialized
QEMU profiles and forbidden in Normal Boot. No page-table write, frame
allocation, TLB operation, MSR or volatile MMIO access is permitted.

**Gate A.2 review** — Runs 354 through 358 cover active-root publication,
local INVLPG, clean reclamation, post-unmap alias proof and controlled
rollback on the single-BSP q35 profiles. ADR-048 records acceptance for
this topology. Ambiguous instruction completion remains a halt condition.
ADR-057 covers B.1. ADR-058 covers the isolated B.2–B.3 image.
ADR-059 permits masking only in the B.4 image. Routing remains blocked.

**Gate A.2 Definition of Done:** reserve and prove an unmapped canonical
kernel window; use current active-table inventory, fresh PAT and complete
page-bound alias audits; map only exact-UC 4 KiB RW/supervisor/NX leaves using
allocator-owned frames; prove BSP-only execution, IF clear, unchanged CR3/CR4
and local invalidation before publication and after unmap; reclaim only after
invalidation; rollback all partial states; prove no aliases remain; add no
permanent BSS/heap workspace. No volatile MMIO access is permitted in Gate A.

**Gate B Definition of Done:** only after Gate A acceptance and a separate
review approves the first volatile access. Read Local APIC Version and every
IOAPIC ID/Version through a bounded accessor, reconcile identity and GSI
ranges, mask every discovered IOAPIC RTE and read back the mask bit. Never
unmask, program vector/destination, write the high RTE dword, enable IF, route
an external interrupt or enter IRQ dispatch. Any incomplete/unsupported state
halts the WP05 path fail-closed. Reuse the accepted Gate A.2.2 mapping lifecycle
for the volatile-read phase, then unmap, invalidate, reclaim transaction-owned
frames and prove post-unmap alias absence before success.

**WP05 acceptance evidence:** exact-commit CI must pass the original
nine QEMU profiles, the terminal walk and three isolated device profiles.
Require all eight reclaiming Gate A controls and separate B.1, B.2–B.3
and B.4 transcripts. Only B.4 may write IOAPIC Data.
Normal Boot remains unchanged and excludes the WP05 validation experiment.
Production CR3 remains NO-GO and the current single-BSP/no-online-AP limitation
remains explicit.
