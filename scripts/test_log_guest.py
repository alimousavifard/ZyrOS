#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""LOG-01 (ADR-160): persistent system log.

1. consent-format logs install_ok; a wrong login
   logs login_fail_<user>, a correct one
   login_ok_<user> (never the password);
2. `log` as a non-root/operator session is denied
   and logs a perm deny_<user> event; as operator
   it lists the ring, `log warn` filters by level
   and `log tail 2` keeps only the newest two;
3. repeated denied `log` commands wrap the ring:
   the oldest events (install_ok) drop out;
4. reboot: the boot event rides the boot append
   with boot=2 and the ring persists;
5. torn newest record: the last-good ring serves.

Not part of CI yet (manual workflow package); run
after building the serial ISO (see
test_install_format.py).
"""
from pathlib import Path

from test_data_store import outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import SUFFIX, ready_disk

ALICE = b"alice@/home/alice$ "
OPERATOR = b"operator@/$ "
# Test-fixture password only; never a real credential.
PASS = "correct-horse-9"
WRONG = "wrong-horse-9"


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, log = run(
        build, "log-format", original,
        [(consent, b"install: formatted"),
         ("user create alice", b"user: created uid=2"),
         ("shell", OPERATOR),
         ("passwd alice", b"new password: "),
         (PASS, b"confirm password: "),
         (PASS, b"sh: passwd ok"),
         ("login alice", b"password: "),
         (WRONG, b"sh: denied"),
         ("login alice", b"password: "),
         (PASS, b"sh: login ok\n" + ALICE),
         # Non-root/operator session: log is denied
         # and the denial itself is logged.
         ("log", b"sh: denied\n" + ALICE),
         ("logout", b"sh: logout\n" + OPERATOR),
         ("log", b"install install_ok"),
         ("log warn", b"warn login login_fail_alice"),
         ("log tail 2", b"perm deny_alice"),
         # Wrap the 6-entry ring with denied events.
         ("login alice", b"password: "),
         (PASS, b"sh: login ok\n" + ALICE),
         ("log", b"sh: denied"),
         ("log", b"sh: denied"),
         ("log", b"sh: denied"),
         ("log", b"sh: denied"),
         ("log", b"sh: denied"),
         ("log", b"sh: denied"),
         ("logout", b"sh: logout\n" + OPERATOR),
         ("log tail 6", b"perm deny_alice"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data", b"[RT-LOG] op=append result=ok"],
    )
    if PASS.encode() in log or WRONG.encode() in log:
        raise SystemExit("password text leaked into serial log")
    # After the wrap the oldest event is gone: the
    # final listing segment must not name it. The
    # earlier `log` output does, so check only the
    # tail after the last login_ok marker.
    tail = log.rsplit(b"login_ok_alice", 1)[-1]
    if b"install_ok" in tail:
        raise SystemExit("ring did not wrap: install_ok still listed")
    if not outside_store(original, formatted):
        raise SystemExit("log writes escaped headers+store slots")
    print("format: install/login/perm events, filter, tail, wrap, no leak")

    again, log = run(
        build, "log-reboot", formatted,
        [("shell", OPERATOR),
         ("log tail 1", b"boot=2 info boot boot"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: boot event persisted with boot=2")

    # Torn newest record: flip one byte in the
    # highest-sequence record; the previous ring
    # must serve (the next boot appends its own
    # boot event over the torn slot).
    torn = bytearray(again)
    newest = max(
        (slot for slot in range(len(torn) // SECTOR)
         if torn[slot * SECTOR:slot * SECTOR + 8] == b"ZYROSFS1"),
        key=lambda slot: int.from_bytes(
            torn[slot * SECTOR + 16:slot * SECTOR + 24], "little"),
    )
    torn[newest * SECTOR + 200] ^= 0xFF
    run(
        build, "log-torn", bytes(torn),
        [("shell", OPERATOR),
         ("log", b"perm deny_alice"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data"],
    )
    print("torn record: last-good ring serves")


if __name__ == "__main__":
    main()
