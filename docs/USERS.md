# USR-02 — Users and file owner/mode

Users, homes, disable, and per-path owner/mode over
the VFS-01 directory tree (ADR-155). The persistent
shape is a v6 record: small entries, optional
big-object descriptor, directory table (possibly
empty), then a user table (at most 6 users including
built-ins) and a metadata table (at most 12
owner/mode entries) in the packed-region tail. The
404-byte region is the tighter bound; capacity
refuses transactionally.

## Identity model

Identity is **operator-selected, never
authenticated**: there is no password, secret or
login in the record, ABI or operator surface. The
operator shell is trusted; `as <user> ...` selects
whose mode bits apply.

- Built-ins on every mount: root (uid 0, home `/`,
  bypasses mode bits, cannot be disabled) and
  operator (uid 1, home `/home/operator`, an
  ordinary user for access checks).
- Created users get monotonic uids (never reused),
  a provisioned home directory owned by them mode
  755 (default `/home/<name>`, creating `/home`
  when missing), and can be disabled: identity,
  uid, home and owned files stay, access checks
  deny everything.
- Legacy files default to owner root, mode 644
  (files) / 755 (directories).

## Enforcement

Owner bits apply when the uid owns the path, group
bits when the uid is a member of the path's group,
other bits otherwise (USR-05, below). Every ancestor directory
needs execute; directory write needs write+execute
on the directory. `as <user> read <target>` returns
the file only when allowed; `as <user> write
<target>` is the allow/deny check form and `as
<user> write <target> <text>` writes only when
allowed (a new file is owned by the user mode 644,
an existing file keeps owner/mode). Denial is
`as: denied` and appends nothing.

## Operator surface

```
user list
user create alice
user create carol /home/carol
user disable bob
fs stat /home/alice/secret
fs chmod 600 /home/alice/secret
fs chown alice /home/alice/secret
as alice write /home/alice/secret s3cret
as bob read /home/alice/secret
as bob write /home/alice/secret
```

Targets for chmod/chown/as may be `/`, an absolute
path, or a flat root name. Refusals are classed
replies: `user: exists|missing|denied|full|refused`,
`fs: denied`, `as: denied`, plus the VFS-01 classes.

## Crash semantics

Every mutation (create, disable, chmod, chown,
write-as) is one whole-record append flushed before
returning. A torn append fails CRC, is ignored at
scan, and the previous user/metadata tables serve
with the mount degraded. Rename moves and
delete/rmdir drops metadata in the same append.
Writes stay inside the armed store slot window on
virtio, AHCI and NVMe; GPT, ESP and reserved
partitions are never written. Older kernels class
v6 unsupported and never overwrite it.

## Process uid (USR-03)

Every process descriptor carries a uid: init and
legacy/supervised services are root (0), children
inherit their parent's uid, and only init/root may
fix another enabled user's uid at spawn
(`spawn-as <user>`, operator code 74, runs the
uid-probe image under that uid). The uid is
immutable for the process lifetime except a root
`setuid` transition, audited as `[RT-UID]`; a
non-root `setuid` is refused `-EPERM` and root
dropping uid has no way back. Store/VFS syscalls
enforce the caller uid in the kernel: read/stat/
list/meta need read access, existing-file writes
need write access, create/delete/rename/mkdir/
rmdir need write+execute on the parent, new paths
are owned by the caller (644/755), listings hide
unreadable children, and the reserved `fabric.key`
is root-only for every op whatever its owner/mode.
Root bypasses mode bits; a disabled or unknown
caller uid is denied everything. Note/format/
install-format/GPT-repair and user create/disable/
chmod/chown stay init/root-only, and check/read-as/
write-as may name only the caller unless root, so
no process can borrow another identity through
`as`. Identity is still operator-selected, never
authenticated: no password, secret or login.

## ABI

ABI v0.26 (USR-02 `STORE_USERS` 12; USR-03
`getuid` 21, `setuid` 22, `spawn_as` 23), errno
`EACCES`; see `docs/ABI_SDK.md` and the numbers
module for the buffer contract. List pages by user
offset with whole `uid:name:home:state` entries,
never truncated.

Guest proofs: `scripts/test_users_guest.py` and
`scripts/test_uid_guest.py` (not CI-wired yet;
STATUS candidate).

USR-04 (ADR-158) adds passwords: record v7 salted
iterated SHA-256 digests, shell `login`/`logout`/
`passwd`, `su` needs the target password unless
root, legacy users class must-set, 3 failures lock
login/su for 5 commands. ABI v0.27 (`STORE_USERS`
subops 10 passwd, 11 auth, 12 secret-next).
Guest proof: `scripts/test_login_guest.py`.

## Groups and group permissions (USR-05)

Persistent groups (ADR-161): record v10 carries a
group table (at most 8 groups including built-in
root gid 0 and operator gid 1; member/primary
masks over append-only user indices; monotonic
gid, unique name) between the user and metadata
tables, and metadata entries carry a gid. Legacy
records synthesize one personal group per user
(gid == uid, sole member/primary); creating a user
alone does not materialize the table (the packed
404-byte region is the bound), an explicit group
operation or `chgrp` materializes v10, and once
materialized a new user gains a personal group
when room/name allow, else primary falls back to
the operator group. Every user has exactly one
primary group plus any additional memberships;
root membership is fixed to the root group.

Enforcement is owner/group/other precedence on the
target and every ancestor directory: owner bits
for the owner (even if also a member), else group
bits for members of the path gid, else other bits.
A new path created by a non-root caller defaults
to owner = caller, gid = caller's primary group;
root creations keep root/root 644/755; existing
files keep owner/gid/mode on write. `chmod`
preserves owner/gid, `chown` preserves an explicit
gid (on legacy records the implicit gid follows
the new owner's primary), `chgrp` preserves
owner/mode. Removing a user's primary group is
refused; group ops that cannot fit the packed
region refuse `group: full` and append nothing.

```
group list
group create team
group add bob team
group primary bob team
group remove bob team
fs chgrp team /home/alice/shared
fs stat /home/alice/shared
```

Shell: `groups` (primary/additional gids),
`chmod <mode> <path>` and `chgrp <group> <path>`
(owner-or-root; a non-root owner may chgrp only
to a group they belong to), and `group ...`
inside a root/operator session only. ABI v0.30
(`STORE_USERS` subops 13-20; meta-group reports
`uid:gid:mode`, groups-of reports
`primary:additional`). Guest proof:
`scripts/test_groups_guest.py`.
