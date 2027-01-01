#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""STO-17 (ADR-150): consent-gated primary-GPT repair proof.

1. corrupt primary header CRC twin with a real backup:
   wrong repair suffix refused byte-identical, exact
   `repair-gpt REPAIR GPT <suffix>` repairs, only the
   primary header + entry-array sectors change (MBR,
   ESP, data and backup bytes untouched), a repeat
   repair is busy, and consent format is then allowed
   in the same boot;
2. reboot: primary validates directly (no recovery
   record), the formatted store mounts, note persists;
3. torn-repair twin (entry array already copied,
   header still corrupt): boots backup-recovered and
   repair completes idempotently;
4. both headers corrupt: repair refused, byte-identical.

Not part of CI yet (manual workflow package); run after
building the serial ISO (see test_install_format.py).
"""
from pathlib import Path

from test_backup_gpt import corrupt_backup, corrupt_primary, with_backup
from test_data_store import STORE_END, STORE_FIRST, outside_store, run
from test_gpt_discovery import SECTOR
from test_install_format import DATA_FIRST, SUFFIX, ready_disk

WRONG = "00000000" if SUFFIX != "00000000" else "ffffffff"
# Primary GPT region: header LBA 1 + 32 entry sectors.
GPT_END = 34 * SECTOR


def outside_primary_gpt(before, after):
    return before[:SECTOR] == after[:SECTOR] and before[GPT_END:] == after[GPT_END:]


def main():
    build = Path(__file__).resolve().parents[1] / "build"
    original = with_backup(ready_disk())
    corrupt = corrupt_primary(original)
    repair = f"repair-gpt REPAIR GPT {SUFFIX}"
    consent = f"install INSTALL ZYROS {SUFFIX}"

    repaired, _ = run(
        build, "repair", corrupt,
        [(f"repair-gpt REPAIR GPT {WRONG}", b"repair: refused"),
         (repair, b"repair: done"),
         (repair, b"repair: busy"),
         (consent, b"install: formatted"),
         ("write note repaired", b"note: stored")],
        [b"gpt=backup-recovered class=header-crc",
         b"[INFO] gpt-repair result=refused class=consent writes=0",
         b"[INFO] gpt-repair result=repaired",
         b"readback=ok",
         b"[INFO] gpt-repair result=refused class=not-recovered writes=0",
         b"[INFO] install-format result=formatted generation=1"],
    )
    # Repair touched only the primary GPT region; the
    # format+note touched only the store region.
    if not (corrupt[:SECTOR] == repaired[:SECTOR]
            and corrupt[GPT_END:DATA_FIRST * SECTOR]
            == repaired[GPT_END:DATA_FIRST * SECTOR]
            and corrupt[STORE_END * SECTOR:] == repaired[STORE_END * SECTOR:]):
        raise SystemExit("repair/format writes escaped their regions")
    if repaired[SECTOR:GPT_END] != original[SECTOR:GPT_END]:
        raise SystemExit("repaired primary GPT differs from the original")
    print("corrupt primary: repaired, format allowed same boot")

    again, log = run(
        build, "repair-reboot", repaired,
        [("read note", b"note: repaired")],
        [b"[INFO] install-state state=formatted generation=1 identity=match",
         b"store=mounted-data"],
    )
    if b"gpt=backup-recovered" in log:
        raise SystemExit("reboot still recovered from backup")
    if not outside_store(repaired, again):
        raise SystemExit("reboot changed bytes outside the store region")
    print("reboot: primary valid directly, note persists")

    # Torn repair: entries copied, header still corrupt.
    torn = bytearray(corrupt)
    torn[2 * SECTOR:GPT_END] = original[2 * SECTOR:GPT_END]
    fixed, _ = run(
        build, "repair-torn", bytes(torn),
        [(repair, b"repair: done")],
        [b"gpt=backup-recovered class=header-crc",
         b"[INFO] gpt-repair result=repaired"],
    )
    if fixed[SECTOR:GPT_END] != original[SECTOR:GPT_END]:
        raise SystemExit("torn repair did not reconstruct the primary")
    if not outside_primary_gpt(bytes(torn), fixed):
        raise SystemExit("torn repair changed bytes outside the primary GPT")
    print("torn repair: recoverable, completes idempotently")

    both = corrupt_backup(corrupt)
    refused, _ = run(
        build, "repair-both-corrupt", both,
        [(repair, b"repair: refused")],
        [b"[INFO] GPT invalid class=header-crc store=refused",
         b"[INFO] gpt-repair result=refused class=consent writes=0"],
    )
    if refused != both:
        raise SystemExit("both-corrupt disk bytes changed")
    print("both corrupt: repair refused, byte-identical")


if __name__ == "__main__":
    main()
