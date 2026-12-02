# ZyrOS 0.0.4 — Physical frame allocator patch

This patch is based on the uploaded repository snapshot whose Git HEAD is
`d15bc544f7a6e217d42cbcedf16cb27bf9a0dc90` (`v0.0.3`, `main`).

## What it adds

- A small monotonic 4 KiB physical frame allocator.
- It walks the already-validated `MemoryMapView`; it does not allocate metadata.
- It uses only Limine `MEMMAP_USABLE` regions.
- It skips physical page zero.
- It returns physical addresses only; it does not map, clear, free, or
  dereference those addresses.
- Bootloader-reclaimable, ACPI, reserved, kernel/module, framebuffer, and
  unknown memory remain unavailable.
- Kernel boot allocates three frames and checks their alignment, uniqueness,
  and ascending order.
- QEMU CI requires allocator initialization and the allocation smoke-test
  marker in both the normal and controlled-exception boots.
- Package metadata, artifact naming, README, architecture notes, and roadmap
  are updated to version 0.0.4.

## Apply in GitHub Codespaces

Extract this ZIP into the repository root, preserving paths:

```bash
unzip -o ZyrOS-v0.0.4-physical-frame-allocator-patch.zip -d .

git diff --stat
git diff --check
```

Review the changes, then stage only the files in this patch:

```bash
git add Cargo.toml README.md docs/ARCHITECTURE.md docs/ROADMAP.md \
  .github/workflows/ci.yml scripts/test-qemu.sh \
  src/main.rs src/memory/mod.rs src/memory/frame.rs

git update-index --chmod=+x scripts/test-qemu.sh

git diff --cached --check
git diff --cached
```

If the staged diff is as expected:

```bash
git commit -m "Add minimal physical frame allocator"
git push origin main
```

## Expected CI checks

The normal QEMU boot and the controlled INT3 exception test both require:

- validated Limine memory map;
- initialized physical frame allocator;
- three distinct, 4 KiB-aligned frame addresses;
- the existing normal boot marker or expected CPU exception marker.

The ISO artifact is named `zyros-0.0.4-iso`.

## Important scope

This is intentionally not a complete memory manager. There is no deallocation,
frame reuse, heap, page-table management, or physical-to-virtual mapping.
Do not dereference returned physical addresses. The allocator borrows the
bootloader-owned memory map and only selects `MEMMAP_USABLE` entries. Limine's
protocol guarantees that usable entries are 4 KiB aligned and do not overlap
other memory-map entries.

## Verification status

- Modified QEMU test script: `bash -n` passed.
- GitHub Actions YAML: parsed successfully.
- Kernel/test marker consistency: checked.
- Allocation algorithm edge-case simulation: page-zero exclusion, reserved
  region exclusion, alignment, uniqueness, and ascending traversal passed.
- Rust compilation and QEMU boot: not run in this environment because the
  Rust toolchain and QEMU are unavailable. GitHub Actions is the acceptance
  test for this patch.
