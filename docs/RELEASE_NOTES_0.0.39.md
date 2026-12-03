# ZyrOS 0.0.39 — Intermediate page-table branch accounting

## Summary

The portable address-space lifecycle record now accounts for active
intermediate page-table frames below the detached root, independently of
present mappings and non-present guard reservations.

## Changes

- Add `page_table_branch_count` to `AddressSpaceInfo` and internal records.
- Add checked branch add/remove operations to the registry and exclusive
  record handles.
- Synchronize the count with `DetachedPageTable::used_table_frames() - 1`
  when attaching and before every registered operation.
- Update accounting after successful mapping, unmapping, guard reservation,
  and guard release.
- Reject retirement and destruction while intermediate branches remain.
- Extend portable and QEMU tests to cover underflow, retirement guards,
  independent roots, branch growth, and reclamation.

## Ownership boundary

The count excludes the root table frame and mapped data frames. The root token
remains in the caller-owned page-table workspace until the adapter is dropped.
Mapped data-frame ownership remains with the caller; `map_4k` only borrows its
token. This milestone does not introduce a complete address-space-owned frame
ledger or automatic frame release.

## Validation

Structural checks and patch application were performed during preparation.
Rust compilation and QEMU execution must be confirmed by GitHub Actions on the
exact pushed commit. The page-table roots remain detached; no active CR3 or TLB
state is modified.
