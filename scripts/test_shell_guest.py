#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""SHL-01 (ADR-156): interactive shell over VFS.

USR-04: su needs the target password (fixture
passwords below), root su needs none.

1. consent-format a ready disk, create alice/bob,
   enter the shell as operator, `su alice` lands in
   her home, mkdir/echo/cat/ls/stat with relative
   paths, mv/rm/rmdir, history, pwd/whoami;
2. chmod 600 the note outside the shell, then in
   the shell `su bob` is denied cat and echo-write,
   `su alice` (owner) writes and reads, root reads;
3. exit returns to the operator surface, shell-only
   commands refuse outside a session;
4. reboot: the file persists and a fresh shell
   session reads it back.

Not part of CI yet (manual workflow package); run
after building the serial ISO (see
test_install_format.py).
"""
from pathlib import Path

from test_data_store import outside_store, run
from test_install_format import SUFFIX, ready_disk

ALICE = b"alice@/home/alice$ "
BOB = b"bob@/home/bob$ "
ROOT = b"root@/$ "


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "shell-format", original,
        [(consent, b"install: formatted"),
         ("pwd", b"sh: not active"),
         ("user create alice", b"user: created uid=2"),
         ("user create bob", b"user: created uid=3"),
         ("shell", b"operator@/$ "),
         ("whoami", b"operator\noperator@/$ "),
         ("passwd alice", b"new password: "),
         ("alice-pass-1", b"confirm password: "),
         ("alice-pass-1", b"sh: passwd ok"),
         ("passwd bob", b"new password: "),
         ("bob-pass-123", b"confirm password: "),
         ("bob-pass-123", b"sh: passwd ok"),
         ("passwd root", b"new password: "),
         ("root-pass-12", b"confirm password: "),
         ("root-pass-12", b"sh: passwd ok"),
         ("su alice", b"password: "),
         ("alice-pass-1", ALICE),
         ("pwd", b"/home/alice\n" + ALICE),
         ("mkdir docs", b"sh: ok\n" + ALICE),
         ("cd docs", b"alice@/home/alice/docs$ "),
         ("echo hello shell > note", b"sh: ok"),
         ("cat note", b"hello shell\n"),
         ("ls", b"note:file:11"),
         ("stat note", b"/home/alice/docs/note file:11 uid=2 gid=2 mode=644"),
         ("mv note memo", b"sh: ok"),
         ("cat memo", b"hello shell\n"),
         ("echo second > ../top", b"sh: ok"),
         ("cd ..", ALICE),
         ("cat top", b"second\n"),
         ("ls docs", b"memo:file:11"),
         ("rm top", b"sh: ok"),
         ("history", b"1 mv note memo"),
         ("help", b"sh: pwd cd ls cat echo"),
         ("boguscmd", b"sh: unknown"),
         ("exit", b"sh: exit"),
         ("pwd", b"sh: not active"),
         ("fs chmod 600 /home/alice/docs/memo", b"fs: ok"),
         ("shell", b"operator@/$ "),
         ("su bob", b"password: "),
         ("bob-pass-123", BOB),
         ("cat /home/alice/docs/memo", b"sh: denied"),
         ("echo pwned > /home/alice/docs/memo", b"sh: denied"),
         ("mkdir /home/alice/evil", b"sh: denied"),
         ("su alice", b"password: "),
         ("alice-pass-1", ALICE),
         ("echo owner-write > docs/memo", b"sh: ok"),
         ("cat docs/memo", b"owner-write\n"),
         ("su root", b"password: "),
         ("root-pass-12", ROOT),
         ("cat /home/alice/docs/memo", b"owner-write\n"),
         ("su ghost", b"sh: missing"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("shell writes escaped headers+store slots")
    print("format: shell session, relative paths, deny/allow, exit")

    again, _ = run(
        build, "shell-reboot", formatted,
        [("shell", b"operator@/$ "),
         ("su alice", b"password: "),
         ("alice-pass-1", ALICE),
         ("cat docs/memo", b"owner-write\n"),
         ("ls docs", b"memo:file:11"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: shell file persists")


if __name__ == "__main__":
    main()
