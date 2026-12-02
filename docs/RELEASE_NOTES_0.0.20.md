# ZyrOS 0.0.20 — Borrowed active physical pages

## Scope

Allow detached x86-64 page tables to map existing supervisor physical pages
without incorrectly transferring allocator ownership to the page-table builder.

## Changes

- Add `BorrowedPhysicalFrame`, derived from the active page-table inspector.
- Align a source virtual address down to its containing 4 KiB sub-page.
- Support 4 KiB sub-pages of active 2 MiB and 1 GiB mappings.
- Reject non-canonical, unmapped, user-accessible, zero, and out-of-range sources.
- Add `DetachedPageTable::map_borrowed_4k`.
- Share the same page-table writer between owned and borrowed backing paths.
- Reject writable or executable permission escalation beyond the source mapping.
- Add QEMU coverage using the actual active kernel entry-code page.
- Verify translation, supervisor RX permissions, duplicate rejection,
  conditional write-escalation rejection, non-canonical source rejection,
  and clean unmapping.

## Ownership and safety boundary

A borrowed proof is non-owning and does not pin the physical page. The mapping
operation is unsafe: the caller must keep the source mapping and backing memory
valid until all detached mappings using it have been removed, and must ensure
the source is ordinary RAM with compatible cache attributes. MMIO/device pages
are excluded because PAT/PCD/PWT attributes are not captured by this proof. The
API does not claim to prevent external page-table mutation. The detached root remains inactive; no CR3 switch or TLB
invalidation is performed.

## Validation status

The package is assembled from the prepared 0.0.19 source tree. ZIP integrity,
Cargo metadata, CI YAML, required-file checks, and shell syntax are checked
during packaging. Rust compilation and normal/exception QEMU tests must be
confirmed by GitHub Actions.


The next milestone (0.0.21) adds bounded construction of selected critical sentinel pages; it does not make the detached root safe to activate.
