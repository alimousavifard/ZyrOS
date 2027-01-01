#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""USR-03 (ADR-157): process uid + kernel enforcement.

Identity is operator-selected, never authenticated
(no passwords anywhere in this proof or the record).

1. consent-format a ready disk, create alice/bob,
   alice and bob each write a 600 secret, root
   provisions fabric.key;
2. `spawn-as alice`: the ring-3 uid probe reads its
   own 600 file, is denied bob's 600 file and
   fabric.key, writes in alice's home, and its
   setuid(0) is refused with its uid unchanged;
3. `spawn-as bob`: mirror image (own file ok,
   alice's denied, write in alice's home denied,
   fabric.key denied, setuid refused);
4. `spawn-as root`: root bypass reads both secrets
   and fabric.key, writes, setuid(0) is the audited
   no-op; unknown/disabled spawn-as targets refuse;
5. reboot: enforcement still holds from a fresh
   spawn-as alice process.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
from pathlib import Path

from test_data_store import outside_store, run
from test_install_format import SUFFIX, ready_disk

KEY = "fabric key " + "0123456789abcdef" * 4
ALICE_LINE = (
    b"uidprobe uid=2 alice=ok bob=denied fabric=denied "
    b"write=ok setuid=perm uid2=2"
)
BOB_LINE = (
    b"uidprobe uid=3 alice=denied bob=ok fabric=denied "
    b"write=denied setuid=perm uid2=3"
)
ROOT_LINE = (
    b"uidprobe uid=0 alice=ok bob=ok fabric=ok "
    b"write=ok setuid=ok uid2=0"
)


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "uid-format", original,
        [(consent, b"install: formatted"),
         ("user create alice", b"user: created uid=2"),
         ("user create bob", b"user: created uid=3"),
         ("as alice write /home/alice/asecret alice-secret",
          b"fs: stored"),
         ("fs chmod 600 /home/alice/asecret", b"fs: ok"),
         ("as bob write /home/bob/bsecret bob-secret",
          b"fs: stored"),
         ("fs chmod 600 /home/bob/bsecret", b"fs: ok"),
         (KEY, b"fabric: key provisioned"),
         ("spawn-as alice", ALICE_LINE),
         ("spawn-as alice", b"spawn-as: exit=0"),
         ("spawn-as bob", BOB_LINE),
         ("spawn-as root", ROOT_LINE),
         ("spawn-as ghost", b"spawn-as: missing"),
         ("fs stat /home/alice/aprobe",
          b"fs: /home/alice/aprobe file:5 uid=2 gid=2 mode=644"),
         ("user disable bob", b"user: disabled"),
         ("spawn-as bob", b"spawn-as: denied")],
        [b"[RT-UID] op=spawn-as pid=1 uid=2 image=14 result=ok",
         b"[RT-UID] op=setuid",
         b"result=refused class=perm",
         b"[RT-VFS] op=get result=refused class=denied",
         b"uid=2",
         b"uid=3",
         b"uid=0"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("uid writes escaped headers+store slots")
    print("format: spawn-as alice/bob/root, kernel deny/allow, setuid refused")

    again, _ = run(
        build, "uid-reboot", formatted,
        [("spawn-as alice", ALICE_LINE),
         ("spawn-as bob", b"spawn-as: denied")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: process-uid enforcement persists")


if __name__ == "__main__":
    main()
