# ZyrOS roadmap

This roadmap describes intended engineering order. A milestone is complete
only when its acceptance criteria pass on the exact pushed commit. It is not
a release-date promise.

## Execution model — parallel tracks with explicit dependencies

The roadmap has one critical kernel path and parallel hosted/platform paths.
The hosted Intelligence and Device Model work may proceed without becoming a
Kernel dependency. Parallel design does not mean that runtime integrations may
skip their prerequisites.

- **Product and architecture contracts** define vocabulary and boundaries
  before implementation.
- **Kernel track** stabilizes boot, memory, hardware mechanisms and the native
  execution environment.
- **Hosted platform tracks** validate Device Model, Intelligence and Managed
  Node contracts using ordinary hosted Rust tests.
- **Native integration** begins only after the relevant local System API,
  process/runtime and networking services exist.

A PR number is not a dependency declaration. Kernel and hosted-platform PRs
may be reviewed in parallel when their interfaces are stable and neither
introduces a dependency from `platform/` into the freestanding Kernel.

## WBS and stable identifiers

New work uses the hierarchical WBS in [WORK_BREAKDOWN_STRUCTURE.md](WORK_BREAKDOWN_STRUCTURE.md)
and the rules in [ENGINEERING_STANDARDS.md](ENGINEERING_STANDARDS.md), aligned
with ISO 21511:2026. Existing labels such as `K-05` and `B2.0B.2` remain
compatibility aliases; stable identifiers are not renumbered when execution
order changes.

## Track R — Resource efficiency and scalability (cross-cutting)

Resource efficiency is a requirement across all tracks, not a separate
late-stage cleanup. It covers RAM, CPU, storage I/O, network, power/thermal
behavior and latency where relevant. The objective is a measured balance for
each device class and workload while preserving security, correctness and
recovery. See [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md) and proposed
[ADR-038](decisions/ADR-038-resource-efficiency-and-adaptive-budgets.md).

| Milestone | Goal | Status | Acceptance gate |
|---|---|---|---|
| R-00 | Define cross-cutting resource-efficiency principles and security guardrails | **Documented; ADR-038 expanded and proposed for review** | Architecture/product/development docs aligned; budget, pressure, fairness and AI-authority rules specified; no unsupported minimum-RAM claim |
| R-01 | Establish ELF, static workspace and runtime memory baseline | **R-01A/B/C/D1/D2A/D3/D4/D5 accepted; D5 revalidated by exact-commit CI Run `49028232128`** | Exact-commit reports for ELF/static storage, physical memory, Stack, cross-profile workspaces and allocator high-water; constrained-memory support claims remain open |
| R-02 | Validate constrained-memory boot and failure behavior | Planned | QEMU RAM-size matrix, admission/fallback and exhaustion cases; explicit supported minimum only after full acceptance |
| R-03 | Reduce Kernel metadata and paging overhead where measurements justify it | Planned | Before/after evidence; preserve ownership, zeroing, W^X, TLB, rollback and PMM/Buddy accounting |
| R-04 | Add hierarchical resource budgets, pressure handling and fairness to services/workloads | Planned | Per-service/workload memory, CPU, I/O and concurrency contracts; admission, quotas, back-pressure, non-starvation, ordered reclamation and recovery |
| R-05 | Improve compute, storage, network and power efficiency | Planned | CPU scheduling contracts, bounded I/O/network queues, priority-inversion/starvation tests and measured energy/latency trade-offs |
| R-06 | Make Intelligence resource-aware under deterministic policy | Planned | Bounded model/context/Agent residency and concurrency; AI proposals validated by local policy; no ambient Kernel authority |
| R-07 | Benchmark across declared device classes and platform capabilities | Planned | Repeatable RAM, CPU, storage, network, power and latency evidence; architecture/capability matrix and support claims |

R-01A/B/C/D1/D2A establish measurement baselines from existing diagnostics;
they do not introduce allocator peak counters. R-01D2A was revalidated by
exact-commit CI #243. R-01D3 was accepted by exact-commit CI #243: it compacts
`BuddyFreeBlockSlot` from 24 to 16 bytes, saves 512 KiB of static slot storage,
and preserves the 65,536-slot capacity, split/merge behavior and PMM fallback.
The normal 256 MiB QEMU profile in Run `49119570605` requires 64,952 slots and
leaves 584 slots of headroom; this is not proof of capacity for larger or
different memory maps.

R-01D4 ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md)) was
accepted by exact-commit CI #245 and revalidated by Run `49119570605`. The
default production ELF excludes the
128 KiB Buddy page-table test pool and 8 KiB alias inventory; all eight
specialized QEMU profiles retain the complete experiment. The default ELF is
446,720 bytes with 1,421,312 allocated NOBITS bytes, compared with 563,720
bytes and 1,609,728 NOBITS bytes for the validation ELF. The 136 KiB named
workspace removal is distinct from the 184 KiB NOBITS delta.

R-01D5 ([ADR-041](decisions/ADR-041-runtime-allocator-high-water-telemetry.md))
was accepted by exact-commit CI and revalidated by Run `49119570605`. It adds
QEMU-only PMM/Buddy high-water telemetry with persistent PMM owner counters,
per-zone Buddy peaks, aggregate multi-zone peaks and a fail-closed nine-profile
report. It does not change allocator admission, metadata capacity, ownership,
rollback or the default production image.

R-02 then validates constrained-memory boot and failure behavior. Exact device
RAM thresholds remain undecided until complete R-02 evidence exists. Runtime
budget enforcement must wait for the owning service/process boundaries and
must not be simulated by documentation-only claims.

## Track P — Product and architecture contracts

| Milestone | Goal | Status | Acceptance gate |
|---|---|---|---|
| P0 | Canonical product definition and non-goals | **Documented in proposed baseline** | `PRODUCT_VISION.md` reviewed; scope and product pillars do not imply implementation |
| P1 | Canonical Node/Device model | **Proposed** | `DEVICE_MODEL.md` and ADR-036 reviewed; Node/Device ownership, execution mode, deployment form, identity, trust, state and capability boundaries are unambiguous |
| P2 | Hosted Device Model contract | Planned | Proposed `zyros-device-model` crate has versioned types, validation, serialization and compatibility tests; no Kernel dependency |
| P3 | Managed Node product boundary | Planned | Agent privilege model, supported host API, enrollment, update, offline and recovery contracts reviewed before host-specific implementation |

Track P is architecture work, not evidence that Device Registry, discovery,
Managed Agent or remote management is implemented.


## Track A — Repository and engineering foundation

| Milestone | Goal | Status | Acceptance gate / remaining work |
|---|---|---|---|
| A0 | Canonical documentation, explicit license, provenance, security policy and repository hygiene | **Accepted — CI #147** | Git-index inventory regression tests and full workflow pass on `9050443` |
| A1 | Hardware Accessed-bit correctness in detached page-table walks | **Accepted — CI #143, retained by #147** | Accessed-only policy test and all QEMU profiles pass |
| A2 | Post-resume candidate retention audit | **Accepted — CI #143, retained by #147** | CR3 profile reports zero failure mask; root, workspace, translations and PMM predicates pass |
| A3 | Reproducible hosted platform workspace | **Accepted — source and CI #176** | Both root and `platform/Cargo.lock` are tracked; CI runs platform metadata, tests and Clippy with `--locked`; exact-commit CI #176 passed |
| A4 | Automated source quality gates | In progress | Strict Rustfmt and both Clippy commands pass CI #176; review remaining warnings before adopting `-D warnings` |
| A5 | Dependency and release governance | In progress | CI #176 retains the 86-package license audit with zero policy failures; advisory review, supported hardware matrix, release tags and artifact signing remain open |

Track A is not release-ready until A4–A5 are closed. Kernel feature work must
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

## Track D — Device Fabric and Device Management

This track consumes the proposed Track P model and existing hosted protocol
contracts. It does not depend on the Kernel for its first Hosted prototype.

1. Accept the Node/Device schema and compatibility boundary (P1/P2).
2. Implement a hosted in-memory Device Registry for tests and prototypes; do
   not call it production-persistent.
3. Implement explicit Node enrollment, trust-anchor resolution, key rotation
   and revocation contracts.
4. Add authenticated discovery and capability exchange.
5. Replace the in-memory replay guard with a persistent atomic implementation
   before production side effects.
6. Define versioned transport, message lifecycle, timeout, retry and
   cancellation semantics.
7. Enforce data classification and destination-side policy.
8. Bind signed work receipts to the request, capability, input/output digests
   and executing Node.
9. Add health/availability observations with timestamps and freshness rules.
10. Add failure recovery and cross-Node audit.

## Track E — Managed Node and product delivery

The Managed Node path is a product route, not a substitute for the Native
Kernel. The first prototype should target one host platform to avoid building
multiple incomplete adapters at once.

1. Define the Agent privilege boundary, update model, enrollment and local
   authorization contract.
2. Build a Linux Managed Agent prototype as the recommended first engineering
   target; validate inventory, heartbeat and read-only diagnostics.
3. Add one low-risk, policy-bounded operation with destination-side audit.
4. Prove safe offline behavior, credential revocation and update rollback.
5. Add Windows support after the Agent contract and Linux prototype are stable.
6. Integrate a Native ZyrOS Node only after the local System API and networking
   runtime are available.
7. Add VM/container packaging as deployment forms; do not treat Virtual as a
   mutually exclusive Node execution mode.

The Linux-first choice is a proposed engineering wedge, not a final market
commitment. Product validation may change the initial host target.

## Cross-track dependency rules

- P0/P1 documentation and review can start immediately.
- P2 hosted Device Model work may proceed alongside Kernel PRs after P1 is
  reviewed; it must remain in the separate `platform/` workspace.
- Kernel PRs for Stack, Buddy and Typed Boot Phases do not depend on Device
  Fabric implementation.
- A Managed Agent prototype may run on Linux before Native ZyrOS has User Mode,
  provided it has its own host-side privilege and security boundary.
- Native Node integration waits for the local System API, process/runtime and
  networking foundations.
- Distributed resource scheduling waits for trustworthy telemetry, workload
  lifecycle, policy enforcement and failure/recovery semantics.
- Robotics and industrial actuation remain deferred until deterministic local
  safety controls and independent interlocks exist.

## Proposed PR sequence

| Track | PR | Scope | Dependency |
|---|---|---|---|
| Architecture | ARCH-00 | Product Vision, Device Model, ADR-036 and documentation authority | Current source baseline |
| Kernel | K-01 | CI telemetry ordering, exact status and repository hygiene | Current source baseline |
| Kernel | K-02A | Add phase-specific Stack telemetry and QEMU summary validation | Accepted by CI #178; no stack-size change |
| Kernel | K-02A.2 | Add stage-local checkpoints to identify first high-water growth | Accepted by CI #179; diagnostic-only |
| Kernel | K-02A.3 | Isolate owned-table, registered-space and Buddy page-table test boundaries | Accepted by CI #180; growth localized to `buddy_page_table::run`, diagnostic-only |
| Kernel | K-02A.4 | Add internal Buddy experiment checkpoints and summary columns | Accepted by CI #181; NX transaction identified as dominant region, diagnostic-only |
| Kernel | K-02A.5 | Isolate HHDM NX commit and rollback stack phases | Accepted by CI #184; post-alias audit was the remaining inner growth point |
| Kernel | K-02B.1 | Remove redundant 1,024-byte physical-alias audit scratch array | Accepted by CI #185; measured +1,056 B final headroom in all five profiles |
| Kernel | K-02A.6 | Localize early Orchestrator stack usage before pre-reclaim | Accepted by CI #187; identified 1,832 B boot-info and 1,696 B post-image-audit increases |
| Kernel | K-02A.7 | Split CPU-init, BootInfo/ACPI and pre-reclaim stack measurements | Instrumentation ran in CI #189; Normal QEMU correctly failed closed at `boot_info_memory_map_validated` with 1,576 B headroom, 472 B below the 2 KiB minimum; other profiles not run |
| Kernel | K-02B.2 | Split `run()` after BootInfo capture into a non-inlined post-BootInfo phase | Accepted by CI #193; ordered phase-handoff telemetry and all five QEMU profiles pass |
| Kernel | K-02B.3 | BSS-backed critical page-table token pool and activity bitmap | Accepted by CI #193; 16 KiB final-headroom target met in all five profiles |
| Kernel | K-02B.4 | Further pre-reclaim frame reduction | Deferred at CI #193; the later K-03 Stack regression is tracked separately by K-03A |
| Kernel | K-02B | Measured Bootstrap Stack reduction | 16 KiB engineering target accepted by CI #193; preserve telemetry and 2 KiB hard minimum |
| Platform | D-01 | Hosted `zyros-device-model` types and contract tests | ARCH-00 reviewed; separate workspace; may proceed in parallel |
| Kernel | K-03 | Correct final Buddy workspace capacity fallback to PMM | **Accepted — CI #199**; four capacity-fallback profiles prove PMM restoration and allocation/release |
| Kernel | K-03A | Keep the ACPI catalog in reserved BootInfo BSS | **Accepted — CI #199**; 32-byte snapshot and 16 KiB+ headroom in all nine profiles |
| Kernel | K-03B | Align linker `.bss` output for 64 KiB-aligned static storage | **Accepted — CI #201**; symbol `0xffffffff80230000`, W^X, ISO and 9/9 QEMU pass |
| Kernel | K-04 | Extract Typed Boot Phases without behavior changes | **Accepted through K-04F3 — exact-commit CI Run `49147003699`, commit `74d9eb8`; all nine QEMU profiles passed** |
| Kernel | K-05 | ACPI, MMIO, interrupt controller and timer sequence | B2.0B.2 accepted by exact-commit CI Run `49159012712`; next B2.0C PAT/MMIO |
| Platform | D-02 | Linux Managed Agent read-only prototype | D-01 plus Agent security/update design |
| Platform | I-01 | Intelligence runtime and policy-bounded diagnostics | Existing hosted contracts; no Kernel privilege |
| Integration | F-01 | First two-Node Device Management MVP | D-01, D-02 and secure enrollment/transport contracts |

This is a dependency-aware plan, not a requirement to serialize independent
hosted and Kernel work. Do not combine Kernel behavior changes and broad
Device Fabric implementation in one PR. Proposed commit subjects, bodies,
file scopes and acceptance evidence are maintained in
[IMPLEMENTATION_COMMIT_PLAN.md](IMPLEMENTATION_COMMIT_PLAN.md).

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


## C1.3.14 — allocator Clippy and repository validation (Accepted)

**Accepted by exact-commit CI #152** on commit
`28d1daf118f310ebd8a9751f6d7e1582cdd02d20`
([run 47885812442](https://github.com/alimousavifard/ZyrOS/actions/runs/47885812442)).

Acceptance evidence:
- Strict Rustfmt checks passed for both independent workspaces.
- Host memory-core tests, freestanding memory-core check and Hosted Platform tests passed.
- Clippy passed for the memory core and Hosted Platform workspace. This does not yet mean warnings are denied with `-D warnings`.
- Kernel build, ELF checks and ISO creation passed.
- Normal, Exception, IST1, CR3 rollback and HHDM NX rollback QEMU profiles passed.
- The CR3 post-resume retention audit reported all six predicates true and `failure_mask=0`.
- The HHDM NX fault-injection test restored all 16 PTEs after five injected TLB invalidations and verified all 16 rollback invalidations and the alias audit.
- The dependency audit inspected 86 packages and reported zero policy failures.

The passing test-only rollback does not authorize production CR3 activation.
The normal boot's expected production activation decision remains `NO-GO`.

## B2 — Interrupt controller and hardware timer

The design phase is recorded in [ADR-034](decisions/ADR-034-x86-interrupt-controller-and-timer.md).
WP01 through WP04, WP05 Gate A.1, Gate A.2.1, Gate A.2.2.1, A.2.2.2-01 and
A.2.2.2-02a are accepted within their stated QEMU-only scopes. Exact-commit CI
Run `49631331514` tested `4b30d24276947e436a1d7b9d401fa5fd74d9c7ef` and passed
451 Python regressions, both Rustfmt workspaces, dependency governance (86
packages, zero policy failures), Memory Core, Hosted Platform, both Clippy
jobs, Kernel Release, ELF/W^X, both ISOs and all nine QEMU profiles. The eight
specialized profiles reported the exact target/guard paths, full paging/NXE and
APIC-base revalidation; Normal Boot remained free of the marker. No active APIC
PTE was written, no INVLPG was executed and no MMIO address was dereferenced.
The current local candidate is A.2.2.2-02b: construct and audit the private
UC mapping suffix offline while retaining Buddy ownership tokens, then clear
and release them. Active publication, rollback/reclamation and Gate B remain
separate future gates. Production CR3 and Gate B remain NO-GO.

Required sequence:
1. **B2.0A — RSDP handoff:** Limine RSDP request, HHDM-to-physical conversion,
   ACPI-region validation, RSDP checksum/length validation and pointer-free
   boot snapshot. **Accepted by exact-commit CI #157**.
2. **B2.0B.1 — Root-table catalog:** validate the selected RSDT/XSDT signature,
   length, entry geometry and whole-table checksum; capture a bounded
   pointer-free catalog of physical table addresses. **Accepted by exact-commit
   CI #176**.
3. **B2.0B.2 — MADT/FADT (`ZYR.02.01.01.003`):** validate referenced SDT
   headers/ranges, checksum consumed MADT/FADT tables and parse bounded records
   into immutable BSS-backed snapshots. Keep parsing separate from hardware activation.
4. **B2.0C — PAT/MMIO (`ZYR.02.01.01.004`):** accepted staged boundary;
   read-only PAT capture, exact-UC selector decoding, active alias inventory and
   detached UC 4 KiB MMIO mapping contracts. No device access is authorized.
5. **B2.1-WP01..WP04 — APIC resource and detached mapping foundation:**
   accepted by exact-commit CI Runs `49253447815`, `49262902548`, `49281404088`
   and `49309782137`. WP04 validates detached mapping only.
6. **B2.1-WP05 Gate A.1 — pure APIC register decoders and GSI topology:**
   accepted by exact-commit CI Run `49338123368` on
   `9106d521bcb634758a14c0f17290ef3313dfbbe9`; corrected full-width Max LVT,
   version-specific reserved bits, MADT reconciliation and checked inclusive
   GSI ranges passed all eight specialized QEMU profiles. No MMIO or volatile access.
7. **B2.1-WP05 Gate A.2.1 — read-only active-window preflight:** accepted
   by CI Run `49361261614`; direct CR3/CR4+CPUID snapshot has no RDMSR path,
   and `software_pte_writes=0` accurately accounts for ADR-031 hardware bits.
8. **B2.1-WP05 Gate A.2.2.1 — active transaction plan (Accepted):**
      exact-commit CI Run `49592809932` passed the 11-frame RW/Supervisor/NX
      transaction and five-invalidation rollback, the aligned atomic CAS/retry
      implementation, deterministic A/D preservation probe, all nine QEMU
      profiles and the 32 KiB Stack reserve. Production ELF is bit-identical to
      CI #313 and no permanent BSS was added. ADR-050/051/052 are accepted for
      this QEMU-only scope.
9. **B2.1-WP05 Gate A.2.2.2-DOC — active mapping design:** accepted as a
     documentation-only commit by exact-commit CI Run `49601175481`. ADR-053
     specifies the bounded active-root publication boundary; no PTE was written.
10. **B2.1-WP05 Gate A.2.2.2-01 — target and guard INVLPG planning:**
     accepted by exact-commit CI Run `49611166261`; four read-only plans cover
     the two APIC pages and both guards in all eight specialized profiles.
11. **B2.1-WP05 Gate A.2.2.2-02a — exact active-root path model:** accepted by
      Run `49631331514`; records every parent slot, first missing parent,
      ordered missing table levels, target/guard leaf indices, full paging/NXE
      state and fresh IA32_APIC_BASE snapshot. The gate remains read-only.
12. **B2.1-WP05 Gate A.2.2.2-02b — offline subtree candidate:** build and audit
      the private suffix in exactly the missing Buddy frames, retain ownership
      tokens, require exact-UC leaves and zero guards, revalidate the active
      root, then clear/release every token. The current local candidate awaits
      exact-commit CI; 02c active publication remains separate.
13. **B2.1-WP05 Gate B — register discovery and fail-closed IOAPIC masking:** only
    after Gate A acceptance and a separate first-volatile-access review. Read
    Local APIC Version and IOAPIC ID/Version; mask and read back every RTE; never
    unmask an external route.
14. **B2.2 — IRQ entry and dispatch:** normalized assembly frame, register
    preservation, exception/IRQ separation, spurious-vector and EOI contracts.
15. **B2.3 — Hardware timer and QEMU proof:** PM-timer/PIT calibration and a
    separately gated one-shot Local APIC timer proof after IRQ dispatch acceptance.
16. **B2.4 — External routes:** individually enabled IOAPIC routes with
    source-specific tests and recovery, only after the preceding safety gates.

### B2.0A — RSDP handoff accepted

Exact-commit GitHub Actions #157 passed on commit
`43679d16e90dd195226d8db9395ed06dd918238e`. The Normal QEMU profile discovered
an ACPI 1.0 RSDP and accepted its unaligned RSDT physical address at
`0x0ffe230e`. All five QEMU profiles passed. The accepted boundary does not yet
validate the RSDT/XSDT checksum or parse child tables.

### B2.0B.1 — Root-table catalog accepted

C1.3.18 adds bounded RSDT/XSDT parsing and a pointer-free entry catalog. The
root-catalog milestone was accepted by exact-commit CI Run `49147003699` as part
of the cumulative source baseline. B2.0B.2 subsequently added bounded child
MADT/FADT parsing and was accepted by exact-commit CI Run `49159012712`. Both
boundaries remain read-only; they do not map MMIO, touch APIC registers or
enable interrupts.

### B2.0B.2 — MADT/FADT bounded snapshots accepted

Exact-commit GitHub Actions Run `49159012712` on `62c5bab0ecb6cb87e54a66773378b3601856c60c` passed Rustfmt,
dependency governance, Memory Core and Hosted Platform tests, both Clippy
workspaces, Kernel Release, ELF/W^X, ISO and all nine QEMU profiles. Normal
QEMU reported a valid MADT (one processor, one IOAPIC, five overrides) and
FADT (24-bit PM-timer metadata available), with valid consumed-table checksums.
The pointer-free platform snapshot occupies 3,008 bytes of BSS. The parser
does not perform MMIO, APIC/IOAPIC access, timer reads or interrupt enablement.


### B2.1 WP01–WP04 — APIC resource and detached mapping foundation accepted

WP01 candidate registry, WP02 active-root alias audit, WP03 read-only
IA32_APIC_BASE snapshot and WP04 detached xAPIC UC mapping are accepted by
their exact-commit CI runs. The WP04 exact-commit run `49309782137` passed all
nine QEMU profiles; the APIC detached-mapping evidence passed in all eight
applicable specialized profiles. This still does not prove active-root MMIO,
volatile APIC register access, IRQ routing, timer operation or interrupt enablement.

### B2.1 WP05 Gate A.1 — pure register decoders and GSI topology (Accepted)

The first WP05 code slice is limited to allocation-free Local APIC Version and
IOAPIC ID/Version decoders plus checked inclusive GSI intervals. It is compiled
only by the QEMU validation feature. The current implementation candidate
accepts integrated Local APIC versions `0x10..=0x15`, IOAPIC versions `0x11`
and `0x20`, with exact maximum index 23 for `0x11` and 119 for `0x20`. It
rejects version-specific reserved bits, unsupported versions, MADT ID mismatch,
range overflow and overlaps.
No MMIO mapping, volatile access, page-table mutation, TLB invalidation or
hardware state change is included. Exact-commit CI Run `49338123368` accepted
this gate on commit `9106d521bcb634758a14c0f17290ef3313dfbbe9`.

### B2.1 WP05 Gate A.2.1 — fixed active-root window preflight (Accepted)

Exact-commit CI Run `49361261614` on `9efdbee84a763d2a56fcccc6be3ec87cad03e063`
passed all nine QEMU profiles. The preflight marker appeared in all eight
specialized profiles and was absent from Normal Boot. The TLB snapshot reads
CR3/CR4 directly and uses CPUID-only PCID/INVPCID queries; it does not read
EFER/MSR. Serial evidence uses `software_pte_writes=0` to distinguish software
PTE writes from hardware-managed Accessed-bit effects (ADR-031).

### B2.1 WP05 Gate A.2.2.1 — active transaction plan (Accepted; ADR-050/051/052)

Exact-commit CI Run `49592809932` tested source commit
`1d5c093728f9d477a01f740ad494dfa809b77d2b` and passed the complete workflow:
448 Python regressions, Project Metadata, both Rustfmt workspaces, 86-package
dependency governance with zero policy failures, Memory Core host/freestanding/
telemetry, Hosted Platform (33 tests), both Clippy jobs, Kernel Release,
ELF/W^X, both ISO builds and all nine QEMU profiles.

The eight specialized profiles verified the deterministic active-PTE A/D
probe: publication and rollback each required two retries, both injected A/D
bits survived, and an unexpected software state was rejected. Normal Boot
did not contain the probe. The actual active-table NX transaction observed
zero natural CAS retries, hardened all 11 active table frames and completed
11 local invalidations. The dedicated rollback profile injected failure after
five invalidations, restored all 11 PTEs, completed 11 rollback invalidations
and verified the original alias topology.

Stack high-water remained 23,736 B with 41,544 B minimum headroom across 747
phase observations in nine profiles. The Production ELF is bit-identical to
the CI #313 baseline (480,304 B; SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B). The validation ELF
is 647,560 B; its validation `.bss` remains 1,544,192 B. No permanent BSS was
added.

The read-only APIC transaction plan in Run `49601175481` reports two APIC
pages, 11 active table frames, three missing intermediate tables, three
temporary frames zeroed and released, zero pre-existing APIC aliases, two
target-page TLB plans and PAT UC index 3. It performs no APIC mapping PTE write,
TLB invalidation or MMIO dereference. ADR-050, ADR-051 and ADR-052 remain
accepted only for the single-BSP, IF=0, QEMU-validation scope.

### B2.1 WP05 Gate A.2.2.2-DOC — active-root APIC mapping design (CI-validated)

Documentation-only commit `109932d1d076b2a079919fe9a1eda6a99fd664c7`
(`docs(apic): specify active-root UC mapping publication`) passed exact-commit
CI Run `49601175481`. ADR-053 records the active-root publication constraints,
but this is not mapping implementation evidence.

### B2.1 WP05 Gate A.2.2.2-01 — target and guard INVLPG planning (accepted)

Exact-commit CI Run `49611166261` tested source commit
`7884c82c2aa1e131f5126c80fc27bf79eee622e1`. All 449 Python regressions,
Project Metadata, both Rustfmt workspaces, dependency governance, Memory Core,
Hosted Platform, both Clippy jobs, Kernel Release, ELF/W^X, both ISOs and all
nine QEMU profiles passed. All eight specialized profiles reported two APIC
target pages, two guard pages and four local `INVLPG` plans; Normal Boot did
not emit the marker. No PTE write, TLB invalidation or MMIO dereference
occurred. This gate accepts only the read-only plan.

### B2.1 WP05 Gate A.2.2.2-02a — exact active-root path and CPU-state model (accepted)

Exact-commit CI Run `49631331514` tested source commit
`4b30d24276947e436a1d7b9d401fa5fd74d9c7ef` and passed the complete workflow,
including all nine QEMU profiles. The eight specialized profiles report fixed-
capacity records for every parent slot, the first missing parent and ordered
missing table levels, target leaf-table presence and leaf indices, and the
leading guard's preceding 2 MiB path independently. The plan also captures and
revalidates full `PagingCpuState` (CR0/CR3/CR4/EFER.NXE) and re-reads
IA32_APIC_BASE against the immutable MADT candidate.

This gate is accepted only as a read-only model: no frame allocation, active
PTE write, INVLPG execution, CR3/CR4 write, MSR write or MMIO dereference.
Normal Boot remains free of the QEMU-only marker. ADR-054 records the accepted
boundary.

### B2.1 WP05 Gate A.2.2.2-02b — offline APIC page-table subtree construction (current local candidate)

The local candidate starts from exact accepted commit
`4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`. It refreshes active-table
inventory, HHDM RW/Supervisor/NX permissions, PAT, physical aliases, full CPU
paging state and IA32_APIC_BASE after allocation. It requires the exact missing
frame count and retains each Buddy token while constructing the private suffix.

Only the token-backed offline frames are written. Intermediate links follow
the recorded level order; APIC leaves are exact 4 KiB UC mappings with
RW/Supervisor/NX and no global bit. All 512 entries per frame are audited,
including both guard slots and unused entries. A fresh active plan must prove
the active root, target/guard paths, PAT, APIC base and CPU paging state remain
unchanged. Every frame is cleared before its token is released, including
after a failed build/audit; cleanup failure remains fail-closed.

Local Python regressions (452), focused APIC tests (10), Python source
compilation and `bash -n scripts/test-qemu.sh` pass. Rustfmt, Rust compilation,
ELF/W^X, ISO and QEMU validation are pending exact-commit CI. ADR-055 specifies
the offline construction boundary. No active parent PTE is published, no
INVLPG executes and no MMIO virtual address is dereferenced.

### B2.1 WP05 Gate A.2.2.2-02c — active-root PTE publication

Only after offline construction is accepted, re-capture CPU, PAT, APIC-base,
active-table inventory and physical-alias evidence immediately before mutation.
Atomically publish the first missing parent or exact zero target leaves, map
only 4 KiB exact-UC RW/Supervisor/NX non-global leaves, execute fresh local
INVLPG for every target and both guards before and after publication, and
verify translations and aliases. No APIC virtual address is dereferenced.

### B2.1 WP05 Gate A.2.2.3 — rollback, unmap and reclamation

This remains a separate acceptance gate. It adds deterministic failure after
partial publication and partial invalidation, restores only transaction-owned
entries, invalidates target and guard pages, proves post-unmap alias absence,
detaches only transaction-owned empty tables and returns frames only after
reachability and TLB safety are established.

Gate B remains NO-GO until Gate A is accepted and a separate first-volatile-
access review approves the bounded APIC/IOAPIC register accessor.

Normal boot must keep maskable interrupts disabled until the complete controller,
IDT, stack, routing and recovery contracts are independently validated.
Production CR3 remains `NO-GO`; the test-only candidate-root path is not a
production activation mechanism.

Kernel threads (B3) precede the scheduler (B4). A timer interrupt alone does
not establish safe preemption or scheduling.

## K-02B.3 — BSS-backed critical page-table token workspace (Accepted)

Accepted by exact-commit GitHub Actions #193 on `df0333d`. The 512-slot
critical page-table frame-token pool and activity bitmap use reserved kernel
BSS. Typed `Option<PhysicalFrame<'allocator>>` views are created only while
borrowing the live PMM allocator; token lifetimes are not widened to `'static`.

All five QEMU profiles passed. Final Bootstrap Stack headroom is 21,640 B in
Normal/Exception/IST1, 24,280 B in CR3 rollback and 21,368 B in HHDM NX
rollback. The 16 KiB engineering target is met in every profile; the 2 KiB hard
minimum and existing ownership, reclaim, NX, TLB and rollback contracts remain
unchanged.

K-02B.4 is deferred. Do not spend additional Stack optimization effort unless
new telemetry identifies a material regression or a new high-water source.

## K-03 — Buddy workspace capacity fallback to PMM (Accepted)

The final Buddy preparation path distinguishes pure workspace-capacity
shortages from arithmetic overflow, descriptor-layout errors, invalid plans,
preparation failures, manager-validation failures and claim leaks. Only
`WorkspaceCapacity` before the one-way Buddy commit may restore the exact
untransferred domain to PMM. The fallback PMM uses its own permanent BSS
reservation, included in writable-image, HHDM alias and critical-mapping audits.

CI #197 first passed all nine QEMU profiles. CI #199 on exact commit
`e3b12554bb9ddf8ec9f8f33c99471c391bc8048c` repeated all nine profiles after
the ACPI BSS move. All four capacity-fallback profiles (free-block, bitmap,
prepared-descriptor and committed-descriptor) reported
`pmm_probe=1 committed=0 restored=1`, preserving frame/reservation accounting
and proving a real PMM allocation/release. Normal Buddy profiles still require
the one-way ownership commit and per-zone inventory audit. Non-capacity errors
remain fail-closed.

## K-03A — Keep the ACPI catalog out of by-value BootInfo allocator state (Accepted)

CI #199 accepts the bounded ACPI root-table catalog in the one-shot
`BootInfoStorage` BSS object alongside normalized memory regions.
`BootInfoSnapshot` now contains only references/scalars and has a compile-time
32-byte size guard. `storage_virtual_range()` covers the complete combined
backing object so the existing BootInfo reservation covers both components.
One-shot publication, ACPI validation/checksums, Limine response-pointer
clearing and immutable access semantics are preserved.

QEMU diagnostics report an available ACPI RSDP and a valid-checksum RSDT
catalog with five entries. Final Bootstrap Stack headroom is:

| Profile | Final headroom |
|---|---:|
| Normal / Exception / IST1 | 48,216 B |
| CR3 rollback | 49,224 B |
| HHDM NX rollback | 47,944 B |
| Four Buddy capacity fallbacks | 48,232 B |

All nine profiles retain the 256-byte canary and 2 KiB hard minimum, and all
exceed the 16 KiB engineering target. The 64 KiB Stack was not enlarged.
K-03 and K-03A are accepted; production CR3 activation remains NO-GO.

## K-03B — Linker BSS output alignment (Accepted — CI #201)

CI #199 exposed a 64 KiB input/output BSS alignment mismatch. K-03B aligned
the output `.bss` section to 64 KiB and added a linker `ASSERT`. CI #200
confirmed the linker warning was gone but exposed an ELF-audit false negative
because `nm -C` emitted a fully qualified Rust symbol. CI #201 accepted the
recovery: the audit found `BUDDY_PAGE_TABLE_TEST_MEMORY` at
`0xffffffff80230000`, verified its 64 KiB alignment and confirmed that all
four PT_LOAD segments are free of W+X permissions.

Exact-commit CI #201 (`9d5a441ebb37ab4acf49f706346c121d2136e613`, run [48388511565](https://github.com/alimousavifard/ZyrOS/actions/runs/48388511565)) passed
98 Python regressions, 88 host memory-core tests plus one compile-fail
documentation test, 33 hosted-platform tests, 86-package dependency
governance, both Clippy jobs, Kernel build, ELF/W^X, ISO creation and all nine
QEMU profiles. Final Bootstrap Stack headroom remained 47,944–49,224 bytes;
the 16 KiB target and 2 KiB hard minimum passed in every profile. K-03B is
accepted. Preserve the 64 KiB bootstrap Stack, BSS reservations, W^X,
ownership contracts and rollback behavior in future changes.

## K-04 — Typed Boot Phases (accepted through K-04F3; exact commit `74d9eb8ffcb7497d8f3e4f59b3454fb0b4a81341`, CI Run `49147003699`)

The current `src/boot/orchestrator/mod.rs` remains a large single-BSP
orchestrator. Its post-BootInfo flow still includes Buddy zone planning and
rehearsal, detached paging and address-space experiments, final PMM-to-Buddy
ownership commit, capacity-only fallback and test-only CR3 rollback/finalization.
Extract these responsibilities incrementally into private typed modules. Each
phase must accept explicit validated inputs and return bounded evidence-bearing
state. Do not add a generic phase framework, global mutable state, dynamic
allocation or a self-referential context object.

K-04A, K-04B1 and K-04B2A are accepted by exact-commit CI #203, #205 and #207,
respectively. The cumulative source at exact commit
`c81ba6ba9e6ca07848ee17c5d63ceb49cd5e2be0` was accepted by CI #216, including
K-04B2B1 typed reservation/reclaim audit evidence and K-04B2B2 reservation
construction extraction. CI #216 passed the complete workflow and all nine
QEMU profiles. The accepted source keeps the reservation registry backed by
its original BSS workspace and preserves reservation order, owner/kind/lifetime
semantics, snapshot dependency evidence and existing Stack checkpoints.


### B2.0C — PAT discovery and detached UC MMIO mapping (candidate)

Stable WBS: `ZYR.02.01.01.004`; ADR-043 is Proposed. The current candidate
adds CPUID.PAT detection, read-only IA32_PAT capture, exact-UC selection,
PAT-selector decoding in active/detached page-table inspection, complete
physical-alias audit tokens bound to the PAT value, and a detached 4 KiB
UC/NX MMIO mapping API. A QEMU-only synthetic fixture exercises the detached
map/translate/unmap round-trip without activating CR3 or accessing a device.
The candidate is not accepted until exact-commit Rustfmt, Kernel/Clippy,
ELF/W^X, ISO, resource/Stack checks and all nine QEMU profiles pass.

### Accepted K-04C1 — typed reclaim-map and PMM preparation

The accepted source at exact commit
`12202945f9c0137e50004c5bcc29356114d3bcf0` passed CI #218. The complete
workflow passed in 2m 24s, including 139 Python repository regressions, 88
host memory-core tests plus one compile-fail documentation test, 33 hosted
platform tests, dependency governance (86 packages, zero policy failures),
strict Rustfmt, freestanding memory-core checks, both Clippy jobs, Kernel
build, ELF/W^X and Buddy BSS alignment audits, ISO generation and all nine
QEMU profiles. Final Stack headroom ranged from 48,184 to 49,448 bytes.

`pmm_preparation.rs` owns reclaim-map preparation and initial reservation-aware
PMM construction. The `[RECLAIM]` and `[PMM]` diagnostics retain their original
ordering; the one-shot domain owner, reservation registry, BSS workspace,
accounting and later PMM restoration paths remain unchanged.

### Accepted K-04C2 — typed Buddy planning and metadata preflight

`buddy_planning.rs` extracts the read-only PMM-derived zone summary,
frame-count/frame-size parity checks, required claim-word calculation and
complete fixed-workspace metadata-capacity preflight. It returns typed
`BuddyPlanningEvidence` and does not allocate, claim frames, detach the PMM
domain or change workspace capacities.

### Accepted K-04C3 — reversible Buddy rehearsal

`buddy_rehearsal.rs` extracts the temporary PMM-domain handoff, source-derived
plan regeneration/validation, exclusive claims, duplicate-claim probe,
all-zone prepared-batch validation, claim cleanup, domain restoration and exact
PMM reconstruction. Only explicit `WorkspaceCapacity` remains a supported
skip; all other preflight failures remain fail-closed. The final one-way Buddy
ownership commit and capacity fallback remain in the orchestrator.

### Integrated acceptance — CI #223

The cumulative source at exact commit
`98d3ece8698d10ffd1974ca984f4a0846a5a701c` passed CI #223: 158 Python
regressions, 88 host memory-core tests plus one compile-fail Doc Test, 33
hosted-platform tests, 86 dependency packages with zero policy failures,
strict Rustfmt, freestanding checks, both Clippy jobs, Kernel build, ELF/W^X,
ISO and all nine QEMU profiles. Final Stack headroom was 48,616–49,784 bytes.
All QEMU Debugcon logs show successful reversible Buddy rehearsal; normal
profiles additionally pass final Buddy ownership/runtime tests, and all four
capacity-fallback profiles pass the PMM late-quiescence audit.

### Accepted K-04D1 — detached candidate page-table workspace initialization

`candidate_page_table.rs` owns the BSS-backed candidate table-pool setup and
detached-root constructor. The accepted `into_detached_frame_workspaces` API
returns the paired token and activity workspaces to the existing
non-rollback reclamation path only after the caller proves that the candidate
root is not active. Zeroing, PMM release, bitmap reset and accounting remain
in the orchestrator.

Exact-commit CI #226 accepted `f410b55fcdec99f65f7db90e61b1a5573fcea563`.
The complete workflow passed 168 Python regressions, 88 host memory-core tests
plus one compile-fail Doc Test, 33 hosted-platform tests, 86 dependency
packages with zero policy failures, strict Rustfmt, freestanding checks, both
Clippy jobs, Kernel build, ELF/W^X, ISO and all nine QEMU profiles. All nine
profiles exited 0; final Stack headroom was 48,616–49,784 bytes. Reclamation
profiles returned all 512 candidate table-frame tokens after zeroing; the
CR3 rollback profile retained frames while its test root was active and passed
the post-resume retention audit.

### Accepted K-04D2 — typed critical mapping inventory (CI #228)

`critical_mapping_inventory.rs` builds the bounded critical mapping inventory
from validated linker-image, active-page-table, descriptor, BootInfo and
allocator-workspace evidence. It preserves the original role/order policy,
page-level sentinel deduplication, non-allocatable active page-table HHDM
dependencies, range coverage, fixed-workspace capacity checks and diagnostics.
The phase returns borrowed mapping evidence and the planned kernel-image page
count; it does not populate mappings or mutate paging/allocator state.

Exact-commit CI #228 accepted commit
`ddf774b8d63179c9e7e84a96d9330f2d8c2bbd03`. It passed 178 Python regressions,
88 host memory-core tests plus one compile-fail documentation test, 33 hosted
platform tests, 86 dependency packages with zero policy failures, strict
Rustfmt, freestanding checks, both Clippy jobs, Kernel build, ELF/W^X, Buddy
64 KiB alignment, ISO and all nine QEMU profiles. Final Stack headroom was
48,616–49,784 bytes.

### Accepted K-04D3 — detached HHDM population and admission (CI #231)

`candidate_hhdm.rs` extracts the existing detached HHDM sequence into a
non-inlined typed phase: allocatable HHDM population, 2 MiB unmap/remap
lifecycle verification, Buddy HHDM admission against the original PMM-derived
zone summary and reservation source, and reachability/permission auditing of
every candidate page-table workspace frame.

The phase preserves the active-root stability precondition, detached-root
ownership, 2 MiB/4 KiB mapping policy, exact Buddy plan parity, RW/NX/supervisor
checks, serial/Debugcon diagnostics and the
`post_candidate_mapping_build` / `post_hhdm_admission` Stack checkpoints. It
returns typed HHDM and candidate-table audit evidence.

Exact-commit CI #231 accepted
`ff6d7d103142d3b46db93bd5d4e63832c03eb2c7`. The complete workflow passed 189
Python regressions, 88 host memory-core tests plus one compile-fail
documentation test, 33 hosted-platform tests, 86 dependency packages with zero
policy failures, strict Rustfmt, freestanding checks, both Clippy jobs, Kernel
build, ELF/W^X, ISO and all nine QEMU profiles. Final Stack headroom ranged
from 48,600 to 49,784 bytes. QEMU diagnostics confirmed detached HHDM
population, 2 MiB lifecycle, full HHDM audit, Buddy admission and candidate
table reachability in all nine profiles.

The phase does not activate the candidate root, write CR3, invalidate TLBs,
change the active page table, claim Buddy zones, commit allocator ownership,
reclaim frames or allocate from the heap. The preceding HHDM alias-policy
audit remains at its caller boundary. K-04D4 read-only activation readiness is
accepted by exact-commit CI #242. Production CR3 activation remains NO-GO.

### Accepted K-04D5 — Detached lifecycle and NX transaction (CI Run `49020361480`)

The prepared refactor extracts the existing PMM-backed detached page-table
ownership/reclaim/reuse check and registered address-space retirement/destruction
check into `detached_lifecycle.rs`. Both functions borrow the original direct-map
view and PMM explicitly, remain non-inlined for stack attribution, and preserve
their original fail-closed serial/Debugcon diagnostics and caller-side Stack
checkpoints.

The feature-gated `buddy_experiment.rs` owns the orchestration call and ordered
reporting for the existing architecture-level Buddy page-table experiment. The
actual page-table construction, active-HHDM alias audit, NX preflight, NX commit,
TLB invalidation and injected rollback implementation remain in
`src/arch/x86_64/buddy_page_table.rs`; they are not duplicated or rewritten by
this extraction. The QEMU-only feature gate, all experiment report fields and
all pre/post Stack checkpoints remain required.

This is a source-organization change only. It does not activate the candidate
root, write CR3, enable interrupts, change the production page table, add heap
allocation, introduce global mutable state, or commit PMM-to-Buddy ownership.
The exact source snapshot at commit
`0bd2b5fae3ba553b0b00ebabc803e905470a07f1` passed CI Run `49020361480`,
including strict Rustfmt, 295 repository regressions, 89 and 90 memory-core
test runs, the compile-fail memory-core Doc Test, Hosted Platform tests,
dependency governance (86 packages, zero policy failures), both Clippy jobs,
Kernel/ELF/W^X/ISO checks and all nine QEMU profiles. The 598 Stack phase
observations recorded 48,712–50,592 bytes of final headroom; runtime telemetry
recorded a 517-frame PMM peak and a 15-frame Buddy peak. Production CR3
activation remains NO-GO.

### Accepted K-04E1 — Typed final handoff preflight (CI Run `49028232128`)

`final_allocator_handoff.rs` extracts the read-only late PMM quiescence audit
and its stable diagnostics, the exact PMM-to-handoff-domain inventory
comparison, and source-derived Buddy plan validation into typed evidence and
fail-closed functions. It preserves the six-bit PMM diagnostic mask, Acquire
loads for Buddy claim-word inspection, frame-size and reservation-count parity,
existing failure markers, and the caller-owned single-use zone-claim lifetime.

Exact source commit
`49d77ee7ea1101d40dbfba8665e2a8e073717e26` passed GitHub Actions Run
`49028232128`: 303 Python regressions; host Memory Core (89 tests plus one
compile-fail Doc Test); telemetry-feature Memory Core (90 tests plus one
compile-fail Doc Test); 33 Hosted Platform tests; dependency governance
(86 packages, zero policy failures); strict Rustfmt; freestanding checks; both
Clippy jobs; Kernel build; ELF/W^X; ISO; and all nine QEMU profiles. The
cross-profile reports recorded a 16,696-byte maximum Bootstrap Stack high-water,
48,584-byte minimum headroom, a 517-frame PMM peak and a 15-frame Buddy peak.
Normal boot continues to report the expected single
`RollbackMechanismNotVerified` activation blocker; production CR3 remains NO-GO.

### Accepted K-04E2 — One-way Buddy commit and post-commit runtime validation (CI Run `49066270803`)

The exact source commit
`e0dcf99cfa87fe8e7980e364528ba03291d10fe7` passed GitHub Actions Run
`49066270803`. The extracted `buddy_commit.rs` phase owns the infallible
prepared-batch commit boundary, post-commit accounting audit, frame
allocation/release probe, multi-order allocation/coalescing stress and
committed-zone inventory. The caller retains the domain and claim-set
lifetimes; capacity-only PMM reconstruction remains outside the one-way phase.

Exact-commit CI passed 312 Python regressions; host Memory Core (89 tests plus
one compile-fail Doc Test); telemetry Memory Core (90 tests plus one
compile-fail Doc Test); 33 Hosted Platform tests; dependency governance
(86 packages, zero policy failures); strict Rustfmt; freestanding checks; both
Clippy jobs; Kernel build; ELF/W^X; ISO; and all nine QEMU profiles.

The cross-profile reports recorded a 16,552-byte maximum Bootstrap Stack
high-water and 48,728-byte minimum headroom. Runtime allocator telemetry
recorded a 517-frame PMM peak, a 15-frame Buddy peak, five peak Buddy blocks
and 59 peak occupied free-block slots. Production CR3 remains NO-GO.

### Accepted K-04E3 — Capacity-only PMM reconstruction and fallback (CI Run `49092878594`)

Exact source commit: `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`.

The reversible capacity-only recovery path is isolated in
`buddy_capacity_fallback.rs`. The ownership-sensitive sequence is explicit:
consume and drop the final zone-claim set; perform the independent post-drop
atomic claim-word audit after the exclusive workspace borrow has ended; then
consume the still-untransferred handoff domain and reconstruct PMM from the
original reservation source and BSS-backed fallback workspace.

The preceding CI Run `49091159629` exposed E0502 because the initial caller
passed both the claim set and an immutable view of its mutably borrowed
claim-word workspace in one call. The accepted correction separates the
consuming claim-set drop from the post-drop audit. No `unsafe`, raw pointers,
weakened checks or changed fallback eligibility were introduced.

Run `49092878594` passed strict Rustfmt, repository metadata/whitespace,
322 Python regressions, host and telemetry Memory Core tests, freestanding
Memory Core checks, Hosted Platform tests, both Clippy jobs, the Kernel
release build, ELF/W^X, ISO and all nine QEMU profiles. Dependency governance
inspected 86 packages with zero policy failures.

All four capacity-fallback profiles proved claim cleanup, exact PMM
reconstruction and a real allocation/release probe with
`pmm_probe=1 committed=0 restored=1`. Non-capacity errors remain fail-closed;
the phase cannot commit Buddy or activate CR3. The measured minimum Bootstrap
Stack headroom was 48,872 bytes, above the 16,384-byte engineering threshold.
Production CR3 activation remains NO-GO.

K-04F1 was accepted on exact source commit
`f74fa73b8d601031d04470b73022cfba5b9f294c` by CI Run `49106054451`.
The run passed 329 Python regressions, strict Rustfmt in both workspaces,
the 86-package dependency license audit with zero policy failures, Memory Core
(89 tests plus one compile-fail Doc Test), telemetry Memory Core (90 tests plus
one compile-fail Doc Test), the freestanding check, 33 Hosted Platform tests,
both Clippy jobs, Kernel release build, ELF/W^X, ISO and all nine QEMU profiles.
The final Bootstrap Stack report recorded 16,248 bytes maximum observed
high-water and 49,032 bytes minimum headroom across nine profiles. The CR3
rollback profile passed its post-resume retention audit and final Stack
watermark; production CR3 activation remains NO-GO with one
`RollbackMechanismNotVerified` blocker.

### K-04F1 — Final Stack watermark and terminal dispatch (accepted; CI Run `49106054451`)

Extract the final Bootstrap Stack audit, final watermark diagnostics, and
feature-specific terminal dispatch into `terminal_checks.rs`. The caller must
invoke this terminal phase only after the optional CR3 rollback profile has
completed its post-resume retention audit.

Preserve the existing order and behavior:
- final Stack canary/high-water audit and fail-closed diagnostic;
- `ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED`;
- the CR3 rollback resumed marker;
- IST and exception fault-injection gates;
- normal boot completion marker and terminal halt.

This extraction must not perform CR3 switching, allocator ownership changes,
PMM restoration, heap allocation or production activation. All nine QEMU
profiles and at least 16,384 bytes of final Stack headroom remain required.

### K-04F2 — Test-only CR3 rollback and post-resume retention audit (accepted; CI Run `49119570605`)

The feature-gated CR3 transition was extracted from the top-level orchestrator
into `cr3_rollback.rs` with a typed `Cr3RollbackInputs` context. The module is
compiled only for `qemu-cr3-rollback-test`. The generic
`post_allocator_pre_transition` Stack checkpoint remains in the unconditional
orchestrator so Normal Boot and the test profile both emit it.

Exact source commit `d8ca3377e953639b5480c11596c438aa84432b6a` passed Run
`49119570605`: 341 Python regressions, both Rustfmt workspaces, the 86-package
license audit, Memory Core and Hosted Platform tests, both Clippy jobs, Kernel
Release Build, ELF/W^X, ISO and all nine QEMU profiles. The CR3 profile resumed
on the original root and emitted a zero post-resume failure mask. All four
capacity-fallback profiles restored PMM and passed allocation/release probes.

The test retains all 512 candidate page-table frames through the terminal halt.
No candidate frame is reclaimed, no PMM ownership is changed, and production
CR3 activation remains NO-GO with the existing
`RollbackMechanismNotVerified` blocker.

### K-04F3 — Post-resume retention-audit extraction (accepted)

Accepted by exact-commit GitHub Actions Run `49147003699` on commit
`74d9eb8ffcb7497d8f3e4f59b3454fb0b4a81341`. The read-only post-IRETQ retention
audit is isolated in `cr3_retention_audit.rs` with a typed immutable context.
The transition module retains responsibility for preconditions, arming the
controlled test rollback, verifying the original-root resume and dispatching
the audit.

All ten failure-mask predicates, candidate root/workspace/frame uniqueness
checks, kernel and active-stack translation/permission checks, PMM accounting,
claim cleanup, interrupt state, per-condition diagnostics and the final
`post_cr3_rollback` Stack checkpoint are preserved. The feature-gated CR3
rollback build and all nine QEMU profiles passed; `failure_mask=0`. The 512
candidate frames remain retained. Production CR3 activation remains NO-GO.

### Remaining K-04 substeps

1. **K-04D1 — Candidate table-pool initialization:** accepted by CI #226.
2. **K-04D2 — Critical mapping inventory:** accepted by CI #228.
3. **K-04D3 — HHDM population and admission:** accepted by CI #231; detached
   HHDM mapping, 2 MiB lifecycle, Buddy admission and candidate-table reachability.
4. **K-04D4 — Activation readiness:** accepted by exact-commit CI #242.
5. **K-04D5 — Detached lifecycle and NX transaction:** accepted at exact
   commit `0bd2b5fae3ba553b0b00ebabc803e905470a07f1`, CI Run `49020361480`.
6. **K-04E1 — Typed final handoff preflight:** accepted at exact commit
   `49d77ee7ea1101d40dbfba8665e2a8e073717e26`, CI Run `49028232128`.
7. **K-04E2 — One-way Buddy commit and post-commit runtime probes:** accepted at
   exact commit `e0dcf99cfa87fe8e7980e364528ba03291d10fe7`, CI Run `49066270803`.
8. **K-04E3 — Capacity-only PMM reconstruction and fallback:** accepted at
   exact commit `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`, CI Run
   `49092878594`.
9. **K-04F1 — Final Stack watermark and terminal dispatch:** accepted at exact
   commit `f74fa73b8d601031d04470b73022cfba5b9f294c`, CI Run `49106054451`.
10. **K-04F2 — Test-only CR3 rollback and post-resume retention audit:** accepted
    at exact commit `d8ca3377e953639b5480c11596c438aa84432b6a`, CI Run
    `49119570605`.
11. **K-04F3 — Post-resume retention-audit extraction:** accepted by exact-commit
    CI Run `49147003699`, commit `74d9eb8ffcb7497d8f3e4f59b3454fb0b4a81341`.
    The read-only `PageTableInspector::for_root` path passed the CR3 rollback
    build, all ten retention predicates and all nine QEMU profiles;
    `failure_mask=0` and minimum Stack headroom was 49,032 bytes.

Every substep is a separate, reviewable source-organization change with no
intended behavior change. Acceptance requires strict Rustfmt, all repository
and host/platform tests, freestanding memory-core checks, both Clippy jobs,
Kernel/ELF/W^X/ISO, all nine QEMU profiles, unchanged ordered serial/debug
markers, ownership/rollback invariants and at least 16,384 bytes final Stack
headroom in every profile. Do not combine this refactor with production CR3
activation, APIC/IRQ enablement, SMP or runtime heap behavior.
