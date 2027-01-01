# ADR-156 — Interactive shell over the VFS

Candidate for SHL-01 (interactive shell over the
VFS-01 tree with USR-02 enforcement). Acceptance
requires exact-commit CI; the guest proof's CI
wiring rides the pending manual workflow package.

## Decision

1. The shell is a session in init over the existing
   operator console line surface (serial and PS/2
   feed the same line path), not a new process or
   syscall. Operator codes 59-73 append: `shell`
   enters as operator in `/`; `pwd`, `cd`, `ls`,
   `cat`, `echo <text> > <path>`, `mkdir`, `rmdir`,
   `rm`, `mv`, `stat`, `whoami`, `su`, `history`,
   `help` (session form) and `exit` are session
   commands. The prompt is `<user>@<cwd>$ `.
   Shell-only commands refuse outside a session and
   non-shell operator commands refuse inside one,
   so the trusted operator surface and the shell
   never interleave ambiguously. Session state
   (cwd, user, an 8-entry history ring truncated to
   28 bytes per entry so the listing is one console
   write) is init-local and never persisted.
2. Relative paths resolve lexically in init against
   the cwd (`.` stays, `..` pops, root stays root);
   the VFS only ever sees absolute paths inside the
   VFS-01 caps. Identity remains operator-selected,
   never authenticated: `su` checks existence and
   enabled state through the user list and lands in
   the home directory when readable. USR-02 mode
   bits apply to the session user through the
   existing kernel enforcement: read-as/write-as
   for `cat`/`echo`, access checks for
   `ls`/`cd`/`stat` (read) and parent-directory
   write for `mkdir`/`rmdir`/`rm`/`mv`. Shell-created
   directories and files are owned by the session
   user; root bypasses mode bits; denial writes
   nothing. The reserved `fabric.key` basename
   refuses in the shell as on the `fs` surface.
3. Init text grew 6 -> 9 pages with the shell, so
   the frame claim moves 18 -> 21 (12 segment pages,
   17 user leaves), the Buddy delta geometry moves
   124/108/92 -> 127/111/95, and the per-process ELF
   mapped-bytes quota rises 40 -> 48 KiB (init is
   ~41 KiB total memsz; the 15-page and 24-frame
   bounds are unchanged and still enforced on init
   at boot). No ABI version change: the shell rides
   operator codes and the existing store syscalls.

## Consequences

- A user can boot, enter the shell, switch identity,
  navigate directories with relative paths and work
  with files under mode-bit enforcement, with the
  same crash semantics as the store underneath.
- Still no authentication, groups, pipes,
  redirection beyond `echo >`, globbing, scripting
  or per-process user context; those append later
  without changing the session shape.
- Guest proof `scripts/test_shell_guest.py` covers
  session entry/exit, prompt, relative paths,
  mkdir/echo/cat/ls/stat/mv/rm, history, permission
  denial as another user, owner write, root read
  and reboot persistence; it is not CI-wired yet,
  so STATUS stays candidate.
