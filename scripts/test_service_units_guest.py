#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""SVC-02 (ADR-159): persisted service units.

1. consent-format, create alice/bob, set passwords;
2. as alice: define base (ok, autostart), crash
   (fault, on-failure, 2 restarts), app (waiter,
   depends on base) and hi (hello); a self-dependency
   is invalid, redefining base to depend on app
   (the only cycle shape the surface could attempt)
   is exists, and a fifth unit is full;
3. crash restarts bounded (2) then fails with
   last_exit=270 persisted; hi exits 43;
4. starting app starts base first (dependency
   order in the log), a second start is
   already-running;
5. bob is denied start/status of alice's unit but
   can list it;
6. reboot: base autostarts, crash still shows
   failed/last_exit=270; stop/start/restart/stop
   base, disable autostart;
7. reboot again: no autostart, units still listed.

Not part of CI yet (manual workflow package); run
after building the serial ISO (see
test_install_format.py).
"""
from pathlib import Path

from test_data_store import outside_store, run
from test_install_format import SUFFIX, ready_disk

ALICE = b"alice@/home/alice$ "
BOB = b"bob@/home/bob$ "
OPERATOR = b"operator@/$ "
# Test-fixture passwords only; never real credentials.
ALICE_PASS = "alice-pass-123"
BOB_PASS = "bob-pass-123"


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, log = run(
        build, "units-format", original,
        [(consent, b"install: formatted"),
         ("user create alice", b"user: created uid=2"),
         ("user create bob", b"user: created uid=3"),
         ("shell", OPERATOR),
         ("passwd alice", b"new password: "),
         (ALICE_PASS, b"confirm password: "),
         (ALICE_PASS, b"sh: passwd ok"),
         ("passwd bob", b"new password: "),
         (BOB_PASS, b"confirm password: "),
         (BOB_PASS, b"sh: passwd ok"),
         ("login alice", b"password: "),
         (ALICE_PASS, b"sh: login ok\n" + ALICE),
         ("service list", b"service: empty"),
         ("service define base ok never 0", b"service: base defined"),
         ("service enable base", b"service: base autostart=1"),
         ("service define crash fault on-failure 2",
          b"service: crash defined"),
         ("service define app waiter never 0 base",
          b"service: app defined"),
         ("service define hi hello never 0", b"service: hi defined"),
         # Self-dependency and cycle attempts refuse
         # and append nothing; the table is full at 4.
         ("service define loop ok never 0 loop", b"service: invalid"),
         ("service define base ok never 0 app", b"service: exists"),
         ("service define fifth ok never 0", b"service: full"),
         # Bounded restart supervision, inline.
         ("service start crash",
          b"service: crash failed status=270 restarts=2"),
         ("service status crash", b"state=failed"),
         ("service start hi", b"service: hi failed status=43 restarts=0"),
         # Dependency order: base starts before app.
         ("service start app", b"service: app running pid="),
         ("service start app", b"service: app already-running"),
         ("service status app", b"state=running"),
         ("service list", b"service: base owner=2"),
         # Bob: list visible, start/status denied.
         ("logout", b"sh: logout\n" + OPERATOR),
         ("login bob", b"password: "),
         (BOB_PASS, b"sh: login ok\n" + BOB),
         ("service list", b"service: base owner=2"),
         ("service start base", b"service: denied"),
         ("service status base", b"service: denied"),
         ("service stop app", b"service: denied"),
         ("logout", b"sh: logout\n" + OPERATOR),
         ("login alice", b"password: "),
         (ALICE_PASS, b"sh: login ok\n" + ALICE),
         ("service stop app", b"service: app stopped status=265"),
         ("service stop base", b"service: base stopped status=265"),
         ("service stop base", b"service: base not-running"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data", b"[RT-UNITS] op=define result=ok"],
    )
    if log.count(b"service: crash restart=") != 2:
        raise SystemExit("crash restart lines != 2")
    if log.index(b"service: base running pid=") > \
            log.index(b"service: app running pid="):
        raise SystemExit("dependency did not start before app")
    if ALICE_PASS.encode() in log or BOB_PASS.encode() in log:
        raise SystemExit("password text leaked into serial log")
    if not outside_store(original, formatted):
        raise SystemExit("unit writes escaped headers+store slots")
    print("format: define/enable, bounded crash restart, "
          "dependency order, bob denied")

    again, log = run(
        build, "units-reboot", formatted,
        [("shell", OPERATOR),
         ("login alice", b"password: "),
         (ALICE_PASS, b"sh: login ok\n" + ALICE),
         ("service status base", b"autostart=1"),
         ("service status crash", b"last_exit=270"),
         ("service stop base", b"service: base stopped status=265"),
         ("service start base", b"service: base running pid="),
         ("service restart base", b"service: base running pid="),
         ("service stop base", b"service: base stopped status=265"),
         ("service disable base", b"service: base autostart=0"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data", b"mount=healthy",
         b"service: autostart base",
         b"service: base running pid="],
    )
    if log.index(b"service: autostart base") > \
            log.index(b"service: base running pid="):
        raise SystemExit("autostart line after base running line")
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: autostart ran, crash last_exit persisted, "
          "stop/start/restart ok")

    third, log = run(
        build, "units-no-autostart", again,
        [("shell", OPERATOR),
         ("login alice", b"password: "),
         (ALICE_PASS, b"sh: login ok\n" + ALICE),
         ("service list", b"service: crash owner=2"),
         ("service status base", b"autostart=0"),
         ("exit", b"sh: exit")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if b"service: autostart" in log:
        raise SystemExit("autostart ran after disable")
    if not outside_store(again, third):
        raise SystemExit("third boot changed bytes outside the store")
    print("reboot: autostart disabled, units persist")


if __name__ == "__main__":
    main()
