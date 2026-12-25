# SPDX-License-Identifier: MIT OR Apache-2.0
"""Regression fixtures for WP06 software entry and profile isolation."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_irq_entry import check_boot, replay  # noqa: E402

BOOT = """[ACPI-MADT] available=1 processors=1 io_apics=1 local_apic=0x00000000fee00000 checksum=valid
[APIC-BASE] mode=xapic physical_base=0x00000000fee00000 raw=0x00000000fee00900 bsp=1 madt_reconciliation=match
[PAGING] levels=4 root=0x0000000000100000 physical_bits=40
[CPU] CR0=0x0000000080010011 CR3=0x0000000000100000 CR4=0x0000000000000020 EFER=0x0000000000000d00
[ OK ] CPU exception IDT installed (vectors 0-31)
"""
PROBE = ("[IRQ-PROBE] source=software vector=255 frame_bytes=168 gprs=15 rsp_restored=1 "
         "flags_restored=1 df_clear_on_call=1 if=0 eoi=0 gate_restored=1 status=passed\n")
END = ("[STACK] phase=final_runtime_ready stack_bytes=81920 high_water_bytes=23736 "
       "headroom_bytes=57928 canary_bytes=256\n[ OK ] ZyrOS is alive. CPU halted safely.\n")
MARKER = "[DEBUG] ZYROS_IRQ_ENTRY_PASSED\n"
DONE = "[DEBUG] ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED\n[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE\n"


class IrqEntryTests(unittest.TestCase):
    def test_complete_software_probe_and_control(self):
        check_boot(BOOT + END, DONE, False)
        # NV-06 normal control ends with the debug-exit marker.
        check_boot(BOOT + END, DONE + "[DEBUG] ZYROS_DEBUG_EXIT\n", False)
        with self.assertRaises(ValueError):
            check_boot(BOOT + PROBE + END, MARKER + DONE + "[DEBUG] ZYROS_DEBUG_EXIT\n", True)
        check_boot((BOOT + PROBE + END).replace("\n", "\r\n"),
                   (MARKER + DONE).replace("\n", "\r\n"), True)

    def test_reject_each_altered_field(self):
        for field in PROBE.split()[1:]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                check_boot(BOOT + PROBE.replace(field, field + "0") + END, MARKER + DONE, True)

    def test_reject_bad_frame_context_or_stack(self):
        log = BOOT + PROBE + END
        for bad in ("[EXCEPTION] vector=3", "[PANIC]", "[FAIL]", "[APIC-LIVE-PUBLISHED]"):
            with self.assertRaises(ValueError):
                check_boot(bad + "\n" + log, MARKER + DONE, True)
        for old, new in (("processors=1", "processors=2"), ("vectors 0-31", "vectors 0-32"),
                         ("57928", "57927"), ("23736 headroom_bytes=57928", "48897 headroom_bytes=32767")):
            with self.assertRaises(ValueError):
                check_boot(log.replace(old, new), MARKER + DONE, True)

    def test_order_multiplicity_and_isolation(self):
        for log in (BOOT + END, BOOT + END + PROBE, BOOT + PROBE * 2 + END, PROBE + BOOT + END):
            with self.assertRaises(ValueError):
                check_boot(log, MARKER + DONE, True)
        for debug in (DONE, MARKER * 2 + DONE, DONE + MARKER, "[DEBUG] ZYROS_IRQ_ENTRY_FAILED\n" + MARKER + DONE):
            with self.assertRaises(ValueError):
                check_boot(BOOT + PROBE + END, debug, True)
        with self.assertRaises(ValueError):
            check_boot(BOOT + PROBE + END, MARKER + DONE, False)

    def test_require_both_logs_and_no_leak_to_other_profiles(self):
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root)
            (folder / "qemu-normal-serial.log").write_text(BOOT + END)
            (folder / "qemu-normal-debugcon.log").write_text(DONE)
            with self.assertRaises(FileNotFoundError):
                replay(folder)
            (folder / "qemu-irq-entry-serial.log").write_text(BOOT + PROBE + END)
            with self.assertRaises(FileNotFoundError):
                replay(folder)
            (folder / "qemu-irq-entry-debugcon.log").write_text(MARKER + DONE)
            replay(folder)
            for suffix, token in (("serial", PROBE), ("debugcon", MARKER)):
                path = folder / f"qemu-ioapic-mask-{suffix}.log"
                path.write_text(token)
                with self.assertRaises(ValueError):
                    replay(folder)
                path.unlink()


TIMER_FRAME = PROBE.replace("vector=255", "vector=64")
TICK = "[IRQ-TIMER] source=software ticks=1 mock_eoi=1 hardware_eoi=0 if=0 status=passed\n"
TIMER_MARKER = "[DEBUG] ZYROS_IRQ_TIMER_PASSED\n"


class TimerTests(unittest.TestCase):
    def check_timer(self, records, debug=TIMER_MARKER):
        check_boot(BOOT + records + END, debug + DONE, True, timer=True)

    def test_timer_fields_and_delivery_source(self):
        self.check_timer(TIMER_FRAME + TICK)
        for record in (TIMER_FRAME, TICK):
            for field in record.split()[1:]:
                with self.subTest(field=field), self.assertRaises(ValueError):
                    self.check_timer((TIMER_FRAME + TICK).replace(field, field + "0"))
        for counts in ("ticks=0 mock_eoi=1", "ticks=1 mock_eoi=0", "ticks=2 mock_eoi=2",
                       "ticks=1 mock_eoi=2", "ticks=2 mock_eoi=1"):
            with self.assertRaises(ValueError):
                self.check_timer(TIMER_FRAME + TICK.replace("ticks=1 mock_eoi=1", counts))

    def test_timer_order_and_control_isolation(self):
        for records in (PROBE + TICK, TIMER_FRAME, TICK, TICK + TIMER_FRAME,
                        TIMER_FRAME + TICK * 2, TIMER_FRAME * 2 + TICK, TICK + TIMER_FRAME + TICK):
            with self.assertRaises(ValueError):
                self.check_timer(records)
        for marker in ("", MARKER, TIMER_MARKER * 2, TICK + TIMER_MARKER):
            with self.assertRaises(ValueError):
                self.check_timer(TIMER_FRAME + TICK, marker)
        for probe in (False, True):
            with self.assertRaises(ValueError):
                check_boot(BOOT + TIMER_FRAME + TICK + END, TIMER_MARKER + DONE, probe)

    def test_timer_pair_required_by_ci_and_partial_archive_rejected(self):
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root)
            for name, records, marker in (("normal", "", ""), ("irq-entry", PROBE, MARKER)):
                (folder / f"qemu-{name}-serial.log").write_text(BOOT + records + END)
                (folder / f"qemu-{name}-debugcon.log").write_text(marker + DONE)
            self.assertFalse(replay(folder))
            with self.assertRaises(FileNotFoundError):
                replay(folder, require_timer=True)
            serial = folder / "qemu-irq-timer-serial.log"
            debug = folder / "qemu-irq-timer-debugcon.log"
            serial.write_text((BOOT + TIMER_FRAME + TICK + END).replace("\n", "\r\n"))
            with self.assertRaises(FileNotFoundError):
                replay(folder)
            debug.write_text(TIMER_MARKER + DONE)
            self.assertTrue(replay(folder, require_timer=True))
            serial.unlink()
            with self.assertRaises(FileNotFoundError):
                replay(folder)
