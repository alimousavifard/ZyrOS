# ZyrOS Development Status

**Current development line:** 0.0.29 (in progress; not a stable operating-system release)
**Canonical status sources:** [README](../README.md), [Architecture](ARCHITECTURE.md), [Roadmap](ROADMAP.md), and [GitHub Actions](https://github.com/alimousavifard/ZyrOS/actions).

## Platform and boot

- Kernel: freestanding Rust `no_std` / `no_main`.
- Current test target: x86-64 in QEMU.
- Current boot adapter: Limine.
- The kernel is experimental. It is not a desktop, mobile, or general-purpose operating system.

## Implemented foundations in the source tree

- Validated boot memory-map normalization and a ZyrOS-owned boot information snapshot.
- CPU exception IDT and serial diagnostics.
- Bounded physical-frame allocation with explicit ownership, release, and reuse.
- Read-only inspection of active x86-64 page tables and a bounded inventory of active table frames.
- Construction, independent walking, unmapping, and reclamation of detached page-table hierarchies.
- Address-space lifecycle records and exclusive leases, including two independent detached roots.
- Read-only activation preflight and a linker-defined audit of kernel-image mappings.
- Physical reservation records for kernel image pages, bootstrap stack, boot snapshot storage, active page-table frames, IDT/GDT descriptor tables, optional active TSS, and allocator metadata.
- Reservation-aware physical-frame allocation that excludes the union of reserved ranges and rounds partial-page claims outward.
- Audited admission of unreserved Limine `BootloaderReclaimable` ranges into the PMM, with explicit frame-origin accounting.
- Explicit non-zeroing allocation contract: consumers initialize frames before use; detached page-table construction clears its supplied table frames.

## Important boundaries

- Candidate page-table roots remain detached.
- The kernel does not load a candidate root into CR3, switch address spaces, or invalidate TLB entries.
- The activation preflight is validation only; it is not an activation mechanism and does not establish process isolation.
- Reservation lifetime metadata remains descriptive; 0.0.29 does not delete reservation records. It exposes only unreserved BootloaderReclaimable pages after a complete readiness audit.
- Active page-table frames, current IDT/GDT pages, and an optional active TSS remain reserved. The TSS audit applies the descriptor granularity bit, validates the I/O-map offset, and reserves the fixed TSS plus processor-addressable I/O bitmap bytes. Active LDT state causes reclaim readiness to fail closed.
- `ExecutableAndModules`, ACPI, NVS, reserved, bad-memory, framebuffer, and unknown regions remain unavailable to PMM.
- 0.0.27 passed its exact-commit CI gate on `e30a456` (GitHub Actions #36).
- 0.0.28 passed GitHub Actions, as confirmed by the project maintainer.
- 0.0.29's first QEMU run returned `InvalidLimit` during active TSS inspection. The uploaded logs did not include the raw descriptor words, so the cause (G-bit handling versus a genuinely undersized effective limit) was ambiguous. The current candidate corrects G-bit handling, adds descriptor diagnostics, and fixes out-of-order CI reporting; Rust build, ELF inspection, normal QEMU boot, and controlled-exception QEMU tests remain required on the exact corrected commit before acceptance.

## Not implemented

A general-purpose heap, scheduler, task/process and thread execution, system calls, filesystem, networking stack, graphics system, broad device-driver set, application runtime, and AI agent runtime are not implemented. The long-term AI coordination direction is outside the kernel and must not be required for boot.

## How to verify current status

1. Read the [current roadmap](ROADMAP.md).
2. Inspect the [latest GitHub Actions runs](https://github.com/alimousavifard/ZyrOS/actions).
3. Confirm that the relevant QEMU checks passed on the exact commit being evaluated.
4. Review the [architecture notes](ARCHITECTURE.md) before describing implementation boundaries.
