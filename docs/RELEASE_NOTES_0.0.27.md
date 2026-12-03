# ZyrOS 0.0.27 — Inventory active paging and runtime memory dependencies

## Goal

Establish a read-only, bounded inventory of the physical memory still required
by the active boot address space before any future CR3 transition is considered.

## Changes

- Add a bounded breadth-first traversal of all distinct active x86-64 page-table
  frames reachable from CR3, including the root and per-frame paging level.
- Support four- and five-level paging and skip 2 MiB/1 GiB leaf mappings.
- Deduplicate same-level table references; reject cross-level aliases, invalid
  child frame addresses, and insufficient record storage.
- Classify active page-table frames against the ZyrOS-owned boot memory map.
- Reject any active page-table frame marked `Usable`, preventing the PMM from
  treating an active table as allocatable RAM.
- Verify exact supervisor HHDM translations for all active page-table frames.
- Audit HHDM coverage across every `Usable` and `BootloaderReclaimable` region,
  advancing by the active mapping size rather than every 4 KiB page.
- Verify the allocator object and its reusable-frame metadata workspace reside
  inside the ZyrOS-owned bootstrap stack with supervisor RW/NX permissions.
- Change the generic physical-frame allocator's memory-map input to an
  immutable shared borrow; its caller-provided reuse workspace remains mutable.
- Add mandatory normal and controlled-exception QEMU assertions for the
  runtime-memory inventory result.

## Safety boundary

This is inventory and validation only. No bootloader-reclaimable memory is
freed or reused. Active page tables are never modified. CR3 is not written,
TLBs are not invalidated, and no detached address space is activated.

## Validation status

ZIP integrity, Cargo metadata, workflow YAML, shell syntax, and source-level
inventory assertions are checked while packaging. Rust compilation and
normal/controlled-exception QEMU execution must be confirmed by GitHub Actions.
