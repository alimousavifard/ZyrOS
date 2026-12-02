# ZyrOS — Architecture Notes (0.0.4)

## Current milestone

The kernel boots through Limine on x86-64, validates the Limine memory map,
installs an IDT for CPU exception vectors 0-31, and provides a minimal
monotonic physical frame allocator.

## What exists now

- A freestanding `no_std`, `no_main` Rust kernel.
- Limine protocol markers and base revision 5.
- A linker script with separate page-aligned ELF load segments; the Limine
  request page is writable so the bootloader can populate response pointers
  without sharing a page with executable code.
- A minimal 16550-compatible COM1 serial writer.
- A QEMU debug-console marker for early boot diagnostics.
- A minimal Limine memory-map request and response definition.
- An allocation-free `MemoryMapView` that validates the response pointer, entry
  array, entry pointers, lengths, address overflow, ordering, and required
  alignment for usable/reclaimable entries.
- A minimal IDT with 32 exception gates. Gate selectors use the active CS value;
  ZyrOS does not install a new GDT in this milestone.
- Assembly exception stubs normalize error-code and no-error-code stack layouts
  before calling a non-returning Rust diagnostic handler.
- A separate `qemu-exception-test` build that deliberately triggers `INT3`
  (vector 3); the normal kernel does not deliberately raise exceptions.
- A small physical frame allocator that walks the validated memory map without
  heap allocation or a metadata bitmap.
- A QEMU smoke test that allocates three distinct, page-aligned physical frames.

## Physical frame allocator constraints

- Only `LIMINE_MEMMAP_USABLE` entries are eligible.
- Limine guarantees usable entries are 4 KiB aligned and do not overlap any
  other memory-map entry. The allocator relies on that protocol guarantee.
- Physical page zero is skipped even if a future Limine base revision reports
  it as usable.
- Bootloader-reclaimable, ACPI-reclaimable, ACPI NVS, reserved, bad memory,
  executable/modules, framebuffer, reserved-mapped, and unknown entries remain
  unavailable.
- The allocator is monotonic in this milestone: it has no free operation.
- It returns physical addresses only. It does not dereference, map, or clear
  allocated frames.
- The allocator borrows the validated `MemoryMapView`; no bootloader memory is
  reclaimed or overwritten.

## What does not exist yet

- No physical frame deallocation or reuse.
- No physical-to-virtual mapping facility owned by ZyrOS.
- No page-table creation or virtual memory manager owned by ZyrOS.
- No heap allocator.
- No scheduler, processes, threads, or system calls.
- No external IRQ routing, APIC/PIC setup, interrupt controller driver, or
  general-purpose interrupt subsystem.
- No device discovery or general-purpose drivers.
- No filesystem, networking, graphics, user interface, or application runtime.
- No AI service or agent runtime.

The bootloader still provides the initial execution environment, including
long mode, initial page tables, a bootstrap stack, and the active GDT. ZyrOS
reads the active CS selector for IDT gates and does not replace the GDT yet.

## Design constraints

1. Keep the boot path short and deterministic.
2. Keep the kernel small; do not add features before a milestone requires them.
3. Validate bootloader-provided structures before using them.
4. Keep future services outside the kernel wherever practical.
5. Do not make boot or basic operation depend on the network, `zyros.ir`, or an
   AI model.
6. Add abstractions only when a second implementation or real requirement needs
   them.

## Portability strategy

The first target remains x86-64 in QEMU. Future ports will be separate
architecture backends (for example AArch64), not assumptions scattered
throughout generic kernel code. A single binary is not expected to run on
incompatible CPU instruction sets.
