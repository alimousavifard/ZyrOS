# ZyrOS

**A New Kind of Operating System**  
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research and development project. Its long-term direction is a small, modular system with an AI coordination service. The AI service will remain outside the kernel; the kernel must boot and operate without a network connection or AI model.

## Current status

**Version:** 0.0.3 (early development)  
**Current target:** x86-64 in QEMU  
**Kernel language:** Rust (`no_std`)  
**Temporary bootloader:** Limine

This is an experimental kernel, not a usable desktop or mobile operating system.

## Current milestone

The kernel requests and validates the Limine memory map, prints the regions to COM1, and installs an IDT for CPU exception vectors 0-31. It does not allocate, reserve, free, or reclaim memory, and it does not enable external interrupts yet.

## Build the kernel

```bash
./scripts/build.sh
```

The ELF kernel is written to:

```text
target/x86_64-unknown-none/release/zyros-kernel
```

## Build and test an ISO (Linux/WSL)

```bash
./scripts/make-iso.sh
./scripts/test-qemu.sh
```

The normal QEMU smoke test checks the memory-map and kernel-alive markers. CI also builds a separate `qemu-exception-test` kernel, triggers `INT3`, and verifies that vector 3 is reported. Diagnostic logs are written under `build/`.

## Project rules

- Keep the kernel small and the boot path deterministic.
- Do not add speculative subsystems.
- Do not allocate or reclaim memory until a separate allocator milestone is designed and tested.
- Do not put AI in the kernel.
- Do not make boot depend on the internet or the project website.
- Every milestone must have a reproducible test.

See `docs/ARCHITECTURE.md` and `docs/ROADMAP.md`.

