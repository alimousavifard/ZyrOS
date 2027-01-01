#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""USR-02 (ADR-155): users and file owner/mode.

Identity is operator-selected, never authenticated
(no passwords anywhere in this proof or the record).

1. consent-format a ready disk, built-in root/
   operator list, legacy file defaults (root 644),
   create alice/bob with provisioned homes, alice
   writes a secret, chmod 600, bob/operator denied
   read+write, alice/root allowed, chown flips the
   decision, disable bob denies everything and
   root cannot be disabled;
2. reboot: users, disabled state, owner/mode and
   enforcement persist, bytes outside headers+store
   slots unchanged;
3. torn newest-record twin: one flipped byte in
   the disable-bob record is ignored, the previous
   table (bob enabled) serves, degraded;
4. legacy raw disk: built-ins, create, write-as,
   chmod and denial work on the 16-slot store.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
from pathlib import Path

from test_data_store import outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import SUFFIX, ready_disk
from test_storage_recovery_guest import boot, shutdown

BUILTINS = b"user: 0:root:/:enabled 1:operator:/home/operator:enabled"
ALL_USERS = (
    b"user: 0:root:/:enabled 1:operator:/home/operator:enabled "
    b"2:alice:/home/alice:enabled 3:bob:/home/bob:enabled"
)
BOB_DISABLED = (
    b"user: 0:root:/:enabled 1:operator:/home/operator:enabled "
    b"2:alice:/home/alice:enabled 3:bob:/home/bob:disabled"
)


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "users-format", original,
        [(consent, b"install: formatted"),
         ("user list", BUILTINS),
         ("fs put alpha one", b"fs: stored"),
         ("fs stat /alpha", b"fs: /alpha file:3 uid=0 gid=0 mode=644"),
         ("user create alice", b"user: created uid=2"),
         ("user create bob", b"user: created uid=3"),
         ("user create alice", b"user: exists"),
         ("user list", ALL_USERS),
         ("fs ls /home", b"fs: alice:dir:0 bob:dir:0"),
         ("fs stat /home/alice", b"fs: /home/alice dir:0 uid=2 gid=2 mode=755"),
         ("as alice write /home/alice/secret s3cret", b"fs: stored"),
         ("fs chmod 600 /home/alice/secret", b"fs: ok"),
         ("fs stat /home/alice/secret",
          b"fs: /home/alice/secret file:6 uid=2 gid=2 mode=600"),
         ("as bob read /home/alice/secret", b"as: denied"),
         ("as bob write /home/alice/secret", b"as: denied"),
         ("as bob write /home/alice/secret pwned", b"as: denied"),
         ("as alice read /home/alice/secret",
          b"fs: /home/alice/secret=s3cret"),
         ("as alice write /home/alice/secret", b"as: allowed"),
         ("as operator read /home/alice/secret", b"as: denied"),
         ("as root read /home/alice/secret",
          b"fs: /home/alice/secret=s3cret"),
         ("fs chown bob /home/alice/secret", b"fs: ok"),
         ("as bob read /home/alice/secret",
          b"fs: /home/alice/secret=s3cret"),
         ("fs chown alice /home/alice/secret", b"fs: ok"),
         ("user disable bob", b"user: disabled"),
         ("as bob read alpha", b"as: denied"),
         ("user disable root", b"user: denied")],
        [b"[RT-USERS] op=create result=ok",
         b"[RT-USERS] op=write-as result=ok",
         b"[RT-USERS] op=chmod result=ok",
         b"[RT-USERS] op=check result=ok",
         b"[RT-USERS] op=read-as result=refused class=denied"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("users writes escaped headers+store slots")
    print("format: users, homes, owner/mode, allow/deny, disable")

    again, _ = run(
        build, "users-reboot", formatted,
        [("user list", BOB_DISABLED),
         ("as alice read /home/alice/secret",
          b"fs: /home/alice/secret=s3cret"),
         ("as bob read alpha", b"as: denied"),
         ("fs stat /home/alice/secret",
          b"fs: /home/alice/secret file:6 uid=2 gid=2 mode=600")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: users and enforcement persist")

    # Torn newest record: the disable-bob append is
    # the highest-sequence record in `formatted`;
    # flipping one byte must fall back to bob enabled.
    torn = bytearray(formatted)
    newest = max(
        (slot for slot in range(len(torn) // SECTOR)
         if torn[slot * SECTOR:slot * SECTOR + 8] == b"ZYROSFS1"),
        key=lambda slot: int.from_bytes(
            torn[slot * SECTOR + 16:slot * SECTOR + 24], "little"),
    )
    torn[newest * SECTOR + 200] ^= 0xFF
    run(
        build, "users-torn", bytes(torn),
        [("user list", ALL_USERS),
         ("as alice read /home/alice/secret",
          b"fs: /home/alice/secret=s3cret")],
        [b"mount=degraded"],
    )
    print("torn record: previous user table serves")

    legacy = build / "users-legacy.img"
    with legacy.open("wb") as stream:
        stream.truncate(16 * 1024 * 1024)
    guest = boot(build / "zyros.iso", legacy, build, "users-legacy")
    try:
        guest.command("fs put alpha one", b"fs: stored")
        guest.command("user list", BUILTINS)
        guest.command("user create alice", b"user: created uid=2")
        guest.command("as alice write /home/alice/note hi", b"fs: stored")
        guest.command("fs chmod 600 /home/alice/note", b"fs: ok")
        guest.command("as operator read /home/alice/note", b"as: denied")
        guest.command("as alice read /home/alice/note",
                      b"fs: /home/alice/note=hi")
        guest.command("fs rm /home/alice/note", b"fs: removed")
        guest.command("fs rmdir /home/alice", b"fs: removed")
        guest.command(
            "user list",
            b"user: 0:root:/:enabled 1:operator:/home/operator:enabled "
            b"2:alice:/home/alice:enabled")
        log = shutdown(guest, build, "users-legacy")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if b"mount=fresh" not in log:
        raise SystemExit("legacy twin did not boot fresh")
    print("legacy: users on the 16-slot store")


if __name__ == "__main__":
    main()
