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
| A3 | Reproducible hosted platform workspace | In progress | CI #152 includes and uses the separate platform lockfile with `--locked`; verify it is committed with `git ls-files --error-unmatch platform/Cargo.lock` |
| A4 | Automated source quality gates | In progress | Strict Rustfmt and both Clippy commands pass CI #152; review remaining warnings before adopting `-D warnings` |
| A5 | Dependency and release governance | In progress | CI #152 audits 86 packages with zero policy failures; advisory review, supported hardware matrix, release tags and artifact signing remain open |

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
Implementation is not yet accepted.

Required sequence:
1. **B2.0A — RSDP handoff:** Limine RSDP request, HHDM-to-physical conversion,
   ACPI-region validation, RSDP checksum/length validation and pointer-free
   boot snapshot. **Accepted by exact-commit CI #157**.
2. **B2.0B.1 — Root-table catalog:** validate the selected RSDT/XSDT signature,
   length, entry geometry and whole-table checksum; capture a bounded
   pointer-free catalog of physical table addresses. C1.3.18 candidate; CI
   pending.
3. **B2.0B.2 — MADT/FADT:** validate referenced SDT headers/checksums and parse
   bounded MADT/FADT records into immutable snapshots.
4. **B2.0C — PAT/MMIO:** inspect active PAT, add audited UC 4 KiB device
   mappings and cache-alias checks. Do not reuse ordinary-RAM mapping APIs.
5. **B2.1 — IRQ and xAPIC:** IRQ vector map, normalized assembly entry, xAPIC
   register access, IOAPIC discovery/masking and PIC/LINT masking.
6. **B2.2 — Hardware timer:** PM-timer/PIT calibration and one-shot Local APIC
   timer handler.
7. **B2.3 — QEMU proof:** dedicated candidate-root timer test, bounded IF
   window, one tick, one EOI, timer shutdown, CR3 rollback and zero-mask
   retention audit.
8. **B2.4 — External routes:** individually enabled IOAPIC routes with
   source-specific tests and recovery.

### B2.0A — RSDP handoff accepted

Exact-commit GitHub Actions #157 passed on commit
`43679d16e90dd195226d8db9395ed06dd918238e`. The Normal QEMU profile discovered
an ACPI 1.0 RSDP and accepted its unaligned RSDT physical address at
`0x0ffe230e`. All five QEMU profiles passed. The accepted boundary does not yet
validate the RSDT/XSDT checksum or parse child tables.

### B2.0B.1 — Root-table catalog candidate

C1.3.18 adds bounded RSDT/XSDT parsing and a pointer-free entry catalog. It is
not accepted until exact-commit CI proves the actual Normal-profile root-table
signature, length, checksum, entry geometry and snapshot marker.


Normal boot must keep maskable interrupts disabled until the complete controller,
IDT, stack, routing and recovery contracts are independently validated.
Production CR3 remains `NO-GO`; the test-only candidate-root path is not a
production activation mechanism.

Kernel threads (B3) precede the scheduler (B4). A timer interrupt alone does
not establish safe preemption or scheduling.
