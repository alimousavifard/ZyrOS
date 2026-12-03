# ZyrOS Development Status

**Current development line:** 0.0.28 (in progress; not a stable operating-system release)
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
- Physical reservation records for kernel image pages, bootstrap stack, boot snapshot storage, active page-table frames, IDT/GDT descriptor tables, and allocator metadata.
- Reservation-aware physical-frame allocation that excludes the union of reserved ranges and rounds partial-page claims outward.

## Important boundaries

- Candidate page-table roots remain detached.
- The kernel does not load a candidate root into CR3, switch address spaces, or invalidate TLB entries.
- The activation preflight is validation only; it is not an activation mechanism and does not establish process isolation.
- Reservation lifetime metadata is descriptive only in 0.0.28; no reservation-release or bootloader-memory-reclamation path is implemented.
- Bootloader-reclaimable memory remains unavailable to the physical frame allocator.
- 0.0.27 passed its exact-commit CI gate on `e30a456` (GitHub Actions #36).
- 0.0.28 remains an unvalidated development candidate until Rust build, ELF inspection, normal QEMU boot, and controlled-exception QEMU tests pass on its exact pushed commit.

## Not implemented

A general-purpose heap, scheduler, task/process and thread execution, system calls, filesystem, networking stack, graphics system, broad device-driver set, application runtime, and AI agent runtime are not implemented. The long-term AI coordination direction is outside the kernel and must not be required for boot.

## How to verify current status

1. Read the [current roadmap](ROADMAP.md).
2. Inspect the [latest GitHub Actions runs](https://github.com/alimousavifard/ZyrOS/actions).
3. Confirm that the relevant QEMU checks passed on the exact commit being evaluated.
4. Review the [architecture notes](ARCHITECTURE.md) before describing implementation boundaries.
