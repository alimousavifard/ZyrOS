# ZyrOS

**A New Kind of Operating System**  
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research and development project.
Its long-term direction is a small, modular system with an AI coordination
service. The AI service will remain outside the kernel; the kernel must boot
and operate without a network connection or an AI model.

## Current status

- **Version:** 0.0.1 (early development)
- **Current target:** x86-64 in QEMU
- **Kernel language:** Rust (`no_std`)
- **Temporary bootloader:** Limine

This is a minimal kernel starter, not a usable desktop or mobile operating
system yet.

## First milestone

Build a freestanding kernel, create a bootable ISO, and confirm the kernel's
serial output in QEMU. No heap, scheduler, filesystem, network stack, graphics,
user interface, or AI service is included yet.

## Run builds on GitHub

The repository includes a GitHub Actions workflow at
`.github/workflows/ci.yml`. It runs on pushes to `main`, pull requests targeting
`main`, and manual dispatches. The workflow:

1. Installs the host build tools and Rust target.
2. Builds the freestanding kernel.
3. Downloads and verifies the pinned official Limine binary release.
4. Creates a bootable ISO.
5. Boots the ISO in headless QEMU and checks the expected serial message.
6. Uploads `build/zyros.iso` as a workflow artifact.

To start a run, open the repository's **Actions** tab and select **ZyrOS CI**.
After a successful run, open that run and download the `zyros-0.0.1-iso`
artifact. The artifact is a bootable image; it is not a live hosted desktop.

## Develop in GitHub Codespaces

A dev-container configuration is included in `.devcontainer/`. From the
repository page, choose **Code → Codespaces → Create codespace on main**.
The environment installs Rust, the `x86_64-unknown-none` target, QEMU, and the
ISO build tools.

Inside the Codespaces terminal:

```bash
./scripts/build.sh
./scripts/make-iso.sh
./scripts/run-qemu.sh
```

The first boot output is shown in the terminal through the serial console.

## Requirements for local development

- Rust stable via rustup
- `x86_64-unknown-none` Rust target
- `curl`, `make`, and `sha256sum`
- `xorriso`
- `qemu-system-x86_64` for boot testing

Linux or WSL:

```bash
./scripts/build.sh
./scripts/make-iso.sh
./scripts/run-qemu.sh
```

For an automated headless boot smoke test:

```bash
./scripts/test-qemu.sh
```

## Project rules

- Start with the smallest working kernel.
- Do not add speculative subsystems.
- Do not put AI in the kernel.
- Do not make boot depend on the internet or the project website.
- Keep external build tools pinned and verified.
- Every milestone must have a reproducible test.

See `docs/ARCHITECTURE.md` and `docs/ROADMAP.md`.
