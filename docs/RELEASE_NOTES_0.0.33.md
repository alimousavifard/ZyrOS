# ZyrOS 0.0.33 — Kernel-owned GDT/TSS and Double Fault IST1 (accepted)

## Purpose

Replace the Limine entry-time no-TSS runtime assumption with a kernel-owned
Global Descriptor Table and Task State Segment, then establish and test an
independent IST1 stack for Double Fault entry.

## Implemented

- Install an IST0-only bootstrap IDT before changing GDTR so ordinary
  exception reporting remains available during the descriptor handoff.
- Copy the active Limine GDT to a 16-byte-aligned kernel-owned table. Preserve
  active CS/SS descriptors and selector indices; clear an obsolete in-table
  Limine TR slot when present so it cannot outlive bootloader-memory reclaim.
- Append a 16-byte 64-bit available-TSS descriptor after the copied entries.
- Reload CS through a far return, load the new TSS selector with LTR, then
  reload the final IDT with the Double Fault IST1 gate.
- Initialize the fixed 104-byte TSS with RSP0 at the ZyrOS bootstrap stack top,
  IST1 at the top of a dedicated 16 KiB stack, and no I/O bitmap.
- Assign IST1 to the architectural Double Fault IDT gate.
- Before installing the final IST1 IDT, audit the active IDT/GDT/TSS/IST1
  backing pages as supervisor RW/NX.
- Audit the live GDT/TSS contract and every candidate mapping page touched by
  the IST1 stack.
- Add a separate `qemu-ist-test` build that routes INT3 through IST1 and
  verifies the saved exception frame lies within the dedicated stack.
- Keep normal boot's detached candidate CR3 inactive; keep external interrupts
  disabled and do not enter CPL3.

## CI acceptance gate

The maintainer confirmed that the exact pushed commit passed the complete GitHub
Actions workflow: normal Rust build, ELF inspection, normal QEMU boot, controlled
exception test, dedicated IST1 stack-switch test, and CR3 rollback test.

## Explicit limitations

The INT3 test exercises the IST stack-switch mechanism but does not deliberately
induce a Double Fault. It does not prove recovery from Double Fault/triple fault,
external IRQ handling, SMP/TLB shootdown, CPL3, scheduler operation, or
production address-space activation.
