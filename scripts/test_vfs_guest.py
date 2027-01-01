#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""VFS-01 (ADR-154): directories/paths over the store.

1. consent-format a ready disk, legacy flat object,
   nested mkdir, small + big files in directories,
   list/stat/rename and classed refusals;
2. reboot: directory tree persists, bytes outside
   headers+store slots unchanged;
3. torn newest-record twin: one flipped byte in the
   highest-sequence record is ignored, the previous
   directory table (pre-rename) serves, degraded;
4. legacy raw disk: directories work on the 16-slot
   store and flat objects appear in the root.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
import binascii
from pathlib import Path

from test_data_store import outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import SUFFIX, ready_disk
from test_storage_recovery_guest import boot, shutdown


def pattern_crc(name, total):
    seed = name[0]
    data = bytes((seed + i * 31 + (i >> 8)) & 0xFF for i in range(total))
    return binascii.crc32(data) & 0xFFFFFFFF


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = ready_disk()
    consent = f"install INSTALL ZYROS {SUFFIX}"
    crc = pattern_crc(b"blob", 900)
    big_reply = f"fs: /docs/blob len=900 crc={crc:08x} chunks=2".encode()

    formatted, _ = run(
        build, "vfs-format", original,
        [(consent, b"install: formatted"),
         ("fs put alpha one", b"fs: stored"),
         ("fs mkdir /docs", b"fs: stored"),
         ("fs mkdir /docs/notes", b"fs: stored"),
         ("fs mkdir /docs", b"fs: exists"),
         ("fs mkdir /nope/x", b"fs: missing"),
         ("fs mkdir /alpha/x", b"fs: not-dir"),
         ("fs put /docs/notes/todo ship-it", b"fs: stored"),
         ("fs putbig /docs/blob 900", b"fs: stored"),
         ("fs getbig /docs/blob", big_reply),
         ("fs ls /", b"fs: docs:dir:0 alpha:file:3"),
         ("fs ls /docs", b"fs: notes:dir:0 blob:file:900"),
         ("fs stat /docs/blob", b"fs: /docs/blob file:900 uid=0 gid=0 mode=644"),
         ("fs stat /docs", b"fs: /docs dir:0 uid=0 gid=0 mode=755"),
         ("fs rmdir /docs", b"fs: not-empty"),
         ("fs get /docs", b"fs: is-dir"),
         ("fs mv /docs/notes/todo /docs/notes/done", b"fs: renamed"),
         ("fs get /docs/notes/done", b"fs: /docs/notes/done=ship-it")],
        [b"[RT-VFS] op=mkdir result=ok",
         b"[RT-VFS] op=put result=ok",
         b"[RT-VFS] op=rename result=ok",
         b"[RT-VFS] op=list result=ok"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("vfs writes escaped headers+store slots")
    print("format: nested dirs, small+big files, rename, refusals")

    again, _ = run(
        build, "vfs-reboot", formatted,
        [("fs ls /docs/notes", b"fs: done:file:7"),
         ("fs getbig /docs/blob", big_reply),
         ("fs get alpha", b"fs: alpha=one")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: directory tree persists")

    # Torn newest record: the rename append is the
    # highest-sequence record in `formatted`; flipping
    # one byte must fall back to the pre-rename table.
    torn = bytearray(formatted)
    newest = max(
        (slot for slot in range(len(torn) // SECTOR)
         if torn[slot * SECTOR:slot * SECTOR + 8] == b"ZYROSFS1"),
        key=lambda slot: int.from_bytes(
            torn[slot * SECTOR + 16:slot * SECTOR + 24], "little"),
    )
    torn[newest * SECTOR + 200] ^= 0xFF
    run(
        build, "vfs-torn", bytes(torn),
        [("fs get /docs/notes/todo", b"fs: /docs/notes/todo=ship-it"),
         ("fs get /docs/notes/done", b"fs: missing")],
        [b"mount=degraded"],
    )
    print("torn record: previous directory table serves")

    legacy = build / "vfs-legacy.img"
    with legacy.open("wb") as stream:
        stream.truncate(16 * 1024 * 1024)
    guest = boot(build / "zyros.iso", legacy, build, "vfs-legacy")
    try:
        guest.command("fs put alpha one", b"fs: stored")
        guest.command("fs mkdir /docs", b"fs: stored")
        guest.command("fs put /docs/a hi", b"fs: stored")
        guest.command("fs ls /", b"fs: docs:dir:0 alpha:file:3")
        guest.command("fs rm /docs/a", b"fs: removed")
        guest.command("fs rmdir /docs", b"fs: removed")
        guest.command("fs ls /", b"fs: alpha:file:3")
        log = shutdown(guest, build, "vfs-legacy")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if b"mount=fresh" not in log:
        raise SystemExit("legacy twin did not boot fresh")
    print("legacy: directories on the 16-slot store")


if __name__ == "__main__":
    main()
