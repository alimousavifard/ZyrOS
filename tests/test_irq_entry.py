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
END = ("[STACK] phase=final_runtime_ready stack_bytes=65536 high_water_bytes=23736 "
       "headroom_bytes=41544 canary_bytes=256\n[ OK ] ZyrOS is alive. CPU halted safely.\n")
MARKER = "[DEBUG] ZYROS_IRQ_ENTRY_PASSED\n"
DONE = "[DEBUG] ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED\n[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE\n"


class IrqEntryTests(unittest.TestCase):
    def test_complete_software_probe_and_control(self):
        check_boot(BOOT + END, DONE, False)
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
                         ("41544", "41543"), ("23736 headroom_bytes=41544", "32513 headroom_bytes=32767")):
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
