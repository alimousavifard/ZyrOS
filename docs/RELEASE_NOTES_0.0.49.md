# ZyrOS 0.0.49 — platform-neutral memory-core extraction (candidate)

## Changes

- Create the standalone `zyros-memory-core` Rust crate as a `no_std`,
  dependency-free library.
- Move the physical-frame allocator and physical-memory domain types into the
  crate (`frame`).
- Move normalized physical-memory map descriptions into the crate (`map`).
- Move the fixed-capacity physical reservation registry into the crate
  (`reservation`).
- Move shared-physical-frame reference bookkeeping into the crate
  (`shared_frame`).
- Move virtual-address, physical-address, page-size, permission, and mapping
  descriptions into the crate (`virtual_memory`).
- Preserve the kernel's existing `crate::memory` module paths through small
  compatibility re-exports.
- Keep address-space lifecycle bookkeeping and bootloader-reclaim evidence
  admission in the kernel crate for now; their internal state transitions and
  verified-audit construction remain coupled to kernel/architecture flows.
- Add host-side unit tests for page-size validation, W^X rejection, mapping
  alignment and translation, reservation ordering/conflicting owners, and
  one-shot physical-memory domain claim behavior.
- Add a host-target test step to GitHub Actions before the freestanding kernel
  build and QEMU test matrix.

## Safety boundaries

- No allocator algorithm or physical-memory ownership contract is intentionally
  changed by this extraction.
- The unsafe exclusive-domain claim still relies on the platform layer to avoid
  independently-created overlapping owners.
- The crate does not map or dereference physical addresses and does not perform
  page-table operations, direct-map access, TLB invalidation, or SMP
  synchronization.
- Normal boot still does not activate a detached candidate page-table root.
- No CR3 switch, APIC enablement, SMP, external interrupt enablement, or
  user-mode transition is introduced.

## Validation

Exact-commit host unit tests, freestanding Rust Build, ELF inspection, and all
QEMU boot-test variants are pending GitHub Actions for this candidate.
