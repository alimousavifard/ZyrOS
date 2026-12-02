# ZyrOS 0.0.13 — Detached page-table unmapping and table reclamation

## Scope

Extend the bounded detached x86-64 page-table builder with removal of 4 KiB
mappings and reclamation/reuse of empty intermediate table frames. The active
Limine page tables and CR3 remain unchanged.

## Changes

- Add caller-owned activity metadata parallel to the table-frame workspace.
- Track active table frames independently of their slot positions.
- Add `unmap_4k` and return the removed translation without releasing its
  backing physical frame.
- Walk upward after leaf removal and detach only fully empty intermediate tables.
- Return reclaimed table-frame slots to the builder's bounded workspace.
- Reuse reclaimed slots for subsequent mappings.
- Keep the root table permanently owned by the detached hierarchy.
- Add QEMU tests for removal, missing-page behavior, mapping counts, full branch
  reclamation, and subsequent reuse.
- Keep all operations detached; no CR3 switch or TLB invalidation is performed.

## Safety boundary

The unmap operation only removes page-table entries from this detached
hierarchy. It does not free the physical frame mapped by the leaf. The caller
retains ownership of that backing frame and may release it through the physical
frame allocator only after all references and mappings have ended.

## Validation status

Static source/package checks were performed. Rust compilation and QEMU execution
for 0.0.13 have not yet been run in this environment. GitHub Actions is the
acceptance gate.
