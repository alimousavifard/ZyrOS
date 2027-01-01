#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""USR-05 (ADR-161): groups and group permissions.

1. consent-format a ready disk: built-in root/operator
   groups are synthesized, alice/bob each get a
   personal group (gid == uid) as primary, and a new
   file defaults to the creator's primary gid;
2. chmod 640 denies bob/operator; creating `team`
   materializes the group table, `fs chgrp team` plus
   `group add bob team` lets bob read through the
   group bits (not write), operator (other) stays denied,
   chmod 660 lets bob write; duplicate group, unknown
   user and root membership edits are refused;
3. shell: `groups` shows primary/additional, alice
   chmod/chgrp her own file (chgrp to a group she is
   not in is denied, allowed after she is added), bob
   is denied once the gid is alice's again;
4. `group primary bob team` makes bob's new file
   default to the team gid and removing his primary
   group is refused;
5. reboot: groups, membership, primary, gid/mode and
   allow/deny persist, bytes outside headers+store
   slots unchanged;
6. torn newest record: the group-add-operator append
   is ignored, the previous membership serves
   degraded and operator is denied again;
7. legacy raw disk: built-ins, personal groups,
   group create/add, chgrp and group-bit allow/deny
   work on the 16-slot store.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
from pathlib import Path

from test_data_store import outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import SUFFIX, ready_disk
from test_storage_recovery_guest import boot, shutdown

BUILTINS = b"group: 0:root:0:0 1:operator:1:1"
PERSONAL = (
    b"group: 0:root:0:0 1:operator:1:1 2:alice:2:2 "
    b"3:bob:3:3"
)
TEAM = b"4:team:2,3:3"
ALICE = b"alice@/home/alice$ "
BOB = b"bob@/home/bob$ "
OPERATOR = b"operator@/$ "
# Test-fixture passwords only; never real credentials.
ALICE_PASS = "alice-pass-1"
BOB_PASS = "bob-pass-123"


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "groups-format", original,
        [(consent, b"install: formatted"),
         ("group list", BUILTINS),
         ("user create alice", b"user: created uid=2"),
         ("user create bob", b"user: created uid=3"),
         ("group list", PERSONAL),
         ("as alice write /home/alice/shared teamdata", b"fs: stored"),
         ("fs stat /home/alice/shared",
          b"fs: /home/alice/shared file:8 uid=2 gid=2 mode=644"),
         ("fs chmod 640 /home/alice/shared", b"fs: ok"),
         ("as bob read /home/alice/shared", b"as: denied"),
         ("as operator read /home/alice/shared", b"as: denied"),
         ("group create team", b"group: created gid=4"),
         ("group create team", b"group: exists"),
         ("group add ghost team", b"group: missing"),
         ("group add root team", b"group: denied"),
         ("fs chgrp team /home/alice/shared", b"fs: ok"),
         ("fs stat /home/alice/shared",
          b"fs: /home/alice/shared file:8 uid=2 gid=4 mode=640"),
         ("group add bob team", b"group: ok"),
         ("as bob read /home/alice/shared",
          b"fs: /home/alice/shared=teamdata"),
         ("as bob write /home/alice/shared pwned", b"as: denied"),
         ("as operator read /home/alice/shared", b"as: denied"),
         ("fs chmod 660 /home/alice/shared", b"fs: ok"),
         ("as bob write /home/alice/shared groupok", b"fs: stored"),
         ("as alice read /home/alice/shared",
          b"fs: /home/alice/shared=groupok"),
         # Shell surface: groups/chmod/chgrp as alice.
         ("shell", OPERATOR),
         ("passwd alice", b"new password: "),
         (ALICE_PASS, b"confirm password: "),
         (ALICE_PASS, b"sh: passwd ok"),
         ("passwd bob", b"new password: "),
         (BOB_PASS, b"confirm password: "),
         (BOB_PASS, b"sh: passwd ok"),
         ("su alice", b"password: "),
         (ALICE_PASS, ALICE),
         ("groups", b"groups: primary=2 additional=-"),
         ("chmod 640 shared", b"sh: ok"),
         ("stat shared",
          b"/home/alice/shared file:7 uid=2 gid=4 mode=640"),
         ("chgrp alice shared", b"sh: ok"),
         ("stat shared",
          b"/home/alice/shared file:7 uid=2 gid=2 mode=640"),
         # Alice is not a team member yet: chgrp denied.
         ("chgrp team shared", b"sh: denied"),
         ("group create evil", b"sh: denied"),
         ("su bob", b"password: "),
         (BOB_PASS, BOB),
         ("groups", b"groups: primary=3 additional=4"),
         ("cat /home/alice/shared", b"sh: denied"),
         ("exit", b"sh: exit"),
         ("group add alice team", b"group: ok"),
         ("shell", OPERATOR),
         ("su alice", b"password: "),
         (ALICE_PASS, ALICE),
         ("groups", b"groups: primary=2 additional=4"),
         ("chgrp team shared", b"sh: ok"),
         ("stat shared",
          b"/home/alice/shared file:7 uid=2 gid=4 mode=640"),
         ("exit", b"sh: exit"),
         # Primary group: default gid on create, and
         # removing the primary group is refused.
         ("group primary bob team", b"group: ok"),
         ("group remove bob team", b"group: denied"),
         ("as bob write /home/bob/note hi", b"fs: stored"),
         ("fs stat /home/bob/note",
          b"fs: /home/bob/note file:2 uid=3 gid=4 mode=644"),
         ("group list", TEAM)],
        [b"store=mounted-data",
         b"[RT-USERS] op=group-create result=ok",
         b"[RT-USERS] op=group-add result=ok",
         b"[RT-USERS] op=chgrp result=ok"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("groups writes escaped headers+store slots")
    print("format: groups, membership, group bits, shell chgrp/chmod")

    again, _ = run(
        build, "groups-reboot", formatted,
        [("group list", TEAM),
         ("as bob read /home/alice/shared",
          b"fs: /home/alice/shared=groupok"),
         ("as operator read /home/alice/shared", b"as: denied"),
         ("fs stat /home/alice/shared",
          b"fs: /home/alice/shared file:7 uid=2 gid=4 mode=640"),
         ("fs stat /home/bob/note",
          b"fs: /home/bob/note file:2 uid=3 gid=4 mode=644")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: groups, primary, gid/mode and enforcement persist")

    # Torn newest record: add operator as the last append,
    # prove she can read, then flip one byte in that
    # record; the previous membership must serve.
    added, _ = run(
        build, "groups-add-operator", again,
        [("group add operator team", b"group: ok"),
         ("as operator read /home/alice/shared",
          b"fs: /home/alice/shared=groupok")],
        [b"store=mounted-data"],
    )
    torn = bytearray(added)
    newest = max(
        (slot for slot in range(len(torn) // SECTOR)
         if torn[slot * SECTOR:slot * SECTOR + 8] == b"ZYROSFS1"),
        key=lambda slot: int.from_bytes(
            torn[slot * SECTOR + 16:slot * SECTOR + 24], "little"),
    )
    torn[newest * SECTOR + 200] ^= 0xFF
    run(
        build, "groups-torn", bytes(torn),
        [("group list", TEAM),
         ("as operator read /home/alice/shared", b"as: denied"),
         ("as bob read /home/alice/shared",
          b"fs: /home/alice/shared=groupok")],
        [b"mount=degraded"],
    )
    print("torn record: previous membership serves")

    legacy = build / "groups-legacy.img"
    with legacy.open("wb") as stream:
        stream.truncate(16 * 1024 * 1024)
    guest = boot(build / "zyros.iso", legacy, build, "groups-legacy")
    try:
        guest.command("group list", BUILTINS)
        guest.command("user create alice", b"user: created uid=2")
        guest.command("user create bob", b"user: created uid=3")
        guest.command("as alice write /home/alice/note hi", b"fs: stored")
        guest.command("fs stat /home/alice/note",
                      b"fs: /home/alice/note file:2 uid=2 gid=2 mode=644")
        guest.command("fs chmod 640 /home/alice/note", b"fs: ok")
        guest.command("as bob read /home/alice/note", b"as: denied")
        guest.command("group create team", b"group: created gid=4")
        guest.command("fs chgrp team /home/alice/note", b"fs: ok")
        guest.command("group add bob team", b"group: ok")
        guest.command("as bob read /home/alice/note",
                      b"fs: /home/alice/note=hi")
        guest.command("fs stat /home/alice/note",
                      b"fs: /home/alice/note file:2 uid=2 gid=4 mode=640")
        log = shutdown(guest, build, "groups-legacy")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if b"mount=fresh" not in log:
        raise SystemExit("legacy twin did not boot fresh")
    print("legacy: groups on the 16-slot store")


if __name__ == "__main__":
    main()
