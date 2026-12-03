# ZyrOS 0.0.28 — Physical memory ownership and reservations

## Base revision

Prepared against the uploaded repository snapshot at commit:

`e30a4565c7f77dcf1385397b391a466f14b2fce4`

## Scope

This development candidate adds a platform-neutral physical-memory reservation
registry and makes physical frame allocation reservation-aware. It records the
kernel image, bootstrap stack, boot snapshot storage, active page-table frames,
current IDT/GDT descriptor-table pages, and allocator reuse metadata before the
PMM is initialized.

Reservations carry stable IDs, physical byte ranges, owner, purpose, and
descriptive lifetime metadata. Nested sub-object claims are permitted only
when they have the same owner. Byte-overlapping claims from different owners
are rejected by the registry; the PMM also rejects different-owner claims that
share an allocation frame after rounding. The allocator excludes their union
and rounds partial-page claims outward to complete frames.
The boot snapshot is moved into the PMM so it cannot be used to initialize a
second independent allocator.

## Important boundaries

- Reservation lifetime metadata is descriptive only; no release API exists.
- Bootloader-reclaimable memory remains unavailable to the allocator.
- Active page tables are not modified.
- CR3 is not written and TLBs are not invalidated.
- No detached address space is activated.

## Apply and verify

The patch applies to the base revision above. From the repository root:

```bash
git status --short
git apply ZyrOS-0.0.28.patch
git diff --check
```

Review the full diff before committing. Then run:

```bash
bash -n scripts/build.sh scripts/make-iso.sh scripts/test-qemu.sh
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

The CI workflow also builds the controlled-exception kernel and runs its QEMU
test. The 0.0.28 roadmap gate must remain unchecked until the exact pushed
commit passes every required CI step.

## Suggested commit message

```text
Define physical memory ownership and reservations
```

## Verification status

The source package was reviewed and statically checked in the current
container: Git diff whitespace checks, shell syntax checks, workflow YAML
parsing, version consistency, reservation-union arithmetic, and Rust delimiter
balance passed. Rust compilation and QEMU execution could not be run here because
`rustc`, `cargo`, and `qemu-system-x86_64` are not installed. GitHub Actions is
the required acceptance gate.
