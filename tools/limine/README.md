# Limine boot files (external tool)

ZyrOS uses Limine only as a temporary bootloader. Limine is not part of the ZyrOS kernel and can be replaced later without changing the kernel's core design.

For the first ISO build, obtain the official x86-64 binary release from:

https://github.com/limine-bootloader/limine/releases

Extract the release and place these files directly in this directory:

- `limine` (host utility for Linux/WSL)
- `limine-bios.sys`
- `limine-bios-cd.bin`
- `limine-uefi-cd.bin`
- `BOOTX64.EFI`

The official release may package files in a subdirectory; copy the named files here. Do not download boot files from unofficial mirrors.

On Windows, use WSL for ISO creation and QEMU testing, or use an equivalent host utility and follow the official Limine instructions.
