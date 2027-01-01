# VFS-01 — Directories and paths

Directories and absolute paths over the FS-01/STO-19
named-object store (ADR-154). The persistent shape is
a v5 record: small entries, optional big-object
descriptor, then a directory table of at most 12
(kind, path) entries in the packed-region tail.

## Path contract

- Absolute paths only: `/a/b/file`, at most 63 bytes,
  at most 4 components, each component a valid object
  name (`[a-z0-9]` then `[a-z0-9._-]`, 1-16 bytes).
  `.`, `..`, empty components, trailing slashes and
  relative paths are invalid by construction.
- `/` is the root: list/stat target only. Legacy
  flat objects (no table entry) appear in the root.
- File basenames are unique across directories in
  this increment (the backing namespace is flat);
  a conflict refuses `-EEXIST`.
- Rename is within one directory only.

## Operator surface

```
fs mkdir /docs
fs mkdir /docs/notes
fs put /docs/notes/todo ship-it
fs putbig /docs/blob 900
fs ls /            fs ls /docs
fs stat /docs/blob
fs get /docs/notes/todo
fs getbig /docs/blob
fs mv /docs/notes/todo /docs/notes/done
fs rm /docs/notes/done
fs rmdir /docs/notes
```

Refusals are classed replies: `fs: exists`,
`fs: missing`, `fs: not-dir`, `fs: is-dir`,
`fs: not-empty`, `fs: full`, `fs: refused`
(read-only mount / reserved `fabric.key` basename).

## Crash semantics

Every mutation is one whole-record append flushed
before returning (putbig: chunks first, header
last). A torn append fails CRC, is ignored at scan,
and the previous directory table serves with the
mount degraded. Writes stay inside the armed store
slot window on virtio, AHCI and NVMe; GPT, ESP and
reserved partitions are never written.

## ABI

ABI v0.24 `STORE_FS_VFS` (11), init-only; see
`docs/ABI_SDK.md` and the numbers module for the
buffer contract. List pages by child offset with
whole `name:kind:size` entries, never truncated.

`fs stat` also reports owner/group/mode
(`uid=`/`gid=`/`mode=`, USR-02/USR-05; see
`docs/USERS.md`).

Guest proof: `scripts/test_vfs_guest.py` (not
CI-wired yet; STATUS candidate).

<!-- CI rerun note: exact-head QEMU job failed once at ~12m with no public log; rerunning unchanged code to distinguish flake from regression. -->
