#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay the isolated software INT test alongside its normal-boot control."""

from pathlib import Path
import argparse
import re

from check_apic_publication import cpu_snapshot, one_line, require


PROFILE = "qemu-irq-entry"
PASS = ("[IRQ-PROBE] source=software vector=255 frame_bytes=168 gprs=15 rsp_restored=1 "
        "flags_restored=1 df_clear_on_call=1 if=0 eoi=0 gate_restored=1 status=passed")
DEBUG = "[DEBUG] ZYROS_IRQ_ENTRY_PASSED"
FINAL = "[DEBUG] ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED"
DONE = "[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE"
HALT = "[ OK ] ZyrOS is alive. CPU halted safely."


def check_boot(serial, debug, probe):
    cpu_snapshot(serial)
    for marker in ("[FAIL]", "[PANIC]", "[EXCEPTION]", "_FAILED", "[APIC-LIVE-",
                   "[APIC-RETAINED-", "[BUDDY-PGTABLE]", "ZYROS_APIC_LIVE_"):
        require(marker not in serial + debug, f"unexpected evidence {marker}")
    require(one_line(serial, "[ OK ] CPU exception IDT installed") ==
            "[ OK ] CPU exception IDT installed (vectors 0-31)", "exception gate setup missing")
    stack = one_line(serial, "[STACK] phase=final_runtime_ready ")
    match = re.fullmatch(
        r"\[STACK\] phase=final_runtime_ready stack_bytes=65536 high_water_bytes=(\d+) "
        r"headroom_bytes=(\d+) canary_bytes=256", stack)
    require(match and sum(map(int, match.groups())) == 65280 and int(match[2]) >= 32768,
            "inconsistent final stack or insufficient headroom")
    serial_tail = ([PASS] if probe else []) + [stack, HALT]
    debug_tail = ([DEBUG] if probe else []) + [FINAL, DONE]
    require(serial.splitlines()[-len(serial_tail):] == serial_tail
            and debug.splitlines()[-len(debug_tail):] == debug_tail,
            "incomplete or out-of-order IRQ boot")
    require(serial.count("[IRQ-") == int(probe) and debug.count("ZYROS_IRQ_") == int(probe)
            and serial.count(HALT) == debug.count(DONE) == debug.count(FINAL) == 1,
            "unexpected or repeated IRQ or boot record")


def replay(directory):
    for profile in ("qemu-normal", PROFILE):
        check_boot((directory / f"{profile}-serial.log").read_text(),
                   (directory / f"{profile}-debugcon.log").read_text(), profile == PROFILE)
    for suffix, token in (("serial", "[IRQ-"), ("debugcon", "ZYROS_IRQ_")):
        for path in directory.glob(f"qemu-*-{suffix}.log"):
            if path.name != f"{PROFILE}-{suffix}.log":
                require(token not in path.read_text(), f"IRQ probe leaked into {path.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", type=Path, required=True)
    args = parser.parse_args()
    replay(args.replay_dir)
    print("WP06-01 software INT 0xff entry, return and isolation passed.")
