#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""FIX-01 (ADR-108) strict verdict for one stability boot.

A boot counts as clean only when ALL of these hold:
  * QEMU exited via the isa-debug-exit shutdown status
    (33 = (0x10 << 1) | 1), not a timeout or crash;
  * the log carries exactly the clean terminal record
    (`[RT-RESULT] terminal=clean ... power_shutdown=1`);
  * no `[RT-FAIL]`, watchdog terminal or panic appears;
  * the shared operational checker
    (`check_runtime_gate.check_operational`, production /
    shutdown) accepts the whole record set.

The previous harness accepted any log containing the word
"shutdown" and ignored the QEMU exit status, so a
watchdog-killed boot could be reported as clean.
"""
import sys

sys.path.insert(0, "scripts")
from check_runtime_gate import CheckError, check_operational

DEBUG_EXIT_SHUTDOWN = 33
FORBIDDEN = ("[RT-FAIL]", "[PANIC]", "terminal=watchdog",
             "terminal=fail", "terminal=kill")


def verdict(serial, qemu_exit):
    """Return (ok, reason) for one stability boot log."""
    if qemu_exit != DEBUG_EXIT_SHUTDOWN:
        return False, (f"qemu exit {qemu_exit} != "
                       f"{DEBUG_EXIT_SHUTDOWN} (debug-exit shutdown)")
    for forbidden in FORBIDDEN:
        if forbidden in serial:
            return False, f"log contains {forbidden}"
    if "[RT-RESULT] terminal=clean " not in serial:
        return False, "missing [RT-RESULT] terminal=clean"
    if "power_shutdown=1" not in serial:
        return False, "missing power_shutdown=1"
    try:
        check_operational(serial, "production", "shutdown")
    except CheckError as error:
        return False, f"operational checker: {error}"
    return True, "clean"


def main(argv):
    if len(argv) != 3:
        print("usage: check_stability_boot.py LOG QEMU_EXIT",
              file=sys.stderr)
        return 2
    with open(argv[1], encoding="utf-8", errors="replace") as log:
        serial = log.read()
    ok, reason = verdict(serial, int(argv[2]))
    print(("PASS: " if ok else "FAIL: ") + reason)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
