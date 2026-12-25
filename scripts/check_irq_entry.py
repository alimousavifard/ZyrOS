#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay isolated software IRQ probes alongside the normal-boot control."""

from pathlib import Path
import argparse
import re

from check_apic_publication import cpu_snapshot, one_line, require


PROFILE = "qemu-irq-entry"
TIMER = "qemu-irq-timer"
PASS = ("[IRQ-PROBE] source=software vector=255 frame_bytes=168 gprs=15 rsp_restored=1 "
        "flags_restored=1 df_clear_on_call=1 if=0 eoi=0 gate_restored=1 status=passed")
DEBUG = "[DEBUG] ZYROS_IRQ_ENTRY_PASSED"
TIMER_PASS = PASS.replace("vector=255", "vector=64")
COUNTS = "[IRQ-TIMER] source=software ticks=1 mock_eoi=1 hardware_eoi=0 if=0 status=passed"
TIMER_DEBUG = "[DEBUG] ZYROS_IRQ_TIMER_PASSED"
FINAL = "[DEBUG] ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED"
DONE = "[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE"
EXIT = "[DEBUG] ZYROS_DEBUG_EXIT"
HALT = "[ OK ] ZyrOS is alive. CPU halted safely."


def check_boot(serial, debug, probe, *, timer=False):
    require(not timer or probe, "timer evidence needs a probe")
    cpu_snapshot(serial)
    for marker in ("[FAIL]", "[PANIC]", "[EXCEPTION]", "_FAILED", "[APIC-LIVE-",
                   "[APIC-RETAINED-", "[BUDDY-PGTABLE]", "ZYROS_APIC_LIVE_"):
        require(marker not in serial + debug, f"unexpected evidence {marker}")
    require(one_line(serial, "[ OK ] CPU exception IDT installed") ==
            "[ OK ] CPU exception IDT installed (vectors 0-31)", "exception gate setup missing")
    stack = one_line(serial, "[STACK] phase=final_runtime_ready ")
    match = re.fullmatch(
        r"\[STACK\] phase=final_runtime_ready stack_bytes=81920 high_water_bytes=(\d+) "
        r"headroom_bytes=(\d+) canary_bytes=256", stack)
    require(match and sum(map(int, match.groups())) == 81664 and int(match[2]) >= 32768,
            "inconsistent final stack or insufficient headroom")
    records = [TIMER_PASS, COUNTS] if timer else ([PASS] if probe else [])
    serial_tail = records + [stack, HALT]
    # NV-06: only the normal control may end with the debug-exit
    # power marker after DONE; probe profiles never power off.
    debug_tail = ([TIMER_DEBUG if timer else DEBUG] if probe else []) + [FINAL, DONE]
    if not probe and debug.splitlines()[-1:] == [EXIT]:
        debug_tail = debug_tail + [EXIT]
    require(serial.splitlines()[-len(serial_tail):] == serial_tail
            and debug.splitlines()[-len(debug_tail):] == debug_tail,
            "incomplete or out-of-order IRQ boot")
    require(serial.count("[IRQ-") == len(records) and debug.count("ZYROS_IRQ_") == int(probe)
            and "[IRQ-" not in debug and "ZYROS_IRQ_" not in serial
            and serial.count(HALT) == debug.count(DONE) == debug.count(FINAL) == 1
            and debug.count(EXIT) == (0 if probe else int(EXIT in debug_tail)),
            "unexpected or repeated IRQ or boot record")


def replay(directory, *, require_timer=False):
    # Archived WP06-01 runs have no timer pair. Never ignore a partial pair.
    profiles = ["qemu-normal", PROFILE]
    if require_timer or any(directory.glob(f"{TIMER}-*.log")):
        profiles.append(TIMER)
    for profile in profiles:
        check_boot((directory / f"{profile}-serial.log").read_text(),
                   (directory / f"{profile}-debugcon.log").read_text(), profile != "qemu-normal",
                   timer=profile == TIMER)
    for suffix in ("serial", "debugcon"):
        for path in directory.glob(f"qemu-*-{suffix}.log"):
            if path.name not in {f"{p}-{suffix}.log" for p in profiles}:
                data = path.read_text()
                require("[IRQ-" not in data and "ZYROS_IRQ_" not in data,
                        f"IRQ probe leaked into {path.name}")
    return TIMER in profiles


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", type=Path, required=True)
    parser.add_argument("--require-timer", action="store_true",
                        help="require both WP06-02 logs in addition to the controls")
    args = parser.parse_args()
    timer_checked = replay(args.replay_dir, require_timer=args.require_timer)
    print("WP06-01 software INT 0xff entry, return and isolation passed.")
    if timer_checked:
        print("WP06-02 software INT 0x40, one tick and one mock EOI passed.")
