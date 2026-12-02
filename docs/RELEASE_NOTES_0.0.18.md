# ZyrOS 0.0.18 — Shared kernel mappings

## Scope

Establish a bounded, architecture-specific contract for installing the same
supervisor kernel mapping into two independent detached x86-64 address spaces.

## Changes

- Add `SharedKernelMapping` for readable, supervisor-only, 4 KiB mappings in
  the canonical high half.
- Validate four-level and five-level canonical address placement.
- Require both address spaces to have matching paging depth and physical
  address width.
- Map the same virtual address to the same physical backing frame with the
  same effective permissions in both roots.
- Roll back the first mapping if the second mapping fails.
- Verify both translations before pair removal.
- Attempt to restore both mappings if the second removal fails.
- Add QEMU tests for identical translations, RX permission policy, low-half
  rejection, rollback after a second-root collision, and pair removal.

## Ownership and architecture boundary

The backing physical frame remains owned by the caller. It must remain allocated
until both mappings have been removed. Each address space retains independent
page-table frames. This release does not share mutable intermediate page-table
structures, activate a root, write CR3, or invalidate TLB entries.

The generic memory core remains architecture-neutral; the shared kernel-half
policy lives in the x86-64 backend.

## Validation status

The package is assembled from the 0.0.17 full-source tree. Static package,
configuration, and shell checks are performed during packaging. Rust
compilation and QEMU execution must be confirmed by GitHub Actions.
