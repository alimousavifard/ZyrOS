# ZyrOS 0.0.12 — Bounded multi-mapping detached page tables

## Scope

This milestone extends the x86-64 detached page-table builder from one mapping
per hierarchy to multiple 4 KiB mappings in a caller-provided, bounded table-frame
pool.

## Changes

- Reuses existing intermediate tables when mappings share virtual-address branches.
- Allocates additional intermediate tables only when a new branch is required.
- Keeps table-frame and mapping metadata allocation-free and bounded.
- Supports independent read/write, read-only, and read/execute leaf permissions.
- Rejects duplicate virtual pages.
- Rejects insufficient table-frame workspace during preflight, before modifying
  the hierarchy.
- Keeps the detached root inactive; CR3 and active Limine page tables are not
  changed.
- Extends QEMU checks to exercise five mappings across multiple page-table
  branches, byte offsets, effective permissions, duplicate rejection, and
  workspace exhaustion.

## Validation status

GitHub Actions CI #13 completed successfully. The kernel build, ISO creation,
normal QEMU boot test, controlled-exception QEMU test, diagnostics upload, and
ISO artifact upload passed on the pushed 0.0.12 commit.
