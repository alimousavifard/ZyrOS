# ZyrOS 0.0.28 — Physical memory ownership and reservations

## Goal

Define explicit ownership claims for physical memory required by the current
kernel and make the physical frame allocator respect those claims before any
bootloader-memory reclamation is considered.

## Changes

- Add platform-neutral reservation records with stable IDs, physical byte
  ranges, purpose, owner, and descriptive lifetime metadata.
- Add a fixed-capacity ordered registry backed by caller-owned storage.
- Permit nested claims by the same owner; reject byte-overlapping claims from
  different owners and reject cross-owner claims sharing an allocation frame.
  Allocator exclusion uses the union of accepted claims.
- Exclude every frame touched by a reservation, rounding partial-page claims
  outward to the allocator's frame size; reject cross-owner claims that share
  an allocation frame after rounding.
- Move the non-Copy `BootInfoSnapshot` into the PMM so one captured snapshot
  cannot initialize multiple independent allocators.
- Register the physical pages backing the complete linker-defined kernel image,
  bootstrap stack, full boot snapshot storage, active page-table frames, current
  IDT/GDT descriptor tables, and allocator reuse-metadata workspace before PMM
  initialization.
- Audit each record against the normalized boot memory map; reject empty,
  overflowing, unordered, unmapped, bad-memory, or conflicting-owner claims.
- Add synthetic tests for sorted insertion, stable IDs, same-owner nested
  claims, conflicting-owner rejection, overlap-union accounting, partial-page
  rounding, allocation exclusion, reuse, capacity, and overflow.

## Safety boundary

This is reservation bookkeeping only. No reservation is released, no
BootloaderReclaimable memory becomes allocatable, active page tables are not
modified, CR3 is not written, and TLBs are not invalidated. The active Limine
address space remains in use.

## Validation status

Pending: Rust build, ELF inspection, normal QEMU boot, and controlled-exception
QEMU execution must pass in GitHub Actions on the exact pushed commit before
this milestone is considered complete.
