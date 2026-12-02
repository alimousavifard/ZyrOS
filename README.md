# ZyrOS

**A New Kind of Operating System**  
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research and development project. Its long-term direction is a small, modular system with an AI coordination service. The AI service will remain outside the kernel; the kernel must boot and operate without a network connection or AI model.

## Current status

**Version:** 0.0.2 (early development)  
**Current target:** x86-64 in QEMU  
**Kernel language:** Rust (`no_std`)  
**Temporary bootloader:** Limine

This is an experimental kernel, not a usable desktop or mobile operating system.

## Current milestone

The kernel requests the Limine memory map, validates the response and its entries, and prints the regions to the COM1 serial console. It does not allocate, reserve, free, or reclaim memory yet.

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

The QEMU smoke test checks both the memory-map validation marker and the final kernel-alive message. Diagnostic logs are written under `build/`.

## Project rules

- Keep the kernel small and the boot path deterministic.
- Do not add speculative subsystems.
- Do not allocate or reclaim memory until a separate allocator milestone is designed and tested.
- Do not put AI in the kernel.
- Do not make boot depend on the internet or the project website.
- Every milestone must have a reproducible test.

See `docs/ARCHITECTURE.md` and `docs/ROADMAP.md`.
