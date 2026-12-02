# Limine boot files (external tool)

ZyrOS uses Limine as a temporary bootloader. Limine is not part of the ZyrOS
kernel and can be replaced later without changing the kernel's core design.

The ISO build script downloads the pinned official Limine binary release
(v12.11.3), verifies its SHA-256 checksum, and builds the host utility. The
release is kept under `build/` and is not committed to the repository.

No manual download or copying is required.

Official project and releases:

- https://github.com/limine-bootloader/limine
- https://github.com/limine-bootloader/limine/releases/tag/v12.11.3
