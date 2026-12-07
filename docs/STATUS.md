# ZyrOS engineering status

**Snapshot date:** 2026-12-07
**Kernel package version:** `0.0.80`
**Status:** experimental development; no stable release

## Validation snapshot

| Evidence | Commit / run | Result |
|---|---|---|
| Last fully passing baseline | CI #138 · `f554f0631d45e1177cc3a04080856b60b3fcd463` | Passed |
| Latest reported run | CI #142 · `7dbbc59905425c8023a5eddeacb41aae2714578e` | Failed in the dedicated CR3 post-resume retention audit |
| Kernel build and ELF checks in #142 | `7dbbc59` | Passed |
| Normal, Exception and IST1 QEMU profiles in #142 | `7dbbc59` | Passed |
| CR3 rollback / IRETQ continuation in #142 | `7dbbc59` | CR3 restore and IRETQ continuation observed; retention audit failed |
| Production CR3 activation | Current | `NO-GO` |

CI #142 produced an ISO and diagnostics even though the final QEMU job failed. Artifact production is not equivalent to a passing boot-test workflow.

## Current source candidate: C1.3.8

This full-source candidate combines repository/documentation cleanup, the MIT OR Apache-2.0 licensing baseline, platform dependency cleanup, and the narrow intermediate-entry Accessed-bit correction. It has passed static repository checks in the preparation environment; exact-commit Rust build and QEMU validation remain pending.

## CI #142 failure diagnosis

The per-condition audit reported:

```text
[CR3-POST-RESUME-CHECKS]
root=1
workspace=1
kernel_translation=0
stack_in_range=1
stack_translation=0
pmm=1
failure_mask=0x0000000000000014
```

The failing bits are:

| Bit | Predicate | Result |
|---:|---|---|
| 2 | Candidate kernel-entry translation | Failed |
| 4 | Candidate stack translation and permissions | Failed |

The root identity, workspace inventory, stack-range check, PMM accounting, Buddy claims, and interrupt-state checks passed.

Both failed translations returned:

```text
constructed page-table entry failed validation
```

The active root still translated the kernel entry and resumed stack correctly. The candidate root had been temporarily active during the test-only CR3 probe.

### Source-level cause and candidate correction

The detached page-table walker required every intermediate entry to equal exactly:

```text
child_physical_address | PRESENT | WRITABLE
```

When the CPU uses a page-table hierarchy, x86 hardware may set the Accessed bit in intermediate paging-structure entries. The candidate root was actually loaded during the rollback probe, so the hardware-maintained Accessed bit can remain set when software inspects the retained hierarchy after `IRETQ`.

The source candidate therefore permits **only** the architecturally hardware-managed Accessed bit on intermediate entries. It continues to reject User, NX, Huge, cache-control, Dirty, Global, and software-reserved bits. This is a narrow validation correction, not a relaxation of page permissions.

The candidate adds a boot contract test for this flag policy. It is not accepted until the exact pushed commit passes the full CI and the CR3 retention audit reports a zero failure mask.

## Implemented foundations

| Area | Current state |
|---|---|
| Boot | Limine-based x86-64 entry, validated boot responses, owned boot snapshot and bootstrap stack |
| CPU | CPUID identity/features/topology discovery |
| Exceptions | CPU exception IDT, serial diagnostics, controlled exception tests |
| Descriptor tables | Kernel-owned GDT, TSS and dedicated Double Fault IST1 |
| Physical memory | Reservation-aware PMM, frame ownership tokens, explicit zeroing and reuse |
| Buddy allocator | Multi-zone, source-derived zone planning, ownership transfer, bounded allocation/free and stress tests |
| Virtual memory | Active page-table inspection and detached page-table construction, mapping, protection, guard and teardown contracts |
| HHDM hardening | Reserved-zone physical alias inventory, transactional NX update, rollback after injected partial update |
| CR3 | Test-only candidate-root switch, controlled `#UD`, old-root restoration and `IRETQ` continuation |
| Platform workspace | Hosted capability, device-protocol, intelligence-profile and model-routing contracts |

These capabilities have bounded test evidence. They do not imply a complete general-purpose operating system.

## Not implemented or not production-ready

- Production Address Space activation and teardown
- SMP, AP startup, remote TLB shootdown and per-CPU state
- Hardware interrupt controller and production timer subsystem
- Kernel heap as a general allocation service
- Kernel threads, scheduler and process lifecycle
- User mode, privilege separation and system-call ABI
- Production IPC
- PCI/device discovery and a general driver framework
- Persistent filesystem, block storage and networking stack
- Graphics, desktop shell and native application runtime
- Intelligence Core runtime, durable memory/context, planner and Agent execution
- Device Fabric discovery, transport, persistent replay protection and distributed execution

## Current release and safety boundary

- Kernel and memory-core code remain freestanding and independent of hosted platform crates.
- The `platform/` workspace is hosted Rust code and is not a Kernel dependency.
- The CR3 transition is a test-only probe. The normal boot path must continue to report `decision=NO-GO` until all production activation prerequisites are independently designed and proven.
- The HHDM NX evidence is scoped to the reserved test zone; it is not a claim of whole-system W^X compliance.
- No SMP, production process-isolation, desktop, mobile, or server-readiness claim is made.


## Remaining repository-level hardening

The cleanup establishes a canonical document set, root provenance notice, SPDX headers and consistent Cargo license metadata. The following items remain open rather than being represented as completed:

- The root Kernel workspace now has a committed `Cargo.lock`. The separate hosted `platform/` workspace does not yet have a generated lockfile; its semver dependency ranges are resolved by CI. Generate and review that lockfile with the pinned toolchain before a stable platform release.
- Formatting commands are documented and `rustfmt`/`clippy` are included in the toolchain setup, but repository-wide formatting and Clippy are not yet CI acceptance gates.
- A third-party dependency license inventory and automated vulnerability/dependency audit are still required before a public stable release.
- No stable release tag, supported hardware matrix, or release artifact-signing process exists yet.
