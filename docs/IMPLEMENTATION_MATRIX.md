# ZyrOS implementation matrix

**Source baseline:** maintainer-confirmed 0.0.70 commit `018141e`
**Current candidate:** 0.0.72
**Purpose:** distinguish implementation in source from integration and validation
level. A type, API, or unit test does not by itself mean a capability is active
in the normal kernel boot path.

## Status definitions

| Status | Meaning |
|---|---|
| **Boot-integrated** | The normal kernel boot path initializes or uses the capability. |
| **QEMU-tested / detached** | The capability is exercised in QEMU, but its candidate resources remain detached from the active machine state. |
| **Host-tested contract** | Portable behavior is implemented and tested on the host; no hardware backend or normal boot integration is implied. |
| **Test-only** | A dedicated test build or controlled probe exercises a limited transition; it is not the normal runtime path. |
| **Not implemented** | No implementation is present in the current source baseline. |

## Kernel and boot

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| Boot protocol | Limine x86-64 adapter validates memory-map and HHDM responses. | Boot-integrated | Limine is the current development adapter, not a permanent portability commitment. |
| Boot information | Normalized regions and HHDM offset copied into a ZyrOS-owned snapshot; consumed Limine response pointers are cleared. | Boot-integrated; QEMU-tested | Snapshot capacity and protocol validation remain bounded. |
| Bootstrap stack | Assembly entry trampoline switches to a ZyrOS-owned 64 KiB stack before Rust entry. | Boot-integrated; QEMU-tested | Stack watermark/canary checks cover the current bootstrap path. |
| CPU discovery | Read-only CPUID identity, features, and topology capture. | Boot-integrated; QEMU-tested | APIC/x2APIC are not initialized and secondary processors are not started. |
| Exceptions | IDT for vectors 0–31, serial diagnostics, kernel-owned GDT/TSS, Double Fault IST1. | Boot-integrated; QEMU-tested | External interrupts remain disabled; this is not a complete interrupt subsystem. |

## Memory management

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| Physical frame allocator | Reservation-aware `PhysicalFrameAllocator` with explicit move-only frame tokens, bounded release/reuse, explicit zero-fill through the HHDM, read-only accounting, and a checked PMM-to-domain handoff API. | Boot-integrated; 0.0.64 accounting accepted; 0.0.65 handoff accepted; 0.0.66 plan validation accepted; 0.0.67 exclusive Buddy claims accepted; 0.0.68 multi-zone manager accepted | The handoff rejects inconsistent accounting or live PMM tokens and returns the original allocator on failure. Its unsafe caller must separately prove mappings, aliases, shared references, and DMA/device users are gone. The normal boot path still uses PMM. Allocations are not automatically zeroed. |
| Buddy allocator | Fixed-capacity Buddy zones, domain-bound claims, multi-zone global best-fit allocation, token-routed release, per-zone metadata audit, overflow-checked aggregate audit, and order-zero frame-token adapter. | Host-tested contract; QEMU synthetic contract; 0.0.69 accepted #90; 0.0.70 accepted #91; 0.0.71 common backend contract candidate | The manager is not connected to normal boot allocations. The audit requires exclusive access and is not synchronization. Synthetic QEMU ranges are never mapped or dereferenced. The frame token exposes physical metadata only; mapping, zeroing, pinning, TLB maintenance, DMA coherency, and external device quiescence remain separate responsibilities. |
| Zone planner | Converts the PMM map and reservation ledger into aligned power-of-two plans; validates the exact ordered plan set and PMM frame inventory after handoff; offers a domain-bound claim set with atomic per-plan duplicate rejection. | Boot-integrated summary; 0.0.66 plan validation accepted; 0.0.67 exclusive claims accepted | `MemoryZonePlan` remains descriptive and copyable. Duplicate construction is prevented only through the validated claim API; direct use of the unsafe constructor remains the caller's responsibility. External CPU/device quiescence remains an unsafe handoff precondition; normal boot does not activate Buddy. |
| Physical-frame backend contract | Static `PhysicalFrameBackend` interface with associated move-only tokens and errors; common frame accounting; implementations for PMM and detached claimed Buddy. | Candidate source; generic host and QEMU synthetic tests added; exact-commit CI pending | Does not switch the active boot allocator, provide synchronization, map or zero frames, maintain TLBs, or establish DMA/device quiescence. Backend access remains exclusive. |
| Kernel frame provider | `KernelFrameProvider<B>` wraps any `PhysicalFrameBackend`; validates accounting and frame geometry; routes release through the issuing backend; exposes explicit unsafe HHDM zero-fill. | 0.0.72 candidate; QEMU PMM/HHDM contract added | Page-table workspace and reclamation remain PMM-specific; Buddy HHDM coverage is not proven; no normal-boot Buddy activation, CR3 switch, TLB shootdown, or SMP synchronization. |
| Page-table inspection | Read-only inspection and translation of the active x86-64 page-table hierarchy. | Boot-integrated; QEMU-tested | Inspection does not modify active mappings. |
| Detached page tables | Candidate hierarchy construction, mapping, independent walking, permission checks, guard markers, unmapping, and empty-table reclamation. | QEMU-tested / detached | Normal boot does not load the candidate root into CR3. |
| Address-space registry | Bounded lifecycle records, mapping/guard/branch accounting, leases, and detached destruction flows. | QEMU-tested contract | Does not establish process isolation or own all mapped data frames. |
| CR3 transition | Controlled candidate-root switch followed by exception-triggered rollback in a dedicated build. | Test-only | Not enabled in normal boot; not a production activation path. |
| TLB management | Capability-gated local invalidation planning and execution. | QEMU-tested | No remote TLB shootdown or SMP synchronization. |

## DMA and device access

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| DMA placement constraints | Physical alignment, address ceilings, boundary, and maximum-size constraints for Buddy allocations. | Host-tested contract | No pinning, bus translation, or device programming. |
| DMA ownership lifecycle | CPU/device ownership tokens and explicit completion contract. | Host-tested contract | Driver assertions do not independently prove hardware quiescence. |
| DMA platform mapping | Distinct physical and bus address domains; map/sync/unmap platform contract with failure recovery. | Host-tested contract | No IOMMU or architecture-specific mapping implementation. |
| DMA lifecycle state | `Mapped`, `DeviceReady`, `InFlight`, `DeviceComplete`, and `CpuVisible` checked transitions. | Host-tested contract | No physical DMA engine, cache-maintenance backend, or real device driver. |
| PCI/device model | No production device discovery or driver framework is present. | Not implemented | A first driver should be introduced only after memory and interrupt contracts are ready. |

## Execution and system services

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| Heap allocator | No general-purpose kernel heap. | Not implemented | Current memory primitives are bounded and allocation-free. |
| Scheduler / threads | No scheduler, context switching, or kernel-thread runtime. | Not implemented | Single-CPU boot smoke tests only. |
| Processes / user mode | No process model, CPL3 transition, or user address-space isolation. | Not implemented | Detached address-space APIs are not process isolation. |
| System calls / IPC | No syscall ABI or inter-process communication layer. | Not implemented | Requires an execution and privilege model first. |
| Storage / filesystem | No block driver or filesystem implementation. | Not implemented | VirtIO Block is a possible future integration target, not present functionality. |
| Networking | No network driver or network stack. | Not implemented | Product/control-plane networking remains outside the kernel until implemented. |
| Graphics / desktop | No graphics stack or desktop environment. | Not implemented | ZyrOS is not currently a desktop/mobile operating system. |

## Immediate engineering gates

1. Keep the active PMM and Buddy allocator as separate implementations until a
   reviewed transactional adapter and parity tests prove ownership, reservation,
   rollback, outstanding-token, metadata-backing, and release semantics. The
   0.0.63 boot audit proves inventory parity only; it is not an ownership handoff.
2. Complete a production-grade Address Space activation design before normal
   boot changes CR3. Include kernel mapping coverage, exception rollback,
   TLB behavior, and a clear single-CPU/SMP contract.
3. Add interrupt-controller and timer foundations before introducing a
   scheduler or claiming multi-processor support.
4. Add a hardware-backed DMA implementation only with a concrete device,
   cache-coherency rules, bus-address handling, and teardown tests.
5. Keep product readiness claims separate from kernel research milestones.


## 0.0.64 accepted boundary

`PhysicalFrameAccounting` is a read-only consistency and PMM-token-quiescence
audit. GitHub Actions #84 passed on commit `b856677` and produced the 0.0.64 ISO
and boot diagnostics. The snapshot itself is not an ownership-transfer token.

## 0.0.65 accepted boundary

The unsafe `PhysicalFrameAllocator::into_handoff_domain` operation consumes a
PMM only when accounting is consistent and no PMM-issued frame tokens remain
outstanding. Failure returns the original allocator for recovery. Success moves
the one-shot domain claim, memory-map source, reservation source, and frame size
into `PhysicalMemoryHandoffDomain`, which can regenerate zone plans or return
its parts for PMM reconstruction. Host integration tests exercise plan parity
and a sequential PMM-to-domain-to-Buddy test using synthetic, never-mapped
ranges. GitHub Actions #85 passed on commit `6b51683`.

This is not yet a production Buddy handoff. External mappings, direct-map
aliases, shared-frame references, DMA/device quiescence, metadata backing, and
single-use zone-plan consumption remain explicit safety obligations. The normal
boot path continues to use the PMM; Buddy is not activated there.


## 0.0.66 accepted boundary

The accepted 0.0.66 milestone validates the complete ordered Buddy plan slice
against the exact source map and reservation ledger retained by the PMM handoff
domain, then checks that its frame inventory matches the PMM accounting total.
It distinguishes a wrong descriptor, a wrong plan count, and an accounting
mismatch. GitHub Actions #86 passed on commit `5e86916` and produced the 0.0.66
ISO and boot diagnostics. Validation itself remains read-only and does not
prevent duplicate plan consumption. The normal boot path remains PMM-backed.

## 0.0.67 accepted boundary

The candidate adds one active claim set per handoff domain, a caller-owned
atomic claim bitset, move-only per-plan claims, and a `ClaimedBuddyAllocator`
wrapper. The API rejects duplicate claims, validates plans before claiming,
releases a claim when Buddy construction fails, and commits the one-shot domain
owner after successful construction. PMM rollback is refused after commitment.
This candidate does not yet build a multi-zone claimed manager or activate Buddy
in normal boot. External mappings, aliases, shared references, DMA activity, and
device accesses remain obligations of the unsafe PMM-to-domain handoff caller.


## 0.0.69 accepted boundary

The accepted Buddy audits are read-only diagnostic operations. They do not make
the manager thread-safe, activate Buddy in normal boot, perform DMA
synchronization, or prove that mappings and device references have been retired.
The QEMU test uses a synthetic map and never dereferences physical addresses.
GitHub Actions #90 passed on commit `57e06e0` and produced the 0.0.69 ISO plus
boot diagnostics, per maintainer-provided result.


## 0.0.71 candidate boundary

`PhysicalFrameBackend` is a static frame-granular contract implemented by the
reservation-aware PMM and the detached claimed multi-zone Buddy manager. Its
associated token and error types preserve backend-specific ownership; failed
release errors return the original token. The normalized accounting snapshot
compares frame size, total inventory, live allocations, and immediately
available frames. PMM availability includes never-issued and reusable frames;
Buddy availability is its free-frame count. Host and QEMU contract tests run
the same generic allocate/audit/release flow against both backends using
synthetic ranges for QEMU. The normal boot allocator remains PMM. The interface
is not synchronization and does not map, zero, pin, or dereference frames,
maintain TLBs, establish DMA coherency, or prove external device quiescence.
Exact-commit CI for 0.0.71 remains pending.


## 0.0.72 candidate boundary

The generic kernel frame provider is an adapter over the already-tested backend
contract. The QEMU test exercises one real PMM frame through the active HHDM and
verifies accounting restoration. The generalized `FrameWindow` borrows the
backend-specific token exclusively while the window is alive. Zero-fill remains
unsafe and requires the caller to prove HHDM coverage, matching physical-domain
identity, token provenance, and the absence of concurrent aliases or device use.

This candidate does not yet generalize `DetachedPageTable` or
`RegisteredAddressSpace`: their table-frame workspace and reclamation still
use PMM `PhysicalFrame` tokens. Buddy remains detached and is not assumed to
be covered by the active HHDM. Exact-commit CI acceptance is pending.
