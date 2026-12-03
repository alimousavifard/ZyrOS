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
- Require physical reservations for the current IDT/GDT pages and, when a
  real TSS is present, its active 64-bit backing pages. Recognize Limine base
  revision 5+ machine state: after verifying the bootloader's revision
  acknowledgement, rely on the specified TR cached base=0/limit=0 state and
  do not infer or dereference a TSS from its GDT slot. A real TSS descriptor
  on older protocol paths still receives effective-limit, I/O-map, mapping,
  and ownership validation.
  A non-null LDTR fails closed.
- Emit TR/GDTR/IDTR and optional real-TSS backing diagnostics to serial output.
- Make QEMU report explicit kernel failure markers before reporting a missing
  later-stage success marker; check the bootstrap-stack marker at its actual
  point in the boot sequence.
- Keep the no-TSS boundary explicit: current exception gates use IST=0,
  RFLAGS.IF is verified clear, and the kernel remains CPL0 with no user-mode
  transition. The active bootloader GDT remains reserved until replaced.
  Before any privilege-level transition or non-zero IST use, ZyrOS must install
  and own a valid GDT/TSS and inventory its RSP0/IST backing.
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

No reservation record is deleted. Active page-table frames and IDT/GDT pages
remain reserved. A real active TSS backing range is reserved when present; the
Limine base-revision-5 no-TSS state has no TSS backing range to reserve. Active
LDT state is unsupported and blocks the reclaim transition. `ExecutableAndModules`, ACPI, NVS, reserved, bad-memory,
framebuffer, and unknown regions remain non-allocatable. No active page-table
entry is changed, CR3 is not written, no TLB invalidation occurs, and no AP is
started. W^X enforcement for the kernel-owned active direct map remains a later
address-space milestone.

## Validation status

The uploaded QEMU diagnostics provide the raw active descriptor:

```text
TR=0x38
GDTR.base=0xffff8000000193f8
GDTR.limit=0x47
TSS descriptor low=0x00008b0000000000
TSS descriptor high=0x0000000000000000
```

The descriptor is a busy 64-bit TSS descriptor, but its base and effective
limit are both zero. This is not a malformed TSS for this boot path: Limine's
official x86-64 machine-state contract for base revision 5 or newer explicitly
loads TR with base 0 and limit 0 and states that no TSS is present. The log
also reports base revision 5. The prior implementation incorrectly treated
that protocol-defined state as a real TSS and rejected its zero effective
limit before any TSS backing memory or I/O-map field was read.

The correction verifies that Limine actually acknowledged base revision 5 or
newer and then follows the protocol's machine-state guarantee directly: TR is
loaded with cached base=0 and limit=0, and no TSS is present. It does not infer
a TSS from the GDT slot or dereference a TSS at address zero. The active GDT
pages remain reserved until they are replaced. The descriptor decoder retains
strict validation for any future boot path that supplies a real TSS. The current IDT uses IST=0, maskable
interrupts remain disabled, and no CPL3 transition is implemented. A future
privilege/IST path must install a ZyrOS-owned GDT/TSS first.

Pending: Rust build, ELF inspection, normal QEMU boot, and controlled-exception
QEMU execution must pass in GitHub Actions on the exact corrected commit.
