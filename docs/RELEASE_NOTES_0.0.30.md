# ZyrOS 0.0.30 — Complete detached kernel address space

Status: development candidate; exact-commit CI acceptance pending.

## Added

- Added 2 MiB leaf mapping support to the detached x86-64 page-table builder,
  including translation and unmap support.
- Added complete allocatable HHDM population for `Usable` and
  `BootloaderReclaimable` memory regions. Aligned spans use 2 MiB mappings;
  unaligned edges and spans with pre-existing critical mappings use 4 KiB leaves.
- Added full HHDM coverage auditing at 4 KiB granularity against the active root.
- Added candidate page-table workspace reachability auditing through the
  candidate HHDM, including unused reserved workspace frames.
- Expanded the explicit runtime dependency list to every page touched by IDT,
  GDT, optional TSS, boot snapshot storage, allocator object, allocator
  metadata workspace, and active page-table frames outside allocatable HHDM
  regions.
- Added QEMU acceptance markers for complete HHDM population, coverage, and
  candidate page-table-frame reachability.

## Security and compatibility boundaries

- Candidate data and HHDM mappings are supervisor-only RW/NX. Kernel text remains
  RX; read-only image data and boot request records remain RO/NX.
- No firmware, ACPI, framebuffer, MMIO/device, reserved, or unknown memory range
  is mapped merely because it appears in the physical memory map.
- The candidate remains detached. No CR3 write, TLB invalidation, active page-table
  modification, privilege transition, or interrupt enabling is performed.
- 1 GiB page mappings are not constructed in this milestone.

## Acceptance

Rust compilation, ELF inspection, normal QEMU boot, and controlled-exception QEMU
tests must pass on the exact pushed commit before this milestone is accepted.
