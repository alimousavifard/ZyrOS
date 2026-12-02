# ZyrOS — Architecture Notes (0.0.1)

## Current milestone

The first milestone is deliberately tiny: boot a freestanding Rust kernel on x86-64 under QEMU and print a few status lines to the COM1 serial console.

## What exists now

- A freestanding `no_std`, `no_main` Rust kernel.
- Limine protocol markers and base revision 5.
- A linker script that places the kernel in the x86-64 higher half and preserves the Limine request markers.
- A minimal 16550-compatible COM1 serial writer.
- A safe halt loop after the boot message.

## What does not exist yet

- No heap allocator or kernel memory manager.
- No scheduler, processes, threads, or system calls.
- No interrupt descriptor table or interrupt handlers.
- No device discovery or general-purpose drivers.
- No filesystem, networking, graphics, user interface, or application runtime.
- No AI service or agent runtime.

The bootloader provides the initial execution environment, including long mode, initial page tables, and a bootstrap stack. ZyrOS does not yet own or manage these facilities.

## Design constraints

1. Keep the boot path short and deterministic.
2. Keep the kernel small; do not add features before a milestone requires them.
3. Keep future services outside the kernel wherever practical.
4. Do not make boot or basic operation depend on the network, `zyros.ir`, or an AI model.
5. Add abstractions only when a second implementation or real requirement needs them.

## Portability strategy

The first target is x86-64 in QEMU. Future ports will be separate architecture backends (for example AArch64), not assumptions scattered throughout generic kernel code. A single binary is not expected to run on incompatible CPU instruction sets.
