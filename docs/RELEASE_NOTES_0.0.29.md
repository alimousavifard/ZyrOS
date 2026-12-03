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
  loaded, the active 64-bit TSS backing pages. Decode the TSS descriptor's
  effective limit using the descriptor granularity bit instead of rejecting
  G=1, validate the fixed TSS I/O-map offset, and reserve the fixed 104-byte
  TSS plus the 8,192-byte I/O bitmap and a conservative 8-byte guard word,
  bounded by the effective descriptor limit. A non-null LDTR fails closed.
- Emit TR/GDTR/IDTR and decoded TSS backing diagnostics to serial output.
- Make QEMU report explicit kernel failure markers before reporting a missing
  later-stage success marker; check the bootstrap-stack marker at its actual
  point in the boot sequence.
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

The first QEMU run reached the active TSS audit and returned `InvalidLimit`.
The original error path could mean either that the descriptor had G=1 (which
the decoder incorrectly rejected) or that its effective limit was genuinely
smaller than the required 104-byte TSS. The uploaded logs did not contain the
raw descriptor words, so they cannot distinguish those cases. The follow-up
applies the descriptor's effective-limit semantics and logs TR/GDTR/IDTR plus
the raw descriptor words. A genuinely undersized descriptor still fails
closed. The QEMU harness also checked the later bootstrap-stack success marker
too early; failure reporting and stack-marker ordering are corrected.

Pending: Rust build, ELF inspection, normal QEMU boot, and controlled-exception
QEMU execution must pass in GitHub Actions on the exact corrected 0.0.29 commit.
