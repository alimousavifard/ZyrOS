# ZyrOS Development Status

**Current development line:** 0.0.17 (experimental, not a stable operating-system release)  
**Canonical status source:** [README](../README.md), [Architecture](ARCHITECTURE.md), [Roadmap](ROADMAP.md), and [GitHub Actions](https://github.com/alimousavifard/ZyrOS/actions).

## Platform and boot

- Kernel: freestanding Rust `no_std` / `no_main`.
- Current test target: x86-64 in QEMU.
- Current boot adapter: Limine.
- The kernel is experimental. It is not a desktop, mobile, or general-purpose operating system.

## Implemented foundations

- Validated boot memory-map normalization and ZyrOS-owned memory-region contracts.
- CPU exception IDT and serial diagnostics.
- Bounded physical-frame allocation with explicit ownership, release, and reuse.
- Read-only inspection of active x86-64 page tables.
- Construction, independent walking, unmapping, and reclamation of detached page-table hierarchies.
- Address-space lifecycle records and exclusive leases, including two independent detached roots.
- A read-only activation preflight that snapshots processor state, captures IDTR/GDTR, and checks selected critical mappings and permissions.

## Important boundaries

- Candidate page-table roots remain detached.
- The kernel does not load a candidate root into CR3, switch address spaces, or invalidate TLB entries.
- The activation preflight is validation only; it is not an activation mechanism and does not establish process isolation.
- The 0.0.17 roadmap still has the normal-boot and controlled-exception QEMU test gate unchecked.
- A passing CI run on the exact pushed commit is required before a roadmap milestone is marked complete.

## Not implemented

A general-purpose heap, scheduler, task/process and thread execution, system calls, filesystem, networking stack, graphics system, broad device-driver set, application runtime, and AI agent runtime are not implemented. The long-term AI coordination direction is outside the kernel and must not be required for boot.

## How to verify current status

1. Read the [current roadmap](ROADMAP.md).
2. Inspect the [latest GitHub Actions runs](https://github.com/alimousavifard/ZyrOS/actions).
3. Confirm that the relevant QEMU checks passed on the exact commit being evaluated.
4. Review the [architecture notes](ARCHITECTURE.md) before describing implementation boundaries.
