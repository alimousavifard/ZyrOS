#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""IPC-01 (ADR-162): IPC uid/gid endpoint authority.

1. consent-format, create alice/bob/carol, group
   `team` with alice primary and bob a member;
2. `spawn-as alice`: first channel-2 receiver claim
   establishes owner=alice, gid=team, mode 770;
   owner send/recv/delegate/set all ok, and the
   payload claiming uid=0 is stamped uid=2;
3. `spawn-as bob`: group send/recv/delegate ok,
   set-policy denied (not owner);
4. `spawn-as carol`: other class, grant alone is
   not enough: send/recv/delegate/set all denied,
   and init persists the denials as `ipc_deny_4`
   system-log events;
5. `spawn-as root`: bypass ok;
6. reboot: policy is runtime state and is
   re-established by alice's claim from the
   persisted groups; bob still group-allowed,
   carol still denied.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
from pathlib import Path

from test_data_store import outside_store, run
from test_install_format import SUFFIX, ready_disk

ALICE_IPC = (
    b"ipc_send=ok ipc_recv=ok ipc_delegate=ok ipc_set=ok "
    b"ipc_owner=2 ipc_gid=5 ipc_mode=504"
)
BOB_IPC = (
    b"ipc_send=ok ipc_recv=ok ipc_delegate=ok ipc_set=denied "
    b"ipc_owner=2 ipc_gid=5 ipc_mode=504"
)
CAROL_IPC = (
    b"ipc_send=denied ipc_recv=denied ipc_delegate=denied "
    b"ipc_set=denied ipc_owner=2 ipc_gid=5 ipc_mode=504"
)
ROOT_IPC = (
    b"ipc_send=ok ipc_recv=ok ipc_delegate=ok ipc_set=ok "
    b"ipc_owner=2 ipc_gid=5 ipc_mode=504"
)
OPERATOR = b"operator@/$ "


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "ipc-format", original,
        [(consent, b"install: formatted"),
         ("user create alice", b"user: created uid=2"),
         ("user create bob", b"user: created uid=3"),
         ("user create carol", b"user: created uid=4"),
         ("group create team", b"group: created gid=5"),
         ("group primary alice team", b"group: ok"),
         ("group add bob team", b"group: ok"),
         ("spawn-as alice", ALICE_IPC),
         ("spawn-as bob", BOB_IPC),
         ("spawn-as carol", CAROL_IPC),
         ("spawn-as root", ROOT_IPC),
         ("shell", OPERATOR),
         ("log warn", b"perm ipc_deny_4"),
         ("exit", b"sh: exit")],
        [b"[RT-IPC-DENY] op=send", b"uid=4",
         b"[RT-IPC-DENY] op=delegate",
         b"[RT-IPC-DENY] op=set", b"uid=3",
         b"[RT-IPC-POLICY] op=delegate"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("ipc writes escaped headers+store slots")
    print("format: owner/group/other, delegation, audit log")

    again, _ = run(
        build, "ipc-reboot", formatted,
        [("spawn-as alice", ALICE_IPC),
         ("spawn-as bob", BOB_IPC),
         ("spawn-as carol", CAROL_IPC)],
        [b"store=mounted-data", b"mount=healthy",
         b"[RT-IPC-DENY] op=recv"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: runtime policy re-established, groups persist")


if __name__ == "__main__":
    main()
