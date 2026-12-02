# ZyrOS

**A New Kind of Operating System**  
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research and development project. Its long-term direction is a small, modular system with an AI coordination service. The AI service will remain outside the kernel; the kernel must boot and operate without a network connection or AI model.

## Current status

**Version:** 0.0.1 (early development)  
**Current target:** x86-64 in QEMU  
**Kernel language:** Rust (`no_std`)  
**Temporary bootloader:** Limine

This is a minimal kernel starter, not a usable desktop or mobile operating system yet.

## First milestone

Boot the kernel and print status messages to QEMU's serial console. No heap, scheduler, filesystem, network stack, graphical interface, or AI service is included yet.

## Requirements

- Rust stable via rustup
- `x86_64-unknown-none` Rust target
- Limine official binary release (for ISO creation)
- `xorriso`
- `qemu-system-x86_64`

## Build the kernel

Linux or WSL:

```bash
./scripts/build.sh
```

Windows PowerShell:

```powershell
.\scripts\build.ps1
```

The ELF kernel is written to:

```text
target/x86_64-unknown-none/release/zyros-kernel
```

## Build and run an ISO (Linux/WSL)

1. Download the official Limine binary release and place the files listed in `tools/limine/README.md` into `tools/limine/`.
2. Install `xorriso` and QEMU.
3. Run:

```bash
./scripts/make-iso.sh
./scripts/run-qemu.sh
```

Expected serial output includes:

```text
ZyrOS
Kernel 0.0.1 (early)
[ OK ] Bootloader handoff received
[ OK ] Rust kernel entry reached
[ OK ] COM1 serial output initialized
[ OK ] ZyrOS is alive. CPU halted safely.
```

## Project rules

- Start with the smallest working kernel.
- Do not add speculative subsystems.
- Do not put AI in the kernel.
- Do not make boot depend on the internet or the project website.
- Every milestone must have a reproducible test.

See `docs/ARCHITECTURE.md` and `docs/ROADMAP.md`.
