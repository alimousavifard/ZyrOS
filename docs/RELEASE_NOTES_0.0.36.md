# ZyrOS 0.0.36 — detached guard-page reservation (candidate)

## Purpose

Add explicit guard-page reservations to detached x86-64 page-table hierarchies.
A guard page is represented by a non-present leaf entry with a software marker.
The hardware still treats the leaf as not present; ZyrOS's detached walker
distinguishes the marker from an ordinary unmapped page.

## Changes

- Add `DetachedPageTable::reserve_guard_4k` for canonical, page-aligned 4 KiB
  virtual pages.
- Store a software-only marker in bit 9 of a non-present leaf entry. The marker
  is never combined with PRESENT and is never installed in the active root.
- Track guard reservations separately from present mapping counts.
- Return a distinct `GuardPageEncountered` error from translation, protection,
  and ordinary unmapping when a guard marker is reached.
- Reject mapping over a guard page and reject duplicate guard reservations.
- Add `release_guard_4k`; clear the marker and reclaim newly empty intermediate
  tables into the bounded page-table workspace.
- Expose reserve/release/count operations through `RegisteredAddressSpace`.
- Refuse to retire a registered address space while guard pages remain.
- Add QEMU tests for guard collision, duplicate reservation, misalignment,
  non-canonical input, mapping/protection/unmap rejection, release, accounting,
  branch reclamation, and registered-address-space retirement.

## Validation status

The source package is based on the maintainer-reported successful 0.0.35
Build and QEMU workflow. Patch application, whitespace checks, shell syntax,
and workflow YAML validation are performed in the preparation environment.
Rust compilation, ELF inspection, normal boot, exception, IST1, CR3 rollback,
and guard-page QEMU tests must be confirmed by GitHub Actions on the exact
pushed 0.0.36 commit.

## Boundaries

- Guard pages are metadata in detached page tables only.
- The current normal boot does not activate the candidate hierarchy.
- No active page-table mutation, TLB invalidation, CR3 switch, CPL3 transition,
  or external interrupt enable is introduced.
- The milestone does not install a live guard page under the active bootstrap
  stack or IST stack, and does not claim to test a hardware page fault caused by
  accessing a guard page.
