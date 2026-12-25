#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay a dedicated q35 ACPI PM clock probe and its controls."""
from pathlib import Path
import argparse
import re

from check_apic_publication import require

PREFIX = "qemu-pm-clock"
MARK = "[PM-CLOCK]"
DEBUG = "[DEBUG] ZYROS_PM_CLOCK_PASSED"
DONE = "[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE"
EXIT = "[DEBUG] ZYROS_DEBUG_EXIT"
HALT = "[ OK ] ZyrOS is alive. CPU halted safely."


def unique(lines, prefix):
    indices = [i for i, line in enumerate(lines) if line.startswith(prefix)]
    require(len(indices) == 1, f"missing or duplicate {prefix}")
    return indices[0]


def check(serial, debug):
    lines = serial.splitlines()
    fadt = unique(lines, "[ACPI-FADT]")
    start = unique(lines, "[STACK-CHECKPOINT] phase=post_boot_info_capture ")
    position = unique(lines, MARK)
    end = unique(lines, "[STACK-CHECKPOINT] phase=post_boot_info_phase_handoff ")
    halt = unique(lines, HALT)
    require(fadt < start < position < end < halt and lines[-1] == HALT,
            "incorrect PM clock sequence")
    require(not any(s in serial + debug for s in ("[FAIL]", "[PANIC]", "_FAILED",
                                                  "[APIC-LIVE-", "[IRQ-")), "invalid clock profile")
    table = re.fullmatch(
        r"\[ACPI-FADT\] available=1 physical=0x[0-9a-f]{16} revision=[0-9]+ length=([0-9]+) "
        r"pm_timer_width=(24|32) pm_timer_available=1 hw_reduced=0 checksum=valid", lines[fadt])
    require(table, "missing validated PM timer metadata")
    record = re.fullmatch(
        r"\[PM-CLOCK\] port=0x0000000000000608 width=(24|32) gas=([01]) "
        r"start=([0-9]{1,10}) mid=([0-9]{1,10}) end=([0-9]{1,10}) "
        r"ticks1=([0-9]{1,6}) ticks2=([0-9]{1,6}) polls1=([0-9]{1,5}) polls2=([0-9]{1,5}) "
        r"writes=0 if=0 status=passed", lines[position])
    require(record, "invalid PM clock record")
    width, gas, a, b, c, d1, d2, p1, p2 = map(int, record.groups())
    length = int(table[1])
    require(width == int(table[2]) and 116 <= length <= 4096 and
            not 208 < length < 220 and (not gas or length >= 220), "FADT mismatch")
    mask = (1 << width) - 1
    require(max(a, b, c) <= mask, "sample exceeds timer width")
    for before, after, ticks, polls in ((a, b, d1, p1), (b, c, d2, p2)):
        require(1 <= polls <= 32768 and 3580 <= ticks <= 357954 and
                ((after - before) & mask) == ticks, "invalid PM clock window")
    dbg = debug.splitlines()
    require(unique(dbg, "[DEBUG] ZYROS_ACPI_FADT_SNAPSHOT_VALIDATED") <
            unique(dbg, DEBUG) < unique(dbg, DONE) and dbg[-1] == DONE and DEBUG in dbg,
            "invalid PM clock debug markers")
    require(serial.count("[PM-CLOCK") == debug.count("ZYROS_PM_CLOCK") == 1 and
            "[PM-CLOCK" not in debug and "ZYROS_PM_CLOCK" not in serial, "clock evidence repeated")
    return a, b, c, p1, p2


def replay(directory):
    paths = [directory / f"{PREFIX}-{suffix}.log" for suffix in ("serial", "debugcon")]
    for suffix in ("serial", "debugcon"):
        normal = directory / f"qemu-normal-{suffix}.log"
        require(normal.is_file(), "missing normal control")
        data = normal.read_text().splitlines()
        # NV-06: the normal control may end with the debug-exit
        # power marker after DONE.
        if suffix == "debugcon" and data[-1:] == [EXIT]:
            data = data[:-1]
        require(data and data[-1] == (HALT if suffix == "serial" else DONE), "incomplete control")
        for path in directory.glob(f"qemu-*-{suffix}.log"):
            if path not in paths:
                text = path.read_text()
                require("[PM-CLOCK" not in text and "ZYROS_PM_CLOCK" not in text,
                        f"PM clock evidence outside probe in {path.name}")
    return check(*(path.read_text() for path in paths))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    replay(parser.parse_args().directory)
    print("WP06-09 q35 replay passed. Two PM clock windows and profile isolation verified.")
