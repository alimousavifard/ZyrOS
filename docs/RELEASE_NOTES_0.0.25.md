# ZyrOS 0.0.25 — Owned bootstrap stack

## Goal

Stop relying on the bootloader-provided temporary stack after entry. Establish
a small, explicitly bounded kernel-owned stack before entering Rust.

## Changes

- Replace the Rust `_start` function with a minimal assembly entry trampoline.
- Disable maskable interrupts and clear the direction flag before the handoff.
- Load RSP from the linker-exported bootstrap-stack top.
- Align RSP to 16 bytes and call the Rust `zyros_kernel_main` entry.
- Reserve a dedicated 64 KiB page-aligned `.bootstrap_stack` NOLOAD section.
- Add linker assertions for stack size and page alignment.
- Add linker symbols for stack start, end, and top.
- Add `BootstrapStack` as a fifth linker-defined kernel image segment.
- Audit every stack page and map it as supervisor RW/NX with `KernelStack`.
- Verify the current RSP is inside the exact exported stack bounds.
- Require the stack validation markers in normal and controlled-exception QEMU tests.

## Safety boundary

The stack is a single-CPU bootstrap stack. There is no per-CPU stack setup,
interrupt stack table (IST), task stack allocator, guard-page growth, or
stack switching for tasks. Limine remains the boot adapter and is still used
to enter the kernel, but Rust no longer runs on Limine's temporary stack.

The detached address-space candidate remains inactive. This release does not
write CR3, invalidate TLBs, or claim that all future runtime dependencies are
mapped.

## Validation

Static source checks, linker-script validation with a synthetic ELF, shell
syntax, Cargo metadata, and workflow YAML are checked during packaging.
Rust compilation and both QEMU runs must be confirmed by GitHub Actions.
