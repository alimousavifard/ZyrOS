# ADR-118: General persistent storage service — named objects (FS-01)

Status: FS-01 accepted: merged to `main` as
`c8884ab` (34 profiles, version stays `0.2.0`).
ARCH-01 + PERF-12 is accepted: merged to `main` as
`f6c047a`. This package is based on `f6c047a` and
bundles that acceptance record (decisions index,
STATUS, CHANGELOG, ADR-117 status line).

## Context

Persistent state was exactly one value: the 64-byte
`note`, plus boot counter and node identity, in the
NV-07 append-slot record (16 CRC sectors, last-good
wins, flush per append, FIX-02 mount states, RES-01
storage quota, REC-01 read-only degradation). Any
second persistent value — service configuration,
operator data, future Fabric state — had nowhere
honest to live. FS-01 generalizes the store to named
objects (small files) without weakening any of those
semantics and without a second on-disk structure to
keep crash-consistent with the first.

## Decision 1: objects live inside the record (v3)

A record with at least one object encodes as format
version 3: the packed object region occupies the
sector tail at bytes 108..512 (404 bytes, formerly
zero padding) as `[count u8][name_len u8, data_len
u8, name, data]...` with zero padding after. Bounds:
at most 8 objects, names 1..=16 bytes (first
`[a-z0-9]`, rest `[a-z0-9._-]`, flat namespace, no
separators), data 0..=192 arbitrary bytes, packed
total within the 404-byte region. Decode validates
the region exactly (count bound, name contract,
uniqueness, data bound, zero padding); any deviation
is `Corrupt`, like every other field. A v3 sector
must carry objects and a node identity; v1/v2
sectors must keep a zero region.

Every mutation (`fs put` create/replace, `fs rm`
delete) appends one whole-state record — identity,
boot count, note and all objects together — to the
next slot and flushes before returning, through the
same request queue, I/O deadlines and REC-01
containment as a note write. Crash safety is
therefore inherited, not re-argued: a torn newest
append fails CRC and the last-good record (with its
objects) wins; slots wrap over the oldest only.
Boot and note appends preserve objects by
construction (the packed region rides in `Record`).

Compatibility is deliberate in both directions. A
record with no objects still encodes as v2, so a
disk that never used objects — including every demo
disk — stays byte-compatible with older kernels,
and deleting the last object returns the disk to v2
form. A v3 disk is an intact unknown version to an
older kernel, which serves it read-only recovery
under FIX-02 and never overwrites the newer
identity. No extra sectors are read at mount, so
mount accounting and the demo pins are unchanged
except the help line (below).

Alternatives rejected: a separate object log in
sectors past the slot ring (a second crash-consistency
domain, extra mount reads moving exact request pins,
and object/identity divergence after a torn write);
fixed-size object slots in the sector (wastes the
region: 4x80 or 8x32 instead of a shared 404-byte
pool with 192-byte objects).

## Decision 2: ABI v0.16 appends store ops, no new number

`store` gains `STORE_FS_PUT` 2, `STORE_FS_GET` 3,
`STORE_FS_LIST` 4, `STORE_FS_DELETE` 5, init-only
like the note, over a writable 256-byte
`FS_BUFFER_BYTES` buffer (rdx = input length; put
input `[name_len][name][data]`, get/delete input the
name, list rdx = 0 returning `name:len` entries).
`ENOSPC` 28 appends for capacity. Refusal order
mirrors the note: shape `-EINVAL`, buffer `-EFAULT`,
mount/model class (`-EPERM` recovery/read-only with
the exact mount state logged, `-ENOSPC` full,
`-ENOENT` missing), then the RES-01 storage quota
(`-EAGAIN`; put charged by data bytes, delete by
name bytes, get/list by the read request quota),
then device I/O (`-EIO`/`-ETIMEDOUT` contained,
mount degraded, last-good objects keep serving
reads). Every refusal appends nothing. The SDK
gains `store_fs_put/get/list/delete` over the
caller buffer; the ABI compat gate pins v0.16.

## Decision 3: operator commands

`fs put <name> <text>`, `fs get <name>`, `fs ls`,
`fs rm <name>` (codes 30..=33, after NetStopped)
execute in Rust init over the SDK. Replies:
`fs: stored`, `fs: <name>=<data>`,
`fs: <name:len ...>` / `fs: empty`, `fs: removed`,
and classed `fs: missing` / `fs: refused` /
`fs: busy` / `fs: full` / `fs: error`; init keeps
serving after each. The help line gains `fs`
(+3 bytes), moving the derived console-byte pins
967 -> 970 and 973 -> 976 exactly (demo verdict,
runtime model, checker, fixtures, cross-layer reply
table); no other demo count moves. Kernel evidence
is `[RT-STORE-FS] op=... result=ok|refused ...`
with seq/name/len/objects or class/errno (and mount
for the read-only class); the note records are
unchanged.

## Honest limits

Objects are small by design: 8 names sharing 404
packed bytes in one sector, no directories, no
multi-sector or streaming files, no per-object
metadata, no access control beyond init-only (a
future storage service inherits the model shape).
Operator `fs put` text is printable ASCII bounded by
the 128-byte console line; binary data up to 192
bytes is an SDK/API capability only. The whole-state
append rewrites the sector per mutation — right at
this scale, wrong for large files; a real filesystem
is a later package, not a silent widening of this
one. Present-NIC demo remains a local slirp/watchdog
limit class; exact-commit CI (34 profiles) is the
gate.

## Evidence

Local evidence is recorded in STATUS.md (FS-01
section): storage host model, ABI compat, cross-layer
contracts, Python suite, metadata, footprint and
inventory, serial guest proof
(`scripts/test_fs_guest.py`: put/get/ls/rm and
overwrite, reboot persistence with the same identity,
torn-append last-good, corrupt and
unsupported-version recovery refusal with the disk
byte-unchanged), storage fault injection, and the
no-NIC demo. `scripts/test_fs_guest.py` is
local/manual like the quota guest proof (operator-
paced serial guest); CI wiring is a follow-up, not
claimed here.
