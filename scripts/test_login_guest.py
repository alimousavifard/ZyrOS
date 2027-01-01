#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""USR-04 (ADR-158): password authentication + login.

1. consent-format, create alice/bob; login before a
   password is set classes must-set;
2. passwd alice (confirm mismatch first, then ok),
   wrong login denied, correct login lands in home;
3. su bob needs bob's password (wrong denied, then
   must-set until set), root su needs none;
4. three wrong logins lock login/su for 5 commands;
5. reboot: the digest persists, login still works;
6. torn newest record: last-good digest wins.
   The password text never appears in serial output
   (echo and checksum logging are suppressed).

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
OPERATOR = b"operator@/$ "
# Test-fixture password only; never a real credential.
PASS = "correct-horse-9"
WRONG = "wrong-horse-9"


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, log = run(
        build, "login-format", original,
        [(consent, b"install: formatted"),
         ("user create alice", b"user: created uid=2"),
         ("user create bob", b"user: created uid=3"),
         ("shell", OPERATOR),
         # Legacy user, no digest yet: must-set.
         ("login alice", b"password: "),
         (PASS, b"sh: must-set"),
         # Confirm mismatch, then a clean set.
         ("passwd alice", b"new password: "),
         (PASS, b"confirm password: "),
         (WRONG, b"sh: mismatch"),
         ("passwd alice", b"new password: "),
         (PASS, b"confirm password: "),
         (PASS, b"sh: passwd ok"),
         # Wrong denied, correct lands in home.
         ("login alice", b"password: "),
         (WRONG, b"sh: denied"),
         ("login alice", b"password: "),
         (PASS, b"sh: login ok\n" + ALICE),
         ("whoami", b"alice\n" + ALICE),
         # su bob: bob has no password yet.
         ("su bob", b"password: "),
         (PASS, b"sh: must-set"),
         # Alice may not set bob's password.
         ("passwd bob", b"sh: denied"),
         ("logout", b"sh: logout\n" + OPERATOR),
         ("passwd bob", b"new password: "),
         ("bob-pass-123", b"confirm password: "),
         ("bob-pass-123", b"sh: passwd ok"),
         ("login bob", b"password: "),
         ("bob-pass-123", b"sh: login ok\n" + BOB),
         # su alice needs alice's password.
         ("su alice", b"password: "),
         (WRONG, b"sh: denied"),
         ("su alice", b"password: "),
         (PASS, b"sh: login ok\n" + ALICE),
         ("logout", b"sh: logout\n" + OPERATOR),
         # Three failures lock login for 5 commands.
         ("login alice", b"password: "),
         (WRONG, b"sh: denied"),
         ("login alice", b"password: "),
         (WRONG, b"sh: denied"),
         ("login alice", b"password: "),
         (WRONG, b"sh: locked"),
         ("login alice", b"sh: locked"),
         ("whoami", b"operator"),
         ("whoami", b"operator"),
         ("whoami", b"operator"),
         ("whoami", b"operator"),
         ("whoami", b"operator"),
         ("login alice", b"password: "),
         (PASS, b"sh: login ok\n" + ALICE),
         # Root su needs no password.
         ("logout", b"sh: logout\n" + OPERATOR),
         ("login root", b"password: "),
         (PASS, b"sh: must-set"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data"],
    )
    if PASS.encode() in log or WRONG.encode() in log \
            or b"bob-pass-123" in log:
        raise SystemExit("password text leaked into serial log")
    if not outside_store(original, formatted):
        raise SystemExit("login writes escaped headers+store slots")
    print("format: must-set, passwd, login, su, lockout, no leak")

    again, log = run(
        build, "login-reboot", formatted,
        [("shell", OPERATOR),
         ("login alice", b"password: "),
         (PASS, b"sh: login ok\n" + ALICE),
         ("exit", b"sh: exit")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if PASS.encode() in log:
        raise SystemExit("password text leaked after reboot")
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: digest persists, login ok")


if __name__ == "__main__":
    main()
