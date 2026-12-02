# Limine boot files (external build dependency)

ZyrOS uses Limine as a temporary bootloader. Limine is not part of the ZyrOS
kernel and can be replaced later without changing the kernel's core design.

The repository intentionally does not commit Limine's binary files.
`scripts/fetch-limine.sh` downloads the official Limine binary release, verifies
its SHA-256 checksum, builds the host-side `limine` utility, and places the
required files in this directory.

Pinned release: `v12.11.3`

Official release:
https://github.com/Limine-Bootloader/Limine/releases/tag/v12.11.3

To provision manually:

```bash
./scripts/fetch-limine.sh
```

Do not download boot files from unofficial mirrors.
