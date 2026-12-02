# ZyrOS 0.0.8 — Portable virtual-memory contracts

## Base revision

Prepared against the uploaded repository snapshot at commit:

`6649e7cbb06e53ea59f2bfd914c8dd8fb4aa4865`

## Scope

This milestone adds platform-neutral descriptions and validation for one-page
virtual-to-physical mappings. It does not create page tables, install mappings,
or dereference physical memory.

The generic memory module now provides:

- `VirtualAddress` and `PhysicalAddress` value types;
- `PageSize`, independent from the physical allocator's `FrameSize`;
- logical read/write/execute permissions;
- a validated one-page `PageMapping` descriptor;
- metadata-only virtual-to-physical offset translation.

Validation covers power-of-two page sizes, address alignment, address-range
overflow, empty permissions, and writable-plus-executable mappings.

The QEMU smoke test checks both 4 KiB and 64 KiB mapping descriptions and
negative cases. The same check runs in normal and controlled-INT3 boots.

## Important boundaries

- No page table is created or modified.
- No physical address is dereferenced by the new module.
- A mapping descriptor does not own its physical backing memory.
- The architecture backend must validate canonicality, hardware address width,
  supported page sizes, and hardware-specific permission/cache attributes.
- No speculative page-table backend trait is added yet. It will be designed
  alongside the first concrete backend in a later milestone.

## Preserve existing local changes

The uploaded repository already contained local changes to these four scripts:

- `scripts/build.sh`
- `scripts/fetch-limine.sh`
- `scripts/make-iso.sh`
- `scripts/run-qemu.sh`

They are intentionally excluded from this patch. Do not reset or overwrite them.

## Apply in GitHub Codespaces

Extract this ZIP in the repository root:

```bash
unzip -o ZyrOS-v0.0.8-portable-virtual-memory.zip -d .
```

Review the intended changes:

```bash
git status --short
git diff --check -- Cargo.toml README.md docs/ARCHITECTURE.md docs/ROADMAP.md \
  .github/workflows/ci.yml src/main.rs src/memory/mod.rs \
  scripts/test-qemu.sh
```

Stage only the files in this milestone:

```bash
git add Cargo.toml README.md docs/ARCHITECTURE.md docs/ROADMAP.md \
  .github/workflows/ci.yml src/main.rs src/memory/mod.rs \
  src/memory/virtual_memory.rs scripts/test-qemu.sh

git diff --cached --check
git diff --cached --stat
```

If the staged diff is correct:

```bash
git commit -m "Define portable virtual-memory mapping contracts"
git push origin main
```

## Acceptance criteria

GitHub Actions must pass:

- normal kernel build and ISO creation;
- existing physical-frame and HHDM checks;
- portable virtual-memory contract validation;
- controlled INT3 exception test;
- upload of the `zyros-0.0.8-iso` artifact.

## Verification status

The patch was reviewed for source consistency, the QEMU shell script passed
`bash -n`, and the changed tracked files passed `git diff --check`.
This environment does not have `rustc`, `cargo`, or QEMU installed. Therefore
Rust compilation and guest execution must be confirmed by GitHub Actions.
