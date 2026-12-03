# ZyrOS 0.0.29 — Bootloader memory lifecycle

## Goal

Admit only bootloader-reclaimable RAM that is no longer referenced by the
current boot path, while preserving every active hardware and kernel dependency.

## Changes

- Add a distinct `ReclaimedBootloader` memory-region classification.
- Add an evidence-gated `BootloaderReclaimMap` that converts only Limine
  `BootloaderReclaimable` entries after map, reservation, and readiness checks.
- Verify that every active page-table frame has an exact reservation and a
  supervisor HHDM translation.
- Verify HHDM coverage is supervisor-only and writable for every usable and
  bootloader-reclaimable region before reclaimed frames can be allocated.
- Require physical reservations for the current IDT/GDT pages and, when TR is
  loaded, the active 64-bit TSS backing pages. A non-null LDTR fails closed.
- Keep the TSS stack-pointer boundary explicit: current exception gates use
  IST=0, RFLAGS.IF is verified clear, and user-mode transitions are not
  implemented. The TSS data remains reserved; future privilege/IST paths must
  inventory or replace their stack backing before they are enabled.
- Require kernel image, bootstrap stack, boot snapshot, active page tables,
  descriptor tables, and allocator metadata reservation categories.
- Reject unknown-owner reservations intersecting bootloader-reclaimable memory.
- Make the PMM allocate from original `Usable` plus verified
  `ReclaimedBootloader` regions, excluding the union of active reservations.
- Report original usable frames, reclaimed bootloader frames, and reserved
  bootloader frames separately.
- Keep allocation content semantics explicit: PMM frames are not automatically
  zeroed; consumers must initialize them, and the detached page-table builder
  clears all supplied table frames before use.
- Add synthetic selective-reclaim tests and normal/controlled-exception QEMU
  acceptance markers.

## Safety boundary

No reservation record is deleted. Active page-table frames, IDT/GDT pages, and
an active TSS remain reserved. Active LDT state is unsupported and blocks the
reclaim transition. `ExecutableAndModules`, ACPI, NVS, reserved, bad-memory,
framebuffer, and unknown regions remain non-allocatable. No active page-table
entry is changed, CR3 is not written, no TLB invalidation occurs, and no AP is
started. W^X enforcement for the kernel-owned active direct map remains a later
address-space milestone.

## Validation status

Pending: Rust build, ELF inspection, normal QEMU boot, and controlled-exception
QEMU execution must pass in GitHub Actions on the exact pushed 0.0.29 commit.
