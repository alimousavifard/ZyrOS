# SHL-01 — Interactive shell over the VFS

An operator shell session over the VFS-01 directory
tree with USR-02 mode enforcement (ADR-156). The
session lives in init over the existing operator
console line surface, so serial and PS/2 keyboard
input drive the same shell. Session state (cwd,
current user, history) is init-local and never
persisted; files persist through the store exactly
as before.

## Session

`shell` enters a session as `operator` in `/` and
prints a prompt with user and cwd:

```
operator@/$ su alice
alice@/home/alice$ mkdir docs
alice@/home/alice$ cd docs
alice@/home/alice/docs$ echo hello shell > note
alice@/home/alice/docs$ cat note
hello shell
alice@/home/alice/docs$ exit
```

Commands: `pwd`, `cd [path]` (no argument goes to
the current user's home), `ls [path]`, `cat <path>`,
`echo <text> > <path>` (also `><path>`), `mkdir`,
`rmdir` (empty only), `rm`, `mv <from> <to>` (same
directory, VFS-01), `stat`, `whoami`,
`su <user>`, `history`, `help`, `exit`.
Shell-only commands refuse `sh: not active` outside
a session; inside a session, non-shell operator
commands refuse `sh: unknown` (exit first).
History is a bounded ring of the last 8 lines, each
truncated to 28 bytes; the console line itself
stays bounded by the operator surface.

## Paths

Relative paths resolve lexically against the cwd:
`.` stays, `..` pops one component (root stays
root). The resolved path must fit the VFS-01 caps
(63 bytes, 4 components) or the command refuses
`sh: refused`. The VFS only ever sees absolute
paths. The reserved `fabric.key` basename refuses
in every shell command that could read or move it.

## Identity and permissions

Identity is **operator-selected, never
authenticated**: `su <user>` checks only that the
user exists and is enabled, then lands in their
home directory when it exists and is readable
(otherwise `/`). There is no password or login.

USR-02 mode bits apply to the session user: `cat`
and `echo >` go through the kernel read-as/write-as
enforcement (a new file is owned by the session
user mode 644), `ls`/`cd`/`stat` need read access,
and `mkdir`/`rmdir`/`rm`/`mv` need write access on
the parent directory. A directory created in the
shell is owned by the session user. Root bypasses
mode bits, as in USR-02. Denial is `sh: denied` and
writes nothing.

Operator codes 59-73 (`shell` plus the session
commands); no new syscall or ABI version.

Guest proof: `scripts/test_shell_guest.py` (not
CI-wired yet; STATUS candidate).

USR-04 (ADR-158): `login <user>`, `logout` and
`passwd <user>` (operator codes 75-77); the
password is the next line in kernel secret-line
mode (code 78, no echo/checksum/history). `su`
requires the target password unless root.

SVC-02 (ADR-159): `service define|list|status|
start|stop|restart|enable|disable` (operator
code 79) manages persisted service units; see
`docs/SERVICE_UNITS.md`. Root may act on any
unit, other sessions only on their own.

USR-05 (ADR-161): `groups` shows the session
user's primary/additional gids; `chmod <mode>
<path>` and `chgrp <group> <path>` (operator
codes 83-85) are owner-or-root, and a non-root
owner may chgrp only to a group they belong to.
`group list|create|add|remove|primary` inside a
session is root/operator only. Group mode bits
apply through the kernel owner/group/other
decision; `stat` reports `uid= gid= mode=`.
