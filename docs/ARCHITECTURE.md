# ZyrOS — Architecture Notes (0.0.5)

## Current milestone

The kernel boots through a Limine boot adapter on the x86-64 QEMU development
target. The adapter validates the bootloader memory map and translates it into
ZyrOS-owned memory-region values. The memory core and physical frame allocator
consume only the ZyrOS memory-region interface.

## What exists now

- A freestanding `no_std`, `no_main` Rust kernel.
- Limine protocol markers and base revision 5, isolated in the boot layer.
- A linker script with separate page-aligned ELF load segments; the Limine
  request page is writable so the bootloader can populate response pointers
  without sharing a page with executable code.
- A minimal 16550-compatible COM1 serial writer in the x86-64 backend.
- A QEMU debug-console marker for early boot diagnostics.
- A Limine-specific boot adapter that validates the response pointer, entry
  array, entry pointers, lengths, address overflow, ordering, and Limine's
  alignment requirements for usable/reclaimable entries.
- ZyrOS-owned `MemoryRegion`, `MemoryRegionKind`, and `MemoryRegionSource`
  definitions in the platform-neutral memory core.
- Translation of Limine numeric region types into ZyrOS-owned region kinds.
  Unknown source-specific values are preserved as `Unknown(value)` and are
  never considered allocatable.
- A minimal IDT with 32 exception gates. Gate selectors use the active CS
  value; ZyrOS does not install a new GDT in this milestone.
- Assembly exception stubs normalize error-code and no-error-code stack layouts
  before calling a non-returning Rust diagnostic handler.
- A separate `qemu-exception-test` build that deliberately triggers `INT3`
  (vector 3); the normal kernel does not deliberately raise exceptions.
- A physical frame allocator that depends only on `MemoryRegionSource` and a
  supplied `FrameSize`; it does not import boot-protocol or CPU-specific types.
- A QEMU smoke test that allocates three distinct, aligned physical frames.

## Memory boundary

The memory core has one deliberately small input contract:

```rust
pub trait MemoryRegionSource {
    fn region_count(&self) -> usize;
    fn region_at(&self, index: usize) -> Option<MemoryRegion>;
}
```

A boot adapter or another future source can implement this contract. The
current Limine adapter is one implementation, not part of the memory core.

The architecture backend supplies the frame granularity. The current x86-64
backend uses 4 KiB base frames. A future architecture may select a different
supported granularity without changing the memory-region model or the allocator
algorithm.

This milestone does not introduce a generic plugin system, a universal HAL,
or a new boot framework. It establishes only the boundary required to keep
current memory logic independent from Limine and x86-64 page-size assumptions.

## Physical frame allocator constraints

- Only regions normalized as `MemoryRegionKind::Usable` are eligible.
- Physical address zero is skipped.
- Region starts are rounded up and region ends down to the supplied frame size.
- Bootloader-reclaimable, ACPI-reclaimable, ACPI NVS, reserved, bad memory,
  executable/modules, framebuffer, reserved-mapped, and unknown regions remain
  unavailable.
- The allocator is monotonic in this milestone: it has no free operation.
- It returns physical addresses only. It does not dereference, map, or clear
  allocated frames.
- The allocator borrows the memory-region source; it does not reclaim or
  overwrite bootloader-owned structures.

## What does not exist yet

- Physical frame deallocation or reuse.
- A ZyrOS-owned physical-to-virtual mapping facility.
- Page-table creation or a virtual memory manager owned by ZyrOS.
- A heap allocator.
- A scheduler, processes, threads, or system calls.
- External IRQ routing, APIC/PIC setup, interrupt-controller drivers, or a
  general-purpose interrupt subsystem.
- Device discovery or general-purpose drivers.
- A filesystem, networking, graphics, user interface, or application runtime.
- An AI service or agent runtime.
- An AArch64, RISC-V, or embedded architecture backend.

The bootloader still provides the initial execution environment, including
long mode, initial page tables, a bootstrap stack, and the active GDT. ZyrOS
reads the active CS selector for IDT gates and does not replace the GDT yet.

## Design constraints

1. Keep the kernel small and the boot path deterministic.
2. Keep the kernel independent of UNIX/POSIX design assumptions.
3. Keep boot-protocol details inside boot adapters.
4. Keep CPU-specific details inside architecture backends.
5. Add abstractions only when they isolate a real dependency or enable a
   concrete second implementation.
6. Validate bootloader-provided structures before using them.
7. Keep future services outside the kernel wherever practical.
8. Do not make boot or basic operation depend on the network, `zyros.ir`, or an
   AI model.

## Portability strategy

The first target remains x86-64 in QEMU. Future ports will add separate
architecture backends (for example AArch64 or RISC-V) and boot adapters as
needed. Generic memory logic must not contain assumptions about a particular
boot protocol or CPU page size. A single binary is not expected to run on
incompatible CPU instruction sets.
