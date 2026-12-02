# ZyrOS 0.0.6 — Physical frame release and reuse

## Baseline

This patch builds on the ZyrOS 0.0.5 source state represented by the
`Decouple memory core from platform details` milestone. It changes only the
physical-frame ownership/reuse path, its QEMU smoke tests, version metadata,
and the corresponding documentation.

## What changes

- `PhysicalFrame` becomes a move-only ownership token with a private address.
- The token is tied to the allocator's borrow lifetime and tagged with the
  identity of its caller-provided workspace.
- `PhysicalFrameAllocator` exclusively borrows its memory-region source and
  caller-provided reuse workspace.
- `free_frame` consumes a token and validates allocator identity, alignment,
  usable-region membership, issue history, duplicate-free state, and workspace
  capacity.
- A failed release returns the original token in `FrameFreeError`.
- `allocate_frame` reuses released frames before issuing new frames from the
  memory map.
- No heap, mapping, page-table manipulation, clearing, or dereferencing is
  introduced.
- The QEMU smoke test covers allocation, release, reuse, uniqueness, counters,
  and bounded workspace exhaustion.
- CI requires the new serial markers and publishes the ISO as 0.0.6.

## Apply in GitHub Codespaces

Extract this ZIP into the repository root:

```bash
unzip -o ZyrOS-v0.0.6-physical-frame-release-reuse-patch.zip -d .
```

Review the changes:

```bash
git status --short
git diff --check
git diff --stat
```

Stage only the intended files:

```bash
git add Cargo.toml README.md \
  docs/ARCHITECTURE.md docs/ROADMAP.md \
  src/main.rs src/memory/frame.rs src/memory/mod.rs \
  scripts/test-qemu.sh .github/workflows/ci.yml

git update-index --chmod=+x scripts/test-qemu.sh
git diff --cached --check
git diff --cached --stat
```

If the staged diff contains only the intended changes:

```bash
git commit -m "Add physical frame release and reuse"
git push origin main
```

## Expected CI checks

The normal and exception-test kernels must both pass:
- kernel entry and IDT initialization
- normalized memory-map validation
- initial frame allocation
- release and reuse of the same frame address
- three-frame uniqueness after reuse
- bounded workspace exhaustion with ownership-token return
- normal boot completion or the controlled INT3 report

## Verification status

The ZIP structure, shell syntax, CI YAML, source references, and required
test-marker wiring were checked in the preparation environment.

Rust compilation and QEMU boot were not run in the preparation environment
because the Rust toolchain is not installed there. The pushed GitHub Actions
run is the authoritative acceptance test.

## Design boundaries

This is not a UNIX/POSIX feature and does not introduce a process model,
filesystem, heap, or virtual-memory policy. It is a small ZyrOS-owned memory
primitive. Limine remains only the current boot adapter, and x86-64 remains
only the current test backend.
