#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-19 (ADR-152): multi-sector named objects.

1. consent-format a ready disk, `fs putbig blob 1500`
   (4 chunk sectors + v4 header last), `fs getbig`
   validates len/crc/chunks, small object coexists;
2. reboot: big object persists and validates, bytes
   outside headers+store slots unchanged;
3. torn chunk twin: one flipped chunk byte classes
   the chain corrupt (`fs: error`), last-good record
   and small object still serve, mount degraded;
4. legacy raw disk: small object round-trips and a
   big object fits the 16-slot store.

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
    crc = pattern_crc(b"blob", 1500)
    reply = f"fs: blob len=1500 crc={crc:08x} chunks=4".encode()

    formatted, _ = run(
        build, "big-format", original,
        [(consent, b"install: formatted"),
         ("fs putbig blob 1500", b"fs: stored"),
         ("fs getbig blob", reply),
         ("fs put alpha one", b"fs: stored"),
         ("fs ls", b"fs: alpha:3 blob:1500"),
         ("fs getbig missing", b"fs: missing")],
        [b"[RT-STORE-FS] op=putbig result=ok",
         b"chunks=4",
         b"readback=ok",
         b"[RT-STORE-FS] op=getbig result=ok"],
    )
    if not outside_store(original, formatted):
        raise SystemExit("big put writes escaped headers+store slots")
    print("format: 1500-byte object over 4 chunks, crc validates")

    again, _ = run(
        build, "big-reboot", formatted,
        [("fs getbig blob", reply),
         ("fs get alpha", b"fs: alpha=one")],
        [b"store=mounted-data", b"mount=healthy"],
    )
    if not outside_store(formatted, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: big object persists and validates")

    torn = bytearray(formatted)
    chunk = next(
        slot for slot in range(len(torn) // SECTOR)
        if torn[slot * SECTOR:slot * SECTOR + 8] == b"ZYROSOB1")
    torn[chunk * SECTOR + 100] ^= 0xFF
    run(
        build, "big-torn", bytes(torn),
        [("fs getbig blob", b"fs: error"),
         ("fs get alpha", b"fs: alpha=one")],
        [b"[RT-STORE-FS] op=getbig result=refused class=corrupt",
         b"mount=degraded"],
    )
    print("torn chunk: chain corrupt-classed, last-good serves")

    legacy = build / "big-legacy.img"
    with legacy.open("wb") as stream:
        stream.truncate(16 * 1024 * 1024)
    guest = boot(build / "zyros.iso", legacy, build, "big-legacy")
    try:
        guest.command("fs put alpha one", b"fs: stored")
        guest.command("fs get alpha", b"fs: alpha=one")
        guest.command("fs putbig blob 1500", b"fs: stored")
        guest.command("fs getbig blob", reply)
        guest.command("fs rm blob", b"fs: removed")
        guest.command("fs getbig blob", b"fs: missing")
        log = shutdown(guest, build, "big-legacy")
    finally:
        if guest.proc.poll() is None:
            guest.proc.kill()
            guest.proc.wait()
    if b"mount=fresh" not in log:
        raise SystemExit("legacy twin did not boot fresh")
    print("legacy: small + big objects on the 16-slot store")


if __name__ == "__main__":
    main()
