# ZyrOS 0.0.26 — ZyrOS-owned boot information snapshot

## Goal

Inventory the Limine response objects actually consumed by the current kernel
and stop retaining bootloader-owned response pointers after early boot.

## Current response inventory

1. Memory-map response, its entry pointer array, and each memory-map entry.
2. HHDM response and its offset.

The Limine base-revision and request-boundary markers are requests/markers, not
response objects. The current source does not request or consume framebuffer,
module, RSDP, SMP, or other Limine responses.

## Changes

- Validate memory-map and HHDM response revision zero.
- Validate HHDM offset is non-zero and 4 KiB aligned; the x86-64 direct-map
  adapter additionally checks canonicality against the active CPU.
- Copy normalized memory regions into a fixed 1024-entry `MaybeUninit` array
  in kernel-owned BSS without heap allocation.
- Copy the HHDM offset as a scalar.
- Clear and verify the two consumed response-pointer fields in the request
  records after the snapshot copy succeeds.
- Revalidate copy capacity, missing entries, non-empty regions, address
  overflow, sorted order, and non-overlap.
- Add a one-shot immutable `BootInfoSnapshot` implementing
  `MemoryRegionSource`.
- Make the Limine ABI adapter private to `boot`; kernel code consumes only the
  ZyrOS-owned snapshot.
- Add synthetic tests for valid copying, undersized storage, empty regions,
  overflow, and overlapping regions.
- Require snapshot and copy-test markers in normal and exception QEMU runs.

## Safety boundary

No Limine response pointer escapes the capture function; both consumed request
pointer fields are cleared and verified null after copying. The copied memory map
and HHDM scalar are owned by ZyrOS. This does not reclaim or overwrite the
bootloader response structures or their backing memory. The HHDM remains an
active mapping supplied by Limine. The detached candidate remains inactive;
there is no CR3 write or TLB invalidation.

## Validation status

ZIP integrity, Cargo metadata, workflow YAML, shell syntax, and source-level
contract checks are performed while packaging. Rust compilation and normal /
controlled-exception QEMU execution must be confirmed by GitHub Actions.
