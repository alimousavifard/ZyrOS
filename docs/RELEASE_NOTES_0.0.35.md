# ZyrOS 0.0.35 — Detached 4 KiB page protection (candidate)

## Purpose

Add a verified permission-update operation to detached x86-64 page tables.
The milestone is limited to page-table construction and inspection; it does not
modify the active CR3 hierarchy or perform a live protection transition.

## Changes

- Add `DetachedPageTable::protect_4k` to update the writable and NX bits of an
  existing 4 KiB leaf while preserving its physical address and unrelated flags.
- Validate the current mapping before writing and verify the effective physical
  translation, page size, W/X permissions, and supervisor-only state afterward.
- Attempt to restore the original PTE and verify restoration if the post-write
  check fails; report a distinct rollback error if restoration cannot be proven.
- Return the previous translation and keep mapping counts and backing-frame
  ownership unchanged.
- Return `None` for missing pages; reject non-canonical addresses, 2 MiB leaves,
  unreadable permission requests, and non-executable requests when NX is not
  enabled.
- Expose the operation through `RegisteredAddressSpace`, rejecting retired
  spaces without changing registry mapping accounting.
- Add QEMU checks for RW/NX -> RO/NX -> RX -> RW/NX, missing and non-canonical
  pages, mapping-count stability, registered-adapter accounting, retired-space
  rejection, and fail-closed handling of 2 MiB leaves.

## Validation status

Patch application and static repository checks passed in the preparation
environment. Rust compilation, ELF inspection, normal QEMU boot, controlled
exception, IST1, and CR3 rollback tests must be confirmed by GitHub Actions on
the exact pushed commit.

## Boundaries

- The operation is for detached page tables only.
- No active page-table mutation, CR3 write, INVLPG, INVPCID, or TLB shootdown.
- No CPL3 transition or external interrupt enable.
- 2 MiB leaf protection updates are not implemented.
- The method does not scan every root for physical aliases; callers must audit
  aliases and W^X policy before granting executable permissions.
- The QEMU test walks the detached page table and does not execute its test frame.
