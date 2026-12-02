# ZyrOS 0.0.2 — Memory Map milestone patch

Apply this patch to the v0.0.1 release source tree, not to an older pre-release snapshot.

## Apply in GitHub Codespaces

Extract this ZIP in the repository root, preserving paths:

```bash
unzip -o ZyrOS-v0.0.2-memory-map-patch.zip -d .
chmod +x scripts/test-qemu.sh
git add Cargo.toml README.md linker.ld .github/workflows/ci.yml docs src scripts/test-qemu.sh
git update-index --chmod=+x scripts/test-qemu.sh
git commit -m "Add validated Limine memory map inspection"
git push origin main
```

The linker script now gives the Limine request data its own page-aligned RW
PT_LOAD segment. This allows the bootloader to populate response pointers and
keeps the request page separate from executable code and read-only data.
The `.cargo/config.toml` remains unchanged.

The kernel does not allocate, free, or reclaim memory in this milestone.

## Expected new serial output

The kernel prints `[ OK ] Limine memory map validated`, the number of entries,
and each region's base, length, and type. The QEMU smoke test now requires
the validation marker as well as the existing final kernel-alive marker.

The patch has been statically reviewed against the Limine protocol and its
linker script has been tested with a synthetic ELF object using GNU ld 2.44.
This environment does not have Rust/QEMU installed, so the Rust build and
actual QEMU boot must be confirmed by GitHub Actions before tagging v0.0.2.
