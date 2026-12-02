# ZyrOS 0.0.19 — Bounded shared-kernel mapping regions

## Scope

Manage contiguous shared-kernel mapping regions across two independent detached
x86-64 address spaces, while retaining bounded storage and explicit frame ownership.

## Changes

- Add `KernelMappingRegion` for contiguous 4 KiB high-half regions.
- Add a caller-owned fixed-capacity `KernelMappingRegionRegistry`.
- Reject overlapping virtual reservations.
- Reject overlapping physical aliases with conflicting permission policies.
- Require backing-frame tokens to match the region's contiguous physical range.
- Map every page into two detached address spaces as a batch.
- Roll back earlier page mappings if a later page fails.
- Preflight every translation before beginning batch unmap.
- Restore earlier removed pages if a later unmap fails.
- Poison a region reservation if rollback cannot restore a consistent state.
- Prevent releasing a mapped or inconsistent region.
- Add QEMU coverage for two-page RX mappings, capacity, overlap, aliases,
  mapping counts, failed-map rollback, fail-closed unmap preflight, unmapping,
  and release.

## Ownership and architecture boundary

Backing frames remain owned by the caller and must remain allocated until the
region is unmapped from both address spaces. Each root retains independent
page-table structures. The region registry does not own page tables, switch
CR3, invalidate TLB entries, or activate a root. The generic memory core
remains platform-neutral; this region policy remains in the x86-64 backend.

## Validation status

The package is assembled from the prepared 0.0.18 full-source tree. ZIP
integrity and static configuration/shell checks are performed during packaging.
Rust compilation and normal/exception QEMU tests must be confirmed by GitHub
Actions. The preceding 0.0.18 CI result has not yet been supplied in this chat.
