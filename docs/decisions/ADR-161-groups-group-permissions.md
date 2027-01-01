# ADR-161 — Groups and group permissions

Candidate for USR-05 (bounded persistent groups,
primary/additional membership and group mode bits
over the USR-02 owner/mode model). Acceptance
requires exact-commit CI; the guest proof's CI
wiring rides the pending manual workflow package.

## Decision

1. Record v10 carries a group table between the
   user table and the metadata table: at most 8
   groups including the built-in root (gid 0) and
   operator (gid 1) groups. An entry is gid (u16),
   member mask, primary mask (both over user-table
   indices, which are append-only and stable) and
   a name of at most 16 bytes under the user-name
   contract. Gids are monotonic and never reused;
   names and gids are unique. The validator
   rejects duplicate gid/name, bad built-ins,
   masks naming unknown users, a primary mask
   that is not a subset of the member mask, any
   user without exactly one primary group, root
   membership outside the root group, and metadata
   naming an unknown gid — even with a repaired
   CRC. Metadata entries in v10 carry a gid
   between mode and path; a v10 record always
   carries the password, unit and log tail tables
   (possibly empty) so offsets stay unambiguous.
   Older kernels class v10 unsupported (FIX-02)
   and never overwrite it.
2. Legacy records without a group table decode
   with synthesized groups: one personal group
   per user (gid == uid, name == user name, sole
   member and primary), built-ins included.
   Creating a user alone does not materialize the
   table — the synthesized personal group is
   already persistent through the user table, and
   materializing on every create overflowed the
   packed 404-byte region on packed-tight stores
   (USR-03). An explicit group operation or
   `chgrp` materializes v10; once materialized,
   every later mutation preserves it, and a newly
   created user then gains a personal group when
   the table has room and the name is free,
   otherwise their primary falls back to the
   operator group instead of failing the create.
3. Access is owner/group/other precedence: owner
   bits when the caller owns the path (even when
   also a group member), else group bits when the
   caller is a member of the path's gid, else
   other bits — for the target and every ancestor
   directory's execute check. Root bypasses mode
   bits, disabled users are denied everything,
   and `fabric.key` stays root-only whatever its
   owner/group/mode. A new path created by a
   non-root caller is owned by the caller with
   gid = the caller's primary group (VFS, flat fs
   and write-as alike); root creations keep the
   legacy root/root 644/755 default, and writing
   an existing file preserves owner/gid/mode.
   `chmod` preserves owner and gid; `chown`
   preserves an explicit gid, while on a legacy
   record the implicit gid follows the new
   owner's primary group (it was never assigned).
4. ABI v0.30 appends `STORE_USERS` subops 13–20,
   no new syscall number: 13 group-create (arg
   group name, returns gid), 14 group-list
   (paginated whole `gid:name:members:primary`
   entries, member/primary uids comma-joined or
   `-`), 15 group-add, 16 group-remove (removing
   a primary group is `-EACCES`), 17 group-primary
   (adds membership if needed), 18 chgrp (arg
   path, payload group), 19 meta-group
   (`uid:gid:mode`; the subop 9 `uid:mode` format
   is unchanged), 20 groups-of
   (`primary_gid:additional_csv_or_-`).
   Group administration and chgrp are init/root
   only like create/chmod/chown; group-list,
   meta-group and groups-of serve last-good.
   Root membership is fixed: add/remove/primary
   naming root are refused.
5. Operator surface: `group list`, `group create
   <name>`, `group add|remove|primary <user>
   <group>` (code 81), `fs chgrp <group> <target>`
   (code 82). Shell: `groups`, `chmod <mode>
   <path>`, `chgrp <group> <path>` (codes 83–85),
   plus `group ...` inside a session for
   root/operator sessions only. Shell chmod/chgrp
   are owner-or-root; a non-root owner may chgrp
   only to a group they belong to. `fs stat` and
   shell `stat` now report `uid= gid= mode=`.

## Consequences

- The packed region is the hard bound: group
  table plus per-entry gid bytes share 404 bytes
  with objects, users, digests, units and the log
  ring. Group operations that cannot fit refuse
  transactionally with `group: full` and append
  nothing; log eviction still protects filesystem
  mutations, and a grouped record keeps an empty
  log table rather than dropping the tails.
- No group deletion and no ACLs in this
  increment; membership is capped by the 6-user
  table and the 8-group cap, both format bounds.
- The group commands grew init text 12 -> 14
  pages (18 segment pages, frame claim 25 -> 27,
  Buddy delta 131/115/99 -> 133/117/101); the ELF
  page quota rises 16 -> 18, the frame quota
  25 -> 27, the mapped-bytes quota 60 -> 68 KiB
  and the ELF file cap 72 -> 80 KiB (init file
  ~74 KiB, mapped memsz ~65 KiB).
- Guest proof `scripts/test_groups_guest.py`
  covers synthesized built-in/personal groups,
  default gid on create, group-bit allow/deny for
  member and other, refused duplicate/unknown/
  root/primary-removal edits, shell
  groups/chmod/chgrp with membership denial,
  primary-group default gid, reboot persistence,
  a torn membership append serving last-good, and
  a legacy 16-slot twin; its CI wiring rides the
  pending manual workflow package, so STATUS
  stays candidate until exact-commit CI.
