# ZyrOS 0.0.29 — Bootloader memory lifecycle

## Base revision

Prepared against the completed 0.0.28 source tree. Apply this patch only to a
clean checkout containing the 0.0.28 reservation registry and allocator changes.

Expected base tree: `5ae3b10c8053ba8e4040edfad85c2b672713145f`
Local assembly commit: `51c9ed9275a27baafe9c380cf58afd0909cae61a` (the tree hash, not the commit hash, is the compatibility check).

Before applying, run `git rev-parse HEAD^{tree}` and compare it with the expected
base tree above. If it differs, do not force the patch; provide the current
commit and diff so the changes can be reconciled safely.

## Scope

This patch adds a verified `BootloaderReclaimMap` that changes only Limine
`BootloaderReclaimable` regions to the distinct `ReclaimedBootloader` class.
The x86-64 readiness audit verifies active page-table reservations and HHDM
translations, IDT/GDT page reservations, an optional active TSS, absence of an
active LDT, and the required kernel runtime reservation categories. Unknown
ownership inside reclaimable memory fails closed.

The PMM then admits only unreserved frames from those converted regions and
reports original usable frames, reclaimed bootloader frames, and reservation-
excluded bootloader frames separately. `ExecutableAndModules`, ACPI, NVS,
reserved, bad-memory, framebuffer, and unknown regions remain unavailable.

## Safety boundaries

- No reservation records are deleted.
- The active bootstrap stack, boot snapshot, allocator metadata, page tables,
  current IDT/GDT pages, and an active TSS remain reserved.
- Active LDT state causes the readiness audit to fail closed; RFLAGS.IF must
  remain clear, and the current exception gates use IST=0.
- No user-mode or IST stack transition is enabled in this milestone; future
  privilege/IST paths must inventory or replace TSS stack backing first.
- No active page-table entries are modified.
- CR3 is not written and TLBs are not invalidated.
- No AP startup is performed.
- Allocated frames are not automatically zeroed; consumers must initialize
  them before use or exposure to another protection domain.
- The bootloader HHDM may remain executable; W^X for the eventual kernel-owned
  direct map is deferred to the address-space milestone.

## Apply and verify

Review the complete diff first. Then run:

```bash
git status --short
git apply --check ZyrOS-0.0.29.patch
git apply ZyrOS-0.0.29.patch
git diff --check
bash -n scripts/build.sh scripts/make-iso.sh scripts/test-qemu.sh
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

The CI workflow also builds the controlled-exception kernel and runs its QEMU
test. The 0.0.29 roadmap gate must remain unchecked until the exact pushed
commit passes every required CI step.

## Suggested commit message

```text
Add audited bootloader memory reclamation
```

## Verification status

Static checks only in the current build container. Rust compilation, ELF
inspection, and QEMU execution are not claimed here because the Rust toolchain
and QEMU are unavailable in this environment. GitHub Actions is the required
acceptance gate.
