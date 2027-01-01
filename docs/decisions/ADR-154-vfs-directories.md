# ADR-154 — Directories and paths over the named-object store

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, VFS-01). Acceptance requires
exact-commit CI; the guest proof's CI wiring rides
the pending manual workflow package.

## Decision

1. A v5 record carries a directory table in the
   packed-region tail, after the FS-01 small entries
   and the optional STO-19 big-object descriptor:
   marker, entry count, then up to 12 entries of
   (kind, path) for directories and files. Paths are
   absolute, at most 63 bytes and 4 components, each
   component a valid object name, so `.`, `..`, empty
   components and trailing slashes are
   unrepresentable. Validation is exact: unique
   paths, unique file basenames, every non-root
   parent a directory entry, every file entry backed
   by a small or big object, and no root directory
   shadowing a legacy flat object. Removing the last
   entry drops the record back to v2/v3/v4 form;
   older kernels class v5 unsupported (FIX-02) and
   never overwrite it; legacy records decode
   unchanged and their flat objects appear in `/`.
2. Every mutation (mkdir, rmdir-empty, put, delete,
   rename within one directory) is the existing
   whole-state append: object bytes, descriptor and
   directory table change in one CRC record, flushed
   before returning, so a torn append is ignored and
   the previous last-good table serves. Putbig in a
   directory keeps the STO-19 order (chunks, flush,
   header last, flush, readback). The flat FS-01
   surface becomes root-scoped: a same-basename file
   in a directory conflicts classed instead of being
   silently aliased. File basenames stay unique
   across directories in this increment because the
   backing namespace is still the flat object store.
3. ABI v0.24 appends `STORE_FS_VFS` (11), init-only,
   buffer `[subop][path_len][path][payload]` with
   subops mkdir/rmdir/list/stat/rename/put/get/
   delete/putbig/getbig and errnos `EEXIST`,
   `ENOTDIR`, `EISDIR`, `ENOTEMPTY`. List is
   paginated by child offset with whole entries
   only, never truncated. Operator codes 48-51 add
   `fs mkdir|rmdir|stat|mv`; put/get/rm/ls/putbig/
   getbig also accept absolute paths. Init grew one
   rodata page, so the frame claim moves 16 -> 17
   (8 segment pages, 13 user leaves) and the Buddy
   delta geometry moves 122/106/90 -> 123/107/91.

## Consequences

- A bounded directory tree persists across reboots
  on virtio, AHCI and NVMe stores with the same
  crash semantics as the objects underneath.
- No permissions, users, links, cross-directory
  rename or duplicate basenames yet; those append
  later without changing the v5 table shape.
- Guest proof `scripts/test_vfs_guest.py` covers
  nested mkdir, small+big files in directories,
  list/stat/rename, classed refusals, reboot
  persistence, a torn newest-record twin and a
  legacy 16-slot twin; it is not CI-wired yet, so
  STATUS stays candidate.
