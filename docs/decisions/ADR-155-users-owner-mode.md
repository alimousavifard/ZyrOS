# ADR-155 — Users and file owner/mode over the named-object store

Candidate for USR-02 (users/permissions over the
VFS-01 directory tree). Acceptance requires
exact-commit CI; the guest proof's CI wiring rides
the pending manual workflow package.

## Decision

1. A v6 record carries, after the v5 directory
   table (which may now be empty), a user table and
   a metadata table in the packed-region tail:
   marker, count, then entries. Users are capped at
   6 total including the built-ins root (uid 0, home
   `/`) and operator (uid 1, home
   `/home/operator`), which exist on every mount and
   are persisted verbatim once a v6 tail is written.
   A user entry is (uid, disabled flag, name, home);
   names are `[a-z]` then `[a-z0-9_-]`, at most 16
   bytes; uids are assigned monotonically and never
   reused (disable keeps the identity, uid, home
   and owned files). Metadata entries are capped at
   12: (path, owner uid, mode 0..=0o777) for paths
   that exist (table entry, legacy root object or
   `/`). Validation is exact: built-ins first and
   enabled, unique uid/name/home, metadata owners
   known, unique existing paths. The 404-byte
   packed region remains the tighter bound and
   refuses transactionally with `-ENOSPC`. Older
   kernels class v6 unsupported (FIX-02) and never
   overwrite it; legacy records decode unchanged,
   their files defaulting to owner root, mode 644
   (files) / 755 (directories).
2. Identity is operator-selected, never
   authenticated: there is no password, secret or
   login anywhere in the record, ABI or operator
   surface. The operator shell is trusted; `as
   <user> ...` selects whose mode bits apply. Root
   bypasses mode bits and cannot be disabled;
   operator is an ordinary user for access checks.
   A disabled user is denied everything. Enforcement
   uses owner bits when the uid owns the path, other
   bits otherwise (group bits persist for future
   groups; no groups exist yet), and every ancestor
   directory needs execute. Directory write needs
   write+execute on the directory. Creating a user
   provisions its home directory in the same append
   (default `/home/<name>`, creating `/home` when
   missing; a custom home's parent must exist),
   owned by the new user mode 755. Rename moves and
   delete/rmdir drops the metadata entry in the
   same append, so no orphan metadata can survive
   its file. Every mutation is the existing
   whole-state CRC append flushed before returning;
   a torn append is ignored and the previous
   user/metadata tables serve.
3. ABI v0.25 appends `STORE_USERS` (12), init-only,
   buffer `[subop][arg_len][arg][payload]` with
   subops create/list/disable/chmod/chown/check/
   read-as/write-as/meta and errno `EACCES` (13).
   List is paginated by user offset with whole
   entries only. Check returns 1 allow / 0 deny;
   read-as and write-as enforce in the kernel (a
   new write-as file is owned by the user mode 644,
   an existing file keeps owner/mode). Operator
   codes 52-58 add `user create|list|disable`,
   `fs chmod|chown` and `as <user> read|write
   <target> [text]` (write without text is the
   allow/deny check form); `fs stat` now also
   reports `uid=`/`mode=`. Init text grew to 6
   pages, so the frame claim moves 17 -> 18 (9
   segment pages, 14 user leaves) and the Buddy
   delta geometry moves 123/107/91 -> 124/108/92.
   The dispatcher context is unchanged (the users
   append kind reuses the VFS append shape).

## Consequences

- A bounded user table with homes, disable, and
  per-path owner/mode persists across reboots on
  virtio, AHCI and NVMe stores with the same crash
  semantics as the objects underneath, and mode
  bits are enforced on the operator `as` surface.
- No passwords, groups, ACLs, setuid, or per-process
  user context yet: processes still run under the
  operator's authority, so enforcement beyond the
  `as` surface appends later without changing the
  v6 table shape.
- Guest proof `scripts/test_users_guest.py` covers
  built-ins, create/list/disable, home provisioning,
  chmod/chown, allow/deny read+write, reboot
  persistence, a torn newest-record twin and a
  legacy 16-slot twin; it is not CI-wired yet, so
  STATUS stays candidate.
