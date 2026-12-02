# ZyrOS 0.0.5 — Memory core boundary patch

## Baseline inspected

This patch is based on the uploaded repository snapshot:

- Git branch: `main`
- `HEAD`: `56e5c57ebcf0cb34fe638ff47966213ea22c9894`
- `origin/main`: same commit
- Latest committed milestone: `Add minimal physical frame allocator`

The snapshot also contains four working-tree-only changes in:
`scripts/build.sh`, `scripts/fetch-limine.sh`, `scripts/make-iso.sh`, and
`scripts/run-qemu.sh`. Their contents are identical to `HEAD` after normalizing
CRLF/LF line endings. This patch does not modify those files. Preserve them and
do not stage them as part of this milestone unless you intentionally want to
commit their line-ending conversion.

## Purpose

The current memory map view imports Limine ABI types and constants directly,
and the physical frame allocator hardcodes a 4 KiB frame size. This milestone
creates only the boundary needed to remove those two dependencies:

- ZyrOS-owned `MemoryRegion` and `MemoryRegionKind` types.
- A small `MemoryRegionSource` trait.
- A Limine adapter that validates its native response and converts numeric
  Limine types into ZyrOS-owned region kinds.
- A physical frame allocator that consumes the generic source interface.
- Frame size supplied by the active architecture backend.
- Unknown source-specific region kinds preserved as `Unknown(value)` and
  treated as unavailable.

This does not introduce UNIX/POSIX assumptions, a universal HAL, a plugin
framework, a new bootloader, or another architecture port. It does not add
frame deallocation, page mapping, virtual memory, or a heap.

## Files changed

- `Cargo.toml`
- `README.md`
- `.github/workflows/ci.yml`
- `docs/ARCHITECTURE.md`
- `docs/ROADMAP.md`
- `src/main.rs`
- `src/arch/x86_64/mod.rs`
- `src/boot/limine.rs`
- `src/memory/map.rs`
- `src/memory/frame.rs`
- `src/memory/mod.rs`

## Apply in GitHub Codespaces

Extract this ZIP into the repository root, preserving paths:

```bash
unzip -o ZyrOS-v0.0.5-memory-core-boundary-patch.zip -d .
```

Review the patch and the existing working-tree changes:

```bash
git status --short
git diff --stat
```

Stage only the files belonging to this patch. Do not use `git add -A`, because
the uploaded baseline contains the four line-ending-only working-tree changes
listed above:

```bash
git add Cargo.toml README.md .github/workflows/ci.yml \
  docs/ARCHITECTURE.md docs/ROADMAP.md \
  src/main.rs src/arch/x86_64/mod.rs src/boot/limine.rs \
  src/memory/map.rs src/memory/frame.rs src/memory/mod.rs

git diff --cached --check
git diff --cached --stat
git diff --cached
```

If the staged diff is as expected:

```bash
git commit -m "Decouple memory core from boot protocol and architecture"
git push origin main
```

## CI acceptance criteria

The existing CI checks remain in place:

- Kernel ELF builds.
- ELF program headers are inspected.
- Normal ISO builds.
- Normal QEMU boot reports the validated memory map.
- The frame allocator allocates three distinct frames aligned to the
  architecture-provided frame size.
- The controlled `INT3` exception test still reports vector 3.
- The ISO artifact is named `zyros-0.0.5-iso`.

The existing serial marker `[ OK ] Limine memory map validated` is preserved
so the current QEMU test script remains compatible.

## Verification status

- Source-level dependency review: memory core no longer imports Limine or
  x86-64 modules.
- Source-level API review: Limine adapter implements `MemoryRegionSource`;
  allocator accepts any implementation and a validated `FrameSize`.
- Limine adapter retains the previous response/entry checks and additionally
  rejects overlapping ranges to satisfy the source contract.
- The frame allocator validates ordered, non-overlapping regions, checked
  address arithmetic, and frame-size alignment calculations.
- Rust compilation and QEMU boot have not been run in this environment because
  the Rust toolchain and QEMU are unavailable. GitHub Actions is the acceptance
  test for this patch.
