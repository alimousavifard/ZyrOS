# SPDX-License-Identifier: MIT OR Apache-2.0
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_pm_clock import check, replay, DEBUG, DONE, HALT

DBG = f"[DEBUG] ZYROS_ACPI_FADT_SNAPSHOT_VALIDATED\n{DEBUG}\n{DONE}\n"


def sample(width=24):
    start = (1 << width) - 1000
    return (
        f"[ACPI-FADT] available=1 physical=0x000000000ffe2138 revision=3 length=244 "
        f"pm_timer_width={width} pm_timer_available=1 hw_reduced=0 checksum=valid\n"
        "[STACK-CHECKPOINT] phase=post_boot_info_capture start=0x1\n"
        f"[PM-CLOCK] port=0x0000000000000608 width={width} gas=1 start={start} mid=2580 end=6160 "
        "ticks1=3580 ticks2=3580 polls1=1 polls2=32768 writes=0 if=0 status=passed\n"
        "[STACK-CHECKPOINT] phase=post_boot_info_phase_handoff start=0x1\n"
        f"{HALT}\n"
    )


class ClockTests(unittest.TestCase):
    def test_wrap_replay_on_both_widths(self):
        for width in (24, 32):
            for gas in (0, 1):
                serial = sample(width).replace("gas=1", f"gas={gas}").replace("\n", "\r\n")
                result = check(serial, DBG)
                self.assertEqual(result, ((1 << width) - 1000, 2580, 6160, 1, 32768))

    def test_reject_bad_firmware_or_window(self):
        for old, new in (("width=24 gas", "width=32 gas"), ("hw_reduced=0", "hw_reduced=1"),
                         ("checksum=valid", "checksum=bad"), ("length=244", "length=219"),
                         ("0608", "0609"), ("writes=0", "writes=1"), ("if=0", "if=1"),
                         ("polls1=1", "polls1=0"), ("polls2=32768", "polls2=32769"),
                         ("end=6160", "end=16783376"), ("mid=2580", "mid=2581"),
                         ("ticks1=3580", "ticks1=3579"), ("ticks2=3580", "ticks2=0")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check(sample().replace(old, new), DBG)

    def test_reject_missing_duplicate_misordered_and_mixed_records(self):
        lines = sample().splitlines()
        for rows in (lines[:2]+lines[3:], lines[:2]+[lines[2]]+lines[2:], [lines[2]]+lines,
                     [lines[0],lines[2],lines[1],*lines[3:]], ["[IRQ-TIMER]"]+lines):
            with self.assertRaises(ValueError):
                check("\n".join(rows), DBG)
        for debug in (DBG+DBG, DBG.replace(DEBUG, ""), DBG.replace(DEBUG, DEBUG+" extra")):
            with self.assertRaises(ValueError):
                check(sample(), debug)

    def test_reject_leak_and_missing_pair(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            (path/"qemu-normal-serial.log").write_text(HALT)
            (path/"qemu-normal-debugcon.log").write_text(DONE)
            (path/"qemu-pm-clock-serial.log").write_text(sample())
            with self.assertRaises(FileNotFoundError):
                replay(path)
            (path/"qemu-pm-clock-debugcon.log").write_text(DBG)
            replay(path)
            # NV-06 normal control ends with the debug-exit marker.
            (path/"qemu-normal-debugcon.log").write_text(DONE + "\n[DEBUG] ZYROS_DEBUG_EXIT\n")
            replay(path)
            for suffix, data in (("serial", sample()), ("debugcon", DBG)):
                other = path / f"qemu-lapic-countdown-{suffix}.log"
                other.write_text(data)
                with self.assertRaises(ValueError):
                    replay(path)
                other.unlink()
