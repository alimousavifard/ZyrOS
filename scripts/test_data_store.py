#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-08 (ADR-141): store mount on formatted data partition.

1. consent-format a ready disk, write note + fs object in
   the same boot (store mounts fresh on completion);
2. reboot: note/object persist, boot_count increments,
   GPT/ESP/journal-header bytes unchanged, only
   store-region sectors ever change;
3. unformatted twin: note/fs writes refused,
   byte-identical disk.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
from pathlib import Path

from test_gpt_discovery import SECTOR
from test_install_format import DATA_FIRST, SUFFIX, ready_disk
from test_storage_recovery_guest import boot, shutdown

STORE_FIRST = DATA_FIRST + 2
STORE_END = STORE_FIRST + 1024  # STO-18 recorded capacity


def run(build, name, image, commands, markers):
    disk_path = build / f"data-store-{name}.img"
    disk_path.write_bytes(image)
    guest = boot(build / "zyros.iso", disk_path, build, f"data-{name}")
    try:
        for line, reply in commands:
            guest.command(line, reply)
        log = shutdown(guest, build, f"data-{name}")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    for marker in markers:
        if marker not in log:
            raise SystemExit(f"{name}: missing {marker!r} in guest log")
    return disk_path.read_bytes(), log


def outside_store(before, after):
    # Journal headers at DATA_FIRST..STORE_FIRST are
    # part of the allowed format window.
    head = DATA_FIRST * SECTOR
    tail = STORE_END * SECTOR
    return before[:head] == after[:head] and before[tail:] == after[tail:]


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"

    formatted, _ = run(
        build, "format", original,
        [(consent, b"install: formatted"),
         ("write note hello-data", b"note: stored"),
         ("fs put alpha one", b"fs: stored"),
         ("read note", b"note: hello-data"),
         ("fs get alpha", b"fs: alpha=one")],
        [b"[INFO] install-format result=formatted generation=1",
         b"readback=ok store=mounted-data"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("format+store writes escaped the store region")
    print("format: store mounted same boot, note/object written")

    again, log = run(
        build, "reboot", formatted,
        [("read note", b"note: hello-data"),
         ("fs get alpha", b"fs: alpha=one"),
         ("fs ls", b"fs: alpha:3")],
        [b"[INFO] install-state state=formatted generation=1 identity=match",
         b"store=mounted-data",
         b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    if b"boot_count=2" not in log:
        raise SystemExit("boot_count did not increment across reboot")
    print("reboot: note/object persist, boot_count=2, headers untouched")

    refused, _ = run(
        build, "unformatted", original,
        [("write note hello", b"note: refused"),
         ("fs put alpha one", b"fs: refused")],
        [b"[INFO] install-state state=none generation=0 identity=match",
         b"store=refused",
         b" mount=partitioned "],
    )
    if refused != original:
        raise SystemExit("unformatted twin disk bytes changed")
    print("unformatted: writes refused, disk byte-identical")


if __name__ == "__main__":
    main()
