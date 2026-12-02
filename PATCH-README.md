# ZyrOS 0.0.7 — Boot-provided direct-map access

## Scope

This milestone adds a narrow, tested way to access an allocated physical frame
through the Higher Half Direct Map (HHDM) already established by the current
Limine bootloader.

It does **not** create page tables, implement a virtual-memory manager, or make
the generic memory core depend on Limine or x86-64.

## Changes

- Adds a Limine HHDM request and validated response adapter.
- Adds `arch::x86_64::direct_map::DirectMapView`.
- Validates HHDM offset alignment, checked address addition, and canonical
  canonical-address width from the active paging mode (`CR4.LA57`, 48- or 57-bit).
- Exposes an exclusive, bounds-checked byte window for an allocated
  `PhysicalFrame`.
- Adds a QEMU read/write smoke test at the first and last byte of an allocated
  usable frame, including out-of-bounds rejection.
- Requires the new HHDM/direct-map markers in both normal and INT3 test boots.
- Updates package version and ISO artifact name to 0.0.7.

## Important architecture boundary

Limine documents that, from base revision 3 onward, usable memory regions are
included in the HHDM. This patch only accesses frames issued from normalized
`MemoryRegionKind::Usable` entries by the current Limine-backed allocator.

The HHDM is a mapping supplied by the bootloader. ZyrOS does not own the page
tables and must not treat `physical + offset` as a universal conversion for
arbitrary physical addresses.

## Apply in Codespaces

Extract this ZIP in the repository root:

```bash
unzip -o ZyrOS-v0.0.7-direct-map-access-patch.zip -d .
```

Review:

```bash
git status --short
git diff --check
git diff --stat
```

Stage the intended files:

```bash
git add Cargo.toml README.md docs/ARCHITECTURE.md docs/ROADMAP.md \
  .github/workflows/ci.yml src/main.rs src/boot/limine.rs \
  src/arch/x86_64/mod.rs src/arch/x86_64/direct_map.rs \
  scripts/test-qemu.sh

git update-index --chmod=+x scripts/test-qemu.sh
git diff --cached --check
git diff --cached --stat
```

If the diff is correct:

```bash
git commit -m "Add bounded access to allocated frames through boot HHDM"
git push origin main
```

## Acceptance criteria

Both normal and controlled INT3 QEMU runs must report:

- Limine memory map validated;
- Limine HHDM response validated;
- x86-64 boot direct-map view initialized;
- physical frame direct-map access test passed;
- all previous physical-frame allocation/release/reuse checks passed.

## Verification status

This package was prepared against the ZyrOS 0.0.6 source tree used for the
successful CI #11 milestone. The package structure and textual wiring were
checked. This environment does not have Rust or QEMU installed, so Rust
compilation and guest execution remain to be verified by GitHub Actions.
