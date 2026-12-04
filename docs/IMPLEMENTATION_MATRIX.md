# ZyrOS implementation matrix

**Source baseline:** maintainer-confirmed 0.0.63 commit `6455fb6`
**Current candidate:** 0.0.64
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
| Physical frame allocator | Reservation-aware `PhysicalFrameAllocator` with explicit move-only frame tokens, bounded release/reuse, explicit zero-fill through the HHDM, and a read-only accounting snapshot. | Boot-integrated; 0.0.64 CI pending | Snapshot checks `issued = allocated + reusable` and token quiescence only; it does not prove mappings, aliases, or DMA references are gone. Allocations are not automatically zeroed. |
| Buddy allocator | Fixed-capacity Buddy zones, multi-zone manager, constrained allocation, and token-routed release. | Host-tested contract | Not connected to the active boot PMM. |
| Zone planner | Converts the active PMM map and reservation ledger into an allocation-free summary of aligned power-of-two zone plans; boot compares its frame total with the PMM. | Boot-integrated; QEMU-tested in accepted 0.0.63 | Summary only: no Buddy zones are constructed, no ownership is transferred, and the PMM remains active. |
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


## 0.0.64 candidate boundary

The new `PhysicalFrameAccounting` snapshot is a read-only consistency and
token-quiescence audit. It is not a physical-memory handoff. A future
transactional adapter must still account for external mappings and aliases,
shared-frame references, DMA/device quiescence, reservation continuity, Buddy
metadata backing, rollback, and the exclusive physical-domain claim before
any allocator replacement is considered.
