# SPDX-License-Identifier: MIT OR Apache-2.0
"""Host-side regressions for the independent terminal APIC check."""

import sys
import subprocess
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_apic_publication import (  # noqa: E402
    ACCESSED, DONE, FLAGS, check_cycle, check_log, check_plan, inspect, replay_directory, replay_walk, walk,
)


SERIAL = """[CPU-PAT] available=1 raw=0x0000010500070406 uc_index=3
[APIC-LIVE-PUBLISHED] parent_level=4 parent_index=508 entry=0x8000000000200003 publications=1 retries=0 pre_invlpg=4
[APIC-LIVE-LEAF] va=0xfffffe0000000000 pa=0x00000000fee00000 pat_uc_index=3 bytes=4096 rw=1 supervisor=1 nx=1 global=0 aliases=1
[APIC-LIVE-LEAF] va=0xfffffe0000001000 pa=0x00000000fec00000 pat_uc_index=3 bytes=4096 rw=1 supervisor=1 nx=1 global=0 aliases=1
[STACK-CHECKPOINT] phase=buddy_apic_published start=0x1 stack_bytes=81920 current_depth_bytes=1000 high_water_bytes=23736 headroom_bytes=57928 canary_bytes=256
[APIC-LIVE-VERIFIED] targets=2 guards=2 post_invlpg=4 tables_before=11 tables_after=14 held_tokens=3 free_frames=13 cpu_unchanged=1 mmio_dereferences=0 terminal=1
"""


class PublicationTests(unittest.TestCase):
    def setUp(self):
        self.pages = {i << 20: [0]*512 for i in range(1, 5)}
        self.pages[1 << 20][508] = (2 << 20) | FLAGS
        self.pages[2 << 20][0] = (3 << 20) | FLAGS
        self.pages[3 << 20][0] = (4 << 20) | FLAGS
        self.pages[4 << 20][:2] = [FLAGS | 0xfee00018, FLAGS | 0xfec00018]

    def verify(self, serial=SERIAL):
        walk(1 << 20, *check_log(serial, DONE), self.pages.__getitem__)

    def test_crlf_and_hardware_accessed(self):
        self.verify(SERIAL.replace("\n", "\r\n"))
        for page in self.pages.values():
            for i, value in enumerate(page):
                if value:
                    page[i] |= ACCESSED
        self.verify()

    def test_dynamic_pat_bit(self):
        self.pages[4 << 20][:2] = [FLAGS | 0xfee00080, FLAGS | 0xfec00080]
        self.verify(SERIAL.replace("uc_index=3", "uc_index=4").replace("05000704", "00050704"))

    def test_guard_and_unused_entries(self):
        for frame, slot in [(1, 507), (2, 1), (3, 511), (4, 2), (4, 511)]:
            page = self.pages[frame << 20]
            page[slot] = ACCESSED
            with self.assertRaises(ValueError):
                self.verify()
            page[slot] = 0

    def test_permissions_physical_address_and_dirty(self):
        for frame, slot in [(1, 508), (2, 0), (3, 0), (4, 0), (4, 1)]:
            for bit in (0, 1, 2, 3, 4, 6, 7, 8, 9, 63):
                page = self.pages[frame << 20]
                page[slot] ^= 1 << bit
                with self.assertRaises(ValueError):
                    self.verify()
                page[slot] ^= 1 << bit
        self.pages[4 << 20][1] ^= 4096
        with self.assertRaises(ValueError):
            self.verify()

    def test_never_follow_mmio_cycle_or_short_read(self):
        for address in (0xfee00000, 0xfec00000, 0, 1 << 20, 2 << 20):
            self.pages[2 << 20][0] = address | FLAGS
            with self.assertRaises(ValueError):
                self.verify()
        self.pages[1 << 20].pop()
        with self.assertRaises(ValueError):
            self.verify()

    def test_ambiguous_or_incomplete_evidence(self):
        rows = SERIAL.splitlines()
        for lines in (rows[:-1], rows + [rows[-1]], rows[:2]+rows[2:4][::-1]+rows[4:],
                      ["[FAIL]"] + rows, ["[APIC-RETAINED-ABORT]"] + rows):
            with self.assertRaises(ValueError):
                self.verify("\n".join(lines))
        for debug in ("", DONE+"\n"+DONE, DONE+"\n[PANIC]"):
            with self.assertRaises(ValueError):
                check_log(SERIAL, debug)

    def test_consistent_inventory_cpu_and_stack(self):
        for old, new in (("14 held", "13 held"), ("held_tokens=3", "held_tokens=2"),
                         ("57928", "57929"), ("23736 headroom_bytes=57928", "33280 headroom_bytes=32000"),
                         ("05000704", "05010704"), ("unchanged=1", "unchanged=0"),
                         ("pre_invlpg=4", "pre_invlpg=3"), ("post_invlpg=4", "post_invlpg=3")):
            with self.assertRaises(ValueError):
                self.verify(SERIAL.replace(old, new))


CYCLE = SERIAL.replace("terminal=1", "terminal=0") + """[APIC-LIVE-UNMAPPED] leaves=2 parents=3 zero_entries=1536 retries=0 unmap_invlpg=4 tables_restored=11 target_aliases=0 guards=2 held_tokens=3 root_zero=1 cpu_unchanged=1
[STACK-CHECKPOINT] phase=buddy_apic_offline_subtree_frames_cleared start=0x1
[STACK-CHECKPOINT] phase=buddy_apic_active_plan_frames_released start=0x1
[APIC-RETAINED-ABORT] frames_cleared=3 zero_entries=1536 frames_released=3 free_frames=16 status=passed
"""


class LiveCycleTests(unittest.TestCase):
    def test_reclaiming_and_terminal_profiles_are_distinct(self):
        check_cycle(CYCLE.replace("\n", "\r\n"))
        with self.assertRaises(ValueError):
            check_cycle(SERIAL)
        with self.assertRaises(ValueError):
            check_log(CYCLE, DONE)

    def test_rejects_missing_repeated_or_reordered_steps(self):
        rows = CYCLE.splitlines()
        for i in range(len(rows)):
            for copy in ([], [rows[i]] * 2):
                with self.subTest(index=i, count=len(copy)), self.assertRaises(ValueError):
                    check_cycle("\n".join(rows[:i] + copy + rows[i+1:]))
        for i in range(1, len(rows)-1):
            swapped = rows.copy()
            swapped[i], swapped[i+1] = swapped[i+1], swapped[i]
            with self.subTest(index=i), self.assertRaises(ValueError):
                check_cycle("\n".join(swapped))

    def test_reclaim_requires_exact_accounting_and_absence(self):
        for valid, bad in (("terminal=0", "terminal=1"), ("tables_restored=11", "tables_restored=14"),
                           ("root_zero=1", "root_zero=0"), ("target_aliases=0", "target_aliases=1"),
                           ("parents=3", "parents=2"), ("leaves=2", "leaves=1"),
                           ("zero_entries=1536", "zero_entries=1535"), ("unmap_invlpg=4", "unmap_invlpg=3"),
                           ("free_frames=16", "free_frames=15"), ("held_tokens=3", "held_tokens=2"),
                           ("frames_released=3", "frames_released=0"), ("guards=2", "guards=1"),
                           ("0x8000000000200003", "0x8000000000200007")):
            with self.subTest(field=valid), self.assertRaises(ValueError):
                check_cycle(CYCLE.replace(valid, bad))

    def test_one_accessed_retry_per_slot_at_most(self):
        for count in range(6):
            check_cycle(CYCLE.replace("1536 retries=0", f"1536 retries={count}"))
        for bad in ("6", "00", "-1", "0 retries=1"):
            with self.assertRaises(ValueError):
                check_cycle(CYCLE.replace("1536 retries=0", f"1536 retries={bad}"))


# Independent q35 fixtures. The middle profiles also pause during teardown.
BOUNDARIES = (
    ("qemu-buddy-capacity-bitmap", "install", 0),
    ("qemu-ist", "partial", 1),
    ("qemu-cr3-rollback", "partial", 2),
    ("qemu-hhdm-nx-rollback", "partial", 3),
    ("qemu-buddy-capacity-prepared-descriptors", "flush", 4),
)
ROLLBACK = "[APIC-LIVE-ROLLBACK-ONLY] checked_words=1536"


def final_flush(prefix):
    return [
        f"[APIC-LIVE-UNMAP-PAUSED] cleared=5 prefix={prefix} held_tokens=3",
        f"[APIC-LIVE-UNMAP-FLUSH] prefix={prefix} suffix={4-prefix} total=4 "
        "root_zero=1 zero_entries=1536 held_tokens=3",
    ]


def with_cancellation(log, stage, count):
    rows = log.replace("[APIC-LIVE-VERIFIED]", ROLLBACK).splitlines()
    pos = next(i for i, line in enumerate(rows) if line.startswith("[APIC-LIVE-PUBLISHED]")) + 1
    rows[pos:pos] = [
        f"[APIC-LIVE-CANCELLED] after={stage} completed_invlpg={count} held_tokens=3",
        f"[APIC-LIVE-FLUSH-COMPLETE] prefix={count} suffix={4-count} total=4 root_unchanged=1 held_tokens=3",
    ]
    end = next(i for i, line in enumerate(rows) if line.startswith("[APIC-LIVE-UNMAPPED]"))
    rows[end:end] = final_flush((2, 3, 4, 0, 1)[count])
    return "\n".join(rows) + "\n"


class ResumeTests(unittest.TestCase):
    cuts = (
        ("qemu-exception", 1, 14),
        ("qemu-ist", 2, 14),
        ("qemu-cr3-rollback", 3, 13),
        ("qemu-hhdm-nx-rollback", 4, 12),
        ("qemu-buddy-capacity-free-blocks", 5, 11),
    )

    @staticmethod
    def receipt(cut, tables):
        return (f"[APIC-LIVE-RESUMED] cleared={cut} remaining={5-cut} active_tables={tables} "
                "checked_words=1536 held_tokens=3 attempts=1\n")

    def test_each_profile_requires_its_own_cut(self):
        for profile, cut, tables in self.cuts:
            marker = self.receipt(cut, tables)
            log = CYCLE.replace("[APIC-LIVE-UNMAPPED]", marker + "[APIC-LIVE-UNMAPPED]")
            if 2 <= cut <= 4:
                log = with_cancellation(log, "partial", cut - 1)
            check_cycle(log.replace("\n", "\r\n"), profile)
            for other, _, _ in self.cuts:
                if profile != other:
                    with self.assertRaises(ValueError):
                        check_cycle(log, other)
            plain = log.replace(marker, "")
            for bad in (plain, log.replace(marker, marker * 2), plain + marker, marker + plain):
                with self.assertRaises(ValueError):
                    check_cycle(bad, profile)

    def test_resume_rejects_inconsistent_or_incomplete_proof(self):
        marker = self.receipt(3, 13)
        log = CYCLE.replace("[APIC-LIVE-UNMAPPED]", marker + "[APIC-LIVE-UNMAPPED]")
        log = with_cancellation(log, "partial", 2)
        check_cycle(log, "qemu-cr3-rollback")
        for old, new in (("remaining=2", "remaining=3"), ("active_tables=13", "active_tables=14"),
                         ("checked_words=1536", "checked_words=1535"), ("attempts=1", "attempts=2"),
                         ("held_tokens=3", "held_tokens=2"), ("cleared=3", "cleared=03")):
            with self.assertRaises(ValueError):
                check_cycle(log.replace(marker, marker.replace(old, new)), "qemu-cr3-rollback")

    def test_uninterrupted_control(self):
        profile = "qemu-buddy-capacity-committed-descriptors"
        check_cycle(CYCLE, profile)
        with self.assertRaises(ValueError):
            check_cycle(CYCLE + self.receipt(1, 14), profile)
        with self.assertRaises(ValueError):
            check_cycle(CYCLE, "qemu-unknown")


class CancellationTests(unittest.TestCase):
    stages = BOUNDARIES
    proof = ROLLBACK

    def cancelled(self, stage, count):
        log = with_cancellation(CYCLE, stage, count)
        if stage == "partial":
            marker = ResumeTests.receipt(count + 1, 15 - count)
            log = log.replace("[APIC-LIVE-UNMAP-PAUSED]", marker + "[APIC-LIVE-UNMAP-PAUSED]")
        return log.splitlines()

    def test_all_boundaries_require_exact_receipts(self):
        for profile, stage, count in self.stages:
            rows = self.cancelled(stage, count)
            log = "\r\n".join(rows)
            check_cycle(log, profile)
            for wrong in (None, "qemu-buddy-capacity-committed-descriptors",
                          "qemu-exception", next(p for p, _, _ in self.stages if p != profile)):
                with self.assertRaises(ValueError):
                    check_cycle(log, wrong)
            with self.assertRaises(ValueError):
                check_cycle(CYCLE, profile)
            with self.assertRaises(ValueError):
                check_log(log, DONE)

    def test_reject_wrong_stage_counts_and_false_commit(self):
        for profile, stage, count in self.stages:
            rows = self.cancelled(stage, count)
            log = "\n".join(rows)
            for old, new in ((self.proof, "[APIC-LIVE-VERIFIED]"),
                             ("checked_words=1536", "checked_words=1535"),
                             ("post_invlpg=4", "post_invlpg=8"),
                             (f"completed_invlpg={count}", "completed_invlpg=5"),
                             (f"prefix={count}", f"prefix={4-count}" if count != 2 else "prefix=1"),
                             (f"suffix={4-count}", "suffix=5"), ("total=4", "total=8"),
                             ("root_unchanged=1", "root_unchanged=0"),
                             (f"after={stage}", "after=unknown"),
                             ("held_tokens=3", "held_tokens=2"),
                             ("mmio_dereferences=0", "mmio_dereferences=1")):
                with self.subTest(profile=profile, field=old), self.assertRaises(ValueError):
                    check_cycle(log.replace(old, new, 1), profile)

    def test_reject_missing_duplicate_or_late_cancellation(self):
        for profile, stage, count in self.stages:
            rows = self.cancelled(stage, count)
            for i in range(1, len(rows)):
                for replacement in ([], [rows[i], rows[i]]):
                    with self.assertRaises(ValueError):
                        check_cycle("\n".join(rows[:i] + replacement + rows[i+1:]), profile)
                if i != 2:
                    swapped = rows.copy()
                    swapped[2], swapped[i] = swapped[i], swapped[2]
                    with self.assertRaises(ValueError):
                        check_cycle("\n".join(swapped), profile)

    def test_same_total_cannot_hide_skipped_or_repeated_pages(self):
        for profile, stage, count in self.stages:
            rows = self.cancelled(stage, count)
            for shifted in range(5):
                if count == shifted:
                    continue
                forged = rows.copy()
                forged[3] = self.cancelled(stage, shifted)[3]
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(forged), profile)

    def test_missing_or_reordered_completion(self):
        for profile, stage, count in self.stages:
            rows = self.cancelled(stage, count)
            for i in range(1, len(rows)):
                if i == 3:
                    continue
                forged = rows.copy()
                forged[3], forged[i] = forged[i], forged[3]
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(forged), profile)

    def test_final_batch_rejects_reused_or_shifted_cursor(self):
        for profile, stage, count in self.stages:
            rows = self.cancelled(stage, count)
            pos = next(i for i, row in enumerate(rows) if row.startswith("[APIC-LIVE-UNMAP-PAUSED]"))
            self.assertNotEqual(rows[pos:pos+2], final_flush(count))
            for other in range(5):
                if rows[pos:pos+2] == final_flush(other):
                    continue
                for offset, length in ((0, 1), (1, 1), (0, 2)):
                    forged = rows.copy()
                    forged[pos+offset:pos+offset+length] = final_flush(other)[offset:offset+length]
                    with self.assertRaises(ValueError):
                        check_cycle("\n".join(forged), profile)

    def test_final_batch_requires_proof_before_unmap_and_reclaim(self):
        for profile, stage, count in self.stages:
            rows = self.cancelled(stage, count)
            pos = next(i for i, row in enumerate(rows) if row.startswith("[APIC-LIVE-UNMAP-PAUSED]"))
            for index in (pos, pos+1):
                for dest in range(1, len(rows)):
                    if index == dest:
                        continue
                    forged = rows.copy()
                    forged.insert(dest, forged.pop(index))
                    with self.assertRaises(ValueError):
                        check_cycle("\n".join(forged), profile)
            for offset, old, new in ((0, "cleared=5", "cleared=4"), (0, "held_tokens=3", "held_tokens=2"),
                                     (1, "root_zero=1", "root_zero=0"), (1, "zero_entries=1536", "zero_entries=1535"),
                                     (1, "held_tokens=3", "held_tokens=0"), (1, "total=4", "total=3")):
                forged = rows.copy()
                forged[pos+offset] = forged[pos+offset].replace(old, new)
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(forged), profile)

    def test_uninterrupted_control_rejects_final_pause(self):
        control = "qemu-buddy-capacity-committed-descriptors"
        for prefix in range(5):
            forged = CYCLE.replace("[APIC-LIVE-UNMAPPED]", "\n".join(final_flush(prefix)) +
                                   "\n[APIC-LIVE-UNMAPPED]")
            with self.assertRaises(ValueError):
                check_cycle(forged, control)


CPU = """[ACPI-MADT] available=1 processors=1 io_apics=1 local_apic=0x00000000fee00000 checksum=valid
[APIC-BASE] mode=xapic physical_base=0x00000000fee00000 raw=0x00000000fee00900 bsp=1 madt_reconciliation=match
[PAGING] levels=4 root=0x0000000000100000 physical_bits=40
[CPU] CR0=0x0000000080010011 CR3=0x0000000000100000 CR4=0x0000000000000020 EFER=0x0000000000000d00
"""
REGS = "RFL=00000046 CPL=0 HLT=1\nCR0=80010011 CR3=00100000 CR4=00000020 EFER=00000d00"
PLAN = """[APIC-ACTIVE-TXN-PLAN] pages=2 guard_pages=2 active_tables=11 missing_tables=3 frames_zeroed=3 frames_released=3 aliases=0 tlb_plans=4 pat_uc_index=3 paging_levels=4 target_missing_parent_table=0x0000000000100000 target_missing_parent_index=508 leading_guard_missing_parent_table=0x0000000000100000 leading_guard_missing_parent_index=507 paging_state_verified=1 nxe_enabled=1 apic_base_verified=1 active_root_unchanged=1 interrupts_disabled=1 status=passed
"""
FULL_CYCLE = CPU + CYCLE.replace(
    "free_frames=16 ", "free_frames=16 conflict_rejected=1 atomic_parent_zero=1 bad_slots_rejected=2 "
    "active_root_pte_writes=0 tlb_invalidations=0 ") + PLAN


class GateReplayTests(unittest.TestCase):
    def setUp(self):
        pages = [[0]*512 for _ in range(4)]
        pages[0][508] = FLAGS | 0x200000
        pages[1][0] = FLAGS | 0x300000
        pages[2][0] = FLAGS | 0x400000
        pages[3][:2] = [FLAGS | 0xfee00018, FLAGS | 0xfec00018]
        self.trace = "info registers\n" + REGS + "\n"
        for i, page in enumerate(pages, 1):
            start = i << 20
            self.trace += f"xp /512gx {start:#x}\n"
            self.trace += "".join(f"{start+j*8:016x}: {page[j]:#018x} {page[j+1]:#018x}\n"
                                  for j in range(0, 512, 2))

    def test_offline_walk_lf_and_crlf(self):
        for newline in ("\n", "\r\n"):
            replay_walk(CPU + SERIAL, DONE, self.trace.replace("\n", newline))

    def test_state_mismatch_precedes_monitor_reads(self):
        for old, new in (("46", "246"), ("CPL=0", "CPL=3"), ("HLT=1", "HLT=0"),
                         ("80010011", "80000011"), ("00100000", "00100001"),
                         ("CR4=00000020", "CR4=000000a0"), ("d00", "500"),
                         ("CR3=", "CR3=00100000 CR3="), ("CR3=", "other=")):
            calls = []

            def monitor(command):
                calls.append(command)
                return REGS.replace(old, new)

            with self.subTest(field=old), self.assertRaises(ValueError):
                inspect(monitor, CPU + SERIAL, DONE)
            self.assertEqual(calls, ["info registers"])

    def test_rejects_unbound_or_unsupported_root(self):
        for cpu in (CPU*2, "", CPU.replace("levels=4", "levels=5"),
                    CPU.replace("00100000", "00200000", 1),
                    CPU.replace("0020 EFER", "1020 EFER"), CPU.replace("0d00", "0500"),
                    CPU.replace("bsp=1", "bsp=0"), CPU.replace("processors=1", "processors=2"),
                    CPU.replace("80010011", "80000011")):
            with self.assertRaises(ValueError):
                replay_walk(cpu + SERIAL, DONE, self.trace)

    def test_rejects_malformed_or_extra_dump(self):
        for old, new in (("xp /512gx 0x100000", "xp /512gx 0xfee00000"),
                         ("0000000000100010:", "0000000000100020:"),
                         ("0x80000000fee0001b", "0x80000000fee0001f"),
                         ("0x0000000000000000", "0x10000000000000000")):
            self.assertIn(old, self.trace)
            with self.assertRaises(ValueError):
                replay_walk(CPU + SERIAL, DONE, self.trace.replace(old, new, 1))
        for trace in (self.trace[:-60], self.trace + "xp /512gx 0x100000\n"):
            with self.assertRaises(ValueError):
                replay_walk(CPU + SERIAL, DONE, trace)

    def test_reclaim_plan_must_match_boot(self):
        profile = "qemu-buddy-capacity-committed-descriptors"
        check_plan(FULL_CYCLE, profile)
        for old, new in (("active_tables=11", "active_tables=12"), ("pat_uc_index=3 paging", "pat_uc_index=4 paging"),
                         ("parent_index=507", "parent_index=508"), ("atomic_parent_zero=1", "atomic_parent_zero=0"),
                         ("missing_parent_table=0x0000000000100000", "missing_parent_table=0x0000000000200000"),
                         ("interrupts_disabled=1", "interrupts_disabled=0"), ("pages=2 guard", "pages=2 pages=2 guard")):
            self.assertIn(old, FULL_CYCLE)
            with self.assertRaises(ValueError):
                check_plan(FULL_CYCLE.replace(old, new), profile)
        with self.assertRaises(ValueError):
            check_plan(FULL_CYCLE + PLAN, profile)

    def test_full_directory_missing_debug_and_normal_contamination(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)

            def put(name, data):
                (d / f"qemu-{name}.log").write_text(data)

            gate = (
                "[GATE-PENDING] Pre-gate readiness is NO-GO with blocker 19 only; "
                "production rollback probe and activation run at the gate point.\n"
                "[GATE-BASE] old_root=0x0000000000100000 candidate_root=0x0000000000012000 "
                "blocker_mask=524288 mappings=1530 capacity=512 used=9\n"
                "[GATE-ROLLBACK] candidate_active=1 restored=1 old_cr3=0x0000000000100000 "
                "candidate_cr3=0x0000000000012000 rollback_verified=1\n"
                "[GATE-GO] decision=GO blockers=0 passed_checks=21 blocker_mask=0\n"
                "[GATE-ACTIVE] active_root=0x0000000000012000 active_cr3=0x0000000000012000 "
                "old_root_retained=1 interrupts_disabled=1\n"
                "[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=9 retained=9 "
                "returned=503 root_active_production=1\n"
                "[BUDDY-RETAINED-TABLES] retained=9 reserve_exact=1\n"
                "[RT-BASE] root=0x0000000000012000 gate_retained=9 arena_frames=64 table_frames=5 buddy_free_before=64918 buddy_alloc_before=9 workers=4 users=1 entities=5 quantum=4 tick_cap=1024 init_pid=1 init_frames=24 apic_window=0xfffffe0000000000 stack_window=0xfffffe0200000000 mode=validation watchdog=bounded if=0\n"
                "[RT-APIC] window=0xfffffe0000000000 apic_phys=0x00000000fee00000 aliases=1 pat_uc_index=3 exact_uc=1 calibration_lower=992122262 calibration_upper=1001244909 initial_count=992248 pred_min_pm=3547 pred_max_pm=3580 svr=511 tpr=0 lvtt=65536 unmasked_lvt=0 published=1 retained=1 if=0\n"
                "[RT-INIT-BASE] pid=1 root=0x000000000ff46000 production_root=0x0000000000012000 frames=24 user_leaves=20 guard=1 kernel_half_equal=1 image=13 entry=0x0000000000419232 segments=3 pages=15 retained=1 if=0\n"
                "[RT-STORE-BASE] pci_device=3 io_base=0x000000000000c000 capacity_sectors=32768 queue_size=256 dma_frames=5 buddy_free_before=64790 buddy_free_after=64785 slots=16 valid_slots=2 corrupt_slots=0 boot_count=2 seq=3 note_len=11 note_at_boot=1 mount=healthy unsupported_slots=0 flush=virtio retained=1\n"
                "node: id=0x0123456789abcdef boot_count=2\n"
                "[RT-NODE-ID] id=0x0123456789abcdef boot_count=2 generated=0 persisted=1\n"
                "[RT-NET-BASE] present=1 pci_device=3 io_base=0x000000000000c0c0 mac=52:54:00:12:34:56 rx_queue_size=256 tx_queue_size=256 rx_buffers=8 tx_buffers=8 dma_frames=16 buddy_free_before=64785 buddy_free_after=64769 features=mac retained=1\n"
                "[RT-NET-SELFTEST] result=ok tx=1 rx=1 arp_reply=1 gateway=10.0.2.2 gateway_mac=52:55:0a:00:02:02 tx_len=60 rx_len=64 drops=0\n"
                "[RT-LOAD] id=1 kind=kernel_worker stack=0xfffffe0200001000 guard=1 frames=4 heap_blocks=16\n"
                "[RT-LOAD] id=2 kind=kernel_worker stack=0xfffffe0200006000 guard=1 frames=4 heap_blocks=16\n"
                "[RT-LOAD] id=3 kind=kernel_worker stack=0xfffffe020000b000 guard=1 frames=4 heap_blocks=16\n"
                "[RT-LOAD] id=4 kind=kernel_worker stack=0xfffffe0200010000 guard=1 frames=4 heap_blocks=16\n"
                "[RT-LOAD] id=5 kind=user_process pid=1 root=0x000000000ff46000 user_leaves=20 guard=1 frames=24 kernel_half_equal=1\n"
                "[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 syscall_vector=128 quantum=4 workers=4 users=1 entities=5 tick_cap=1024 mode=validation watchdog=bounded masked_lvt=0 svr_writes=0 gates_permanent=1 retained=1\n"
                "[RT-NET-PROBE] status_word=0x0000000000010101 net_send_eperm=1 net_recv_eperm=1 grant=none\n"
                "[RT-INIT-WRITE] pid=1 len=11 checksum=0x4dcbdaaefdc849ad\n"
                "[RT-ELF-REJECT] image=7 class=wx errno=22 frames=0\n"
                "[RT-ELF-LOAD] pid=21 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa frames=10\n"
                "[RT-SVC-START] svc=1 name=faultsvc image=2 pid=22 start=1 restart=0 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=374\n"
                "[RT-SVC-EXIT] svc=1 name=faultsvc pid=22 status=270 class=failure action=restart restarts=0 ready_tick=379\n"
                "[RT-SVC-START] svc=1 name=faultsvc image=2 pid=23 start=2 restart=1 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=380\n"
                "[RT-SVC-EXIT] svc=1 name=faultsvc pid=23 status=270 class=failure action=restart restarts=1 ready_tick=385\n"
                "[RT-SVC-START] svc=1 name=faultsvc image=2 pid=24 start=3 restart=2 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=386\n"
                "[RT-SVC-EXIT] svc=1 name=faultsvc pid=24 status=270 class=failure action=failed restarts=2 ready_tick=387\n"
                "[RT-SVC-FAILED] svc=1 name=faultsvc starts=3 restarts=2 class=budget-exhausted node=up\n"
                "[RT-SVC-REJECT] svc=1 name=faultsvc class=budget-exhausted errno=11 frames=0\n"
                "[RT-SVC-START] svc=2 name=oksvc image=8 pid=25 start=1 restart=0 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=389\n"
                "[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=25 count=1\n"
                "[RT-SVC-EXIT] svc=2 name=oksvc pid=25 status=0 class=success action=restart restarts=0 ready_tick=394\n"
                "[RT-SVC-START] svc=2 name=oksvc image=8 pid=26 start=2 restart=1 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=395\n"
                "[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=26 count=2\n"
                "[RT-SVC-EXIT] svc=2 name=oksvc pid=26 status=0 class=success action=stopped restarts=1 ready_tick=397\n"
                "[RT-SVC-START] svc=3 name=oncesvc image=1 pid=27 start=1 restart=0 policy=never max_restarts=0 backoff_ticks=0 health=exit-watch tick=398\n"
                "[RT-SVC-EXIT] svc=3 name=oncesvc pid=27 status=7 class=failure action=stopped restarts=0 ready_tick=399\n"
                "[RT-SVC-REJECT] svc=3 name=oncesvc class=policy-never errno=1 frames=0\n"
                "[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270\n"
                "[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0\n"
                "[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7\n"
                "[RT-CONSOLE-LINE] seq=1 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=9 serial_bytes=0\n"
                "[RT-CONSOLE-LINE] seq=2 len=5 checksum=0x9d5252b2c42bc01b source=injected injected_bytes=15 serial_bytes=0\n"
                "[RT-OP-CMD] seq=1 cmd=unknown len=5 checksum=0x9d5252b2c42bc01b result=einval\n"
                "[RT-INIT-WRITE] pid=1 len=16 checksum=0xccd0ef4301b15d76\n"
                "[RT-CONSOLE-LINE] seq=3 len=4 checksum=0x0a9918cc5fa26aba source=injected injected_bytes=20 serial_bytes=0\n"
                "[RT-OP-CMD] seq=2 cmd=help len=4 checksum=0x0a9918cc5fa26aba result=1\n"
                "[RT-INIT-WRITE] pid=1 len=67 checksum=0x790d0b82bd572f73\n"
                "[RT-CONSOLE-LINE] seq=4 len=6 checksum=0x7f69d4b5288ba9cf source=injected injected_bytes=27 serial_bytes=0\n"
                "[RT-OP-CMD] seq=3 cmd=health len=6 checksum=0x7f69d4b5288ba9cf result=9\n"
                "[RT-HEALTH] id=0x0123456789abcdef boot_count=2 uptime_ticks=123 sampled_tick=123 age_ticks=0 svc=failed/2,stopped/1,stopped/0,idle/0 cpu=1 ram_frames=64899 dev=blk,com1,lapic\n"
                "[RT-INIT-WRITE] pid=1 len=124 checksum=0x151df3da9d05c7a4\n"
                "[RT-CONSOLE-LINE] seq=5 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=34 serial_bytes=0\n"
                "[RT-OP-CMD] seq=4 cmd=status len=6 checksum=0xc4d5696d6cc12c2f result=2\n"
                "[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270\n"
                "[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0\n"
                "[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7\n"
                "[RT-INIT-WRITE] pid=1 len=67 checksum=0xbcdc3eee5752f38d\n"
                "[RT-CONSOLE-LINE] seq=6 len=5 checksum=0x4328f78ab20e1f98 source=injected injected_bytes=40 serial_bytes=0\n"
                "[RT-OP-CMD] seq=5 cmd=spawn len=5 checksum=0x4328f78ab20e1f98 result=3\n"
                "[RT-ELF-LOAD] pid=28 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa frames=10\n"
                "[RT-INIT-WRITE] pid=1 len=15 checksum=0xd96d13104c4fe23b\n"
                "[RT-CONSOLE-LINE] seq=7 len=4 checksum=0xef9582d72160f199 source=injected injected_bytes=45 serial_bytes=0\n"
                "[RT-OP-CMD] seq=6 cmd=kill len=4 checksum=0xef9582d72160f199 result=4\n"
                "[RT-SVC-START] svc=4 name=killsvc image=9 pid=29 start=1 restart=0 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=400\n"
                "[RT-KILL] pid=29 parent=1 signal=9 status=265 mode=immediate zombie=1\n"
                "[RT-SVC-EXIT] svc=4 name=killsvc pid=29 status=265 class=failure action=restart restarts=0 ready_tick=402\n"
                "[RT-SVC-START] svc=4 name=killsvc image=9 pid=30 start=2 restart=1 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=403\n"
                "[RT-KILL] pid=30 parent=1 signal=9 status=265 mode=immediate zombie=1\n"
                "[RT-SVC-EXIT] svc=4 name=killsvc pid=30 status=265 class=failure action=failed restarts=1 ready_tick=404\n"
                "[RT-SVC-FAILED] svc=4 name=killsvc starts=2 restarts=1 class=budget-exhausted node=up\n"
                "[RT-INIT-WRITE] pid=1 len=29 checksum=0x1363880618ffd773\n"
                "[RT-CONSOLE-LINE] seq=8 len=9 checksum=0x34de395045274b4f source=injected injected_bytes=55 serial_bytes=0\n"
                "[RT-OP-CMD] seq=7 cmd=read-note len=9 checksum=0x34de395045274b4f result=8\n"
                "[RT-STORE-READ] result=ok seq=3 boot_count=2 note_len=11 checksum=0x8cc66a09e4cd8cc5\n"
                "[RT-INIT-WRITE] pid=1 len=18 checksum=0xc9738f799427bf3f\n"
                "[RT-CONSOLE-LINE] seq=9 len=22 checksum=0x86ebcd7f20f7d25a source=injected injected_bytes=78 serial_bytes=0\n"
                "[RT-OP-CMD] seq=8 cmd=write-note len=22 checksum=0x86ebcd7f20f7d25a result=7\n"
                "[RT-STORE-WRITE] seq=4 boot_count=2 note_len=11 checksum=0x8cc66a09e4cd8cc5 flushed=1\n"
                "[RT-INIT-WRITE] pid=1 len=13 checksum=0x191000f617be5fba\n"
                "[RT-CONSOLE-LINE] seq=10 len=9 checksum=0x34de395045274b4f source=injected injected_bytes=88 serial_bytes=0\n"
                "[RT-OP-CMD] seq=9 cmd=read-note len=9 checksum=0x34de395045274b4f result=8\n"
                "[RT-STORE-READ] result=ok seq=4 boot_count=2 note_len=11 checksum=0x8cc66a09e4cd8cc5\n"
                "[RT-INIT-WRITE] pid=1 len=18 checksum=0xc9738f799427bf3f\n"
                "[RT-CONSOLE-LINE] seq=11 len=8 checksum=0xf87c7eeffc6c020b source=injected injected_bytes=97 serial_bytes=0\n"
                "[RT-OP-CMD] seq=10 cmd=shutdown len=8 checksum=0xf87c7eeffc6c020b result=6\n"
                "[RT-POWER] request=shutdown mechanism=debug-exit port=0x501 deferred=finalize\n"
                "[RT-POWER-STOP] step=1 svc=4 name=killsvc state=failed class=already-terminal\n"
                "[RT-POWER-STOP] step=2 svc=3 name=oncesvc state=stopped class=already-terminal\n"
                "[RT-POWER-STOP] step=3 svc=2 name=oksvc state=stopped class=already-terminal\n"
                "[RT-POWER-STOP] step=4 svc=1 name=faultsvc state=failed class=already-terminal\n"
                "[RT-STORE-FLUSH] seq=4 boot_count=2 class=power-stop\n"
                "[RT-POWER-STOP] step=6 svc=0 name=console pid=18 state=running class=stop-next\n"
                "[RT-INIT-WRITE] pid=1 len=17 checksum=0xbbe82e431318e959\n"
                "[RT-INIT-EXIT] pid=1 code=0 dispatches=37 syscalls=7 yields=1 terminal=clean\n"
                "[RT-WAKE] seq=1 id=1 source=wake-sequence\n"
                "[RT-WAKE] seq=2 id=2 source=wake-sequence\n"
                "[RT-WAKE] seq=3 id=1 source=wake-sequence\n"
                "[RT-WAKE] seq=4 id=3 source=wake-sequence\n"
                "[RT-WAKE] seq=5 id=2 source=wake-sequence\n"
                "[RT-WAKE] seq=6 id=4 source=wake-sequence\n"
                "[RT-WAKE] seq=7 id=3 source=wake-sequence\n"
                "[RT-WAKE] seq=8 id=4 source=wake-sequence\n"
                "[RT-RESULT] terminal=clean ticks=274 eois=274 isr_evidence=274 spurious=0 kernel_worker_ticks=122 user_quantum_ticks=90 user_preempt_ticks=30 idle_ticks=32 dispatcher_ticks=0 irq_ticks=0 preemptions=59 deferred_preemptions=0 preempt_min=7 preempt_max=30 worker_preempt_min=7 dispatches=110 switches=220 yields=33 sleeps=9 wakes=9 wake_sequence=12132434 sleep_requested=112 sleep_observed=112 sleep_min_slack=0 sleep_max_slack=0 idle_entries=32 idle_dispatches=1 exits=5 resumes=4 first_runs=5 queue_max_len=5 trans_kk=52 trans_ku=23 trans_uk=21 trans_uu=14 cr3_loads=44 idle_cr3_loads=1 cr3_setup_loads=1 cr3_total_loads=46 work_total=24000000 lock_acquisitions=128 lock_releases=128 lock_max_depth=1 heap_allocs=64 heap_frees=64 heap_live=0 worker_heap_allocs=64 worker_heap_frees=64 buddy_free_before=64918 buddy_free_after=64806 buddy_delta=112 arena_frames=64 stack_frames=16 table_frames=5 init_frames=24 guard_pages=5 max_watermark=1304 min_headroom=15080 closure_latched=1 masked_lvt=0 svr_writes=0 init_pid=1 init_exit_code=0 init_faults=0 init_preemptions=30 init_dispatches=37 init_syscalls=7 init_yields=1 init_sleeps=1 init_wakes=1 init_sleep_observed=32 init_sleep_slack_max=0 init_write_ok=1 init_write_efault=1 init_write_einval=0 init_enosys=1 init_getpid=1 init_spin=24000000 init_error_mask=3 mode=validation watchdog=bounded init_root=0x000000000ff46000 retained=1 if=0\n")
            put("normal-serial", CPU + gate)
            put("normal-debugcon", "[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE\n"
                                   "[DEBUG] ZYROS_CR3_GATE_ACTIVE\n"
                                   "[DEBUG] ZYROS_CRITICAL_TABLE_FRAMES_RETAINED\n"
                                   "[DEBUG] ZYROS_RUNTIME_LOAD\n"
                                   "[DEBUG] ZYROS_RUNTIME_LIVE\n"
                                   "[DEBUG] ZYROS_RUNTIME_DONE\n")
            put("apic-publication-serial", CPU + SERIAL)
            put("apic-publication-debugcon", DONE)
            put("apic-publication-walk", self.trace)
            profiles = {"buddy-capacity-bitmap": with_cancellation(FULL_CYCLE, "install", 0),
                        "buddy-capacity-prepared-descriptors": with_cancellation(FULL_CYCLE, "flush", 4),
                        "buddy-capacity-committed-descriptors": FULL_CYCLE}
            for name, cut, tables in ResumeTests.cuts:
                marker = ResumeTests.receipt(cut, tables)
                cycle = FULL_CYCLE.replace("[APIC-LIVE-UNMAPPED]", marker + "[APIC-LIVE-UNMAPPED]")
                if 2 <= cut <= 4:
                    cycle = with_cancellation(cycle, "partial", cut - 1)
                profiles[name.removeprefix("qemu-")] = cycle
            profiles["exception"] += "[EXCEPTION] vector=3 error=0\n[PANIC] ZyrOS halted after a CPU exception.\n"
            for name, data in profiles.items():
                put(name + "-serial", data)
                put(name + "-debugcon", "[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED\n")
            replay_directory(d)

            def cli(flag):
                checker = Path(__file__).resolve().parents[1] / "scripts/check_apic_publication.py"
                return subprocess.run([sys.executable, str(checker), "--replay-dir", str(d), flag],
                                      capture_output=True, text=True)

            # Exercise argument forwarding, including a completely missing profile.
            absent = cli("--require-lapic")
            self.assertNotEqual(absent.returncode, 0)
            self.assertIn("qemu-lapic-version-serial.log", absent.stderr)
            with self.assertRaises(FileNotFoundError):
                replay_directory(d, require_lapic=True)
            put("lapic-version-serial", LocalVersionTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            put("lapic-version-debugcon", "[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED\n"
                                         "[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE\n")
            replay_directory(d, require_lapic=True)
            self.assertEqual(cli("--require-lapic").returncode, 0)
            absent = cli("--require-ioapic")
            self.assertNotEqual(absent.returncode, 0)
            self.assertIn("qemu-ioapic-discovery-serial.log", absent.stderr)
            put("ioapic-discovery-serial", IoApicDiscoveryTests.sample() +
                "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            put("ioapic-discovery-debugcon", (d / "qemu-lapic-version-debugcon.log").read_text())
            self.assertEqual(cli("--require-ioapic").returncode, 0)
            absent = cli("--require-mask")
            self.assertNotEqual(absent.returncode, 0)
            self.assertIn("qemu-ioapic-mask-serial.log", absent.stderr)
            put("ioapic-mask-serial", IoApicMaskTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-mask").returncode, 0)
            put("ioapic-mask-debugcon", (d / "qemu-lapic-version-debugcon.log").read_text())
            self.assertEqual(cli("--require-mask").returncode, 0)
            absent = cli("--require-isr")
            self.assertNotEqual(absent.returncode, 0)
            self.assertIn("qemu-lapic-isr-serial.log", absent.stderr)
            put("lapic-isr-serial", IsrTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            with self.assertRaises(FileNotFoundError):
                replay_directory(d)
            put("lapic-isr-debugcon", (d / "qemu-lapic-version-debugcon.log").read_text())
            self.assertEqual(cli("--require-isr").returncode, 0)
            self.assertNotEqual(cli("--require-timer-state").returncode, 0)
            put("lapic-isr-serial", TimerStateTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertEqual(cli("--require-timer-state").returncode, 0)
            self.assertNotEqual(cli("--require-restore").returncode, 0)
            put("lapic-restore-serial", RestoreTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-restore").returncode, 0)
            put("lapic-restore-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-restore").returncode, 0)
            self.assertNotEqual(cli("--require-countdown").returncode, 0)
            put("lapic-countdown-serial", CountdownTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-countdown").returncode, 0)
            put("lapic-countdown-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-countdown").returncode, 0)
            self.assertNotEqual(cli("--require-calibration").returncode, 0)
            put("lapic-calibration-serial", CalibrationTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-calibration").returncode, 0)
            put("lapic-calibration-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-calibration").returncode, 0)
            self.assertNotEqual(cli("--require-prediction").returncode, 0)
            put("lapic-prediction-serial", PredictionTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-prediction").returncode, 0)
            put("lapic-prediction-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-prediction").returncode, 0)
            self.assertNotEqual(cli("--require-expiry").returncode, 0)
            put("lapic-expiry-serial", ExpiryTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-expiry").returncode, 0)
            put("lapic-expiry-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-expiry").returncode, 0)
            self.assertNotEqual(cli("--require-delivery-prep").returncode, 0)
            put("lapic-delivery-prep-serial", DeliveryPrepTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-delivery-prep").returncode, 0)
            put("lapic-delivery-prep-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-delivery-prep").returncode, 0)
            self.assertNotEqual(cli("--require-delivery").returncode, 0)
            put("lapic-delivery-serial", DeliveryTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-delivery").returncode, 0)
            put("lapic-delivery-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-delivery").returncode, 0)
            self.assertNotEqual(cli("--require-periodic").returncode, 0)
            put("lapic-periodic-serial", PeriodicTests.sample() + "[ OK ] ZyrOS is alive. CPU halted safely.\n")
            self.assertNotEqual(cli("--require-periodic").returncode, 0)
            put("lapic-periodic-debugcon", (d / "qemu-lapic-isr-debugcon.log").read_text())
            self.assertEqual(cli("--require-periodic").returncode, 0)
            put("irq-timer-debugcon", PeriodicTests.result)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", DeliveryTests.result)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", DeliveryPrepTests.result)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", ExpiryTests.result)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", PredictionTests.result)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", CalibrationTests.rate)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", CountdownTests.marker)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", RestoreTests.marker)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("irq-timer-debugcon", "[APIC-LIVE-TIMER-READ] unexpected")
            with self.assertRaises(ValueError):
                replay_directory(d)

            put("irq-timer-debugcon", "[APIC-LIVE-ISR-READ] unexpected")
            with self.assertRaises(ValueError):
                replay_directory(d)
            (d / "qemu-irq-timer-debugcon.log").unlink()
            put("lapic-version-serial", FULL_CYCLE)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("normal-serial", CPU + SERIAL)
            with self.assertRaises(ValueError):
                replay_directory(d)
            put("normal-serial", CPU + gate)
            put("ist-debugcon", "")
            with self.assertRaises(ValueError):
                replay_directory(d)


class LocalVersionTests(unittest.TestCase):
    profile = "qemu-lapic-version"

    @staticmethod
    def sample(raw=0x50014):
        read = f"[APIC-LIVE-VERSION-READ] offset=0x30 bytes=4 reads=1 writes=0 raw={raw:#018x}\n"
        result = (f"[APIC-LIVE-VERSION-RESULT] version={raw & 255} max_lvt={(raw >> 16) & 255} "
                  f"eoi_suppression={raw >> 24} status=passed\n")
        return FULL_CYCLE.replace("[APIC-LIVE-UNMAPPED]", read + "[APIC-LIVE-UNMAPPED]") + result

    def test_independent_decode_at_supported_boundaries(self):
        for raw in (0x10, 0x50014, 0x01ff0015):
            check_plan(self.sample(raw).replace("\n", "\r\n"), self.profile)

    def test_reserved_bits_and_unsupported_versions(self):
        for raw in (0, 0x0f, 0x16, 0xff, 0xffffffff, *(0x14 | 1 << n for n in (*range(8, 16), *range(25, 32)))):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                check_cycle(self.sample(raw), self.profile)

    def test_read_and_result_must_straddle_teardown(self):
        lines = self.sample().splitlines()
        for tag in ("VERSION-READ", "VERSION-RESULT"):
            row = next(line for line in lines if tag in line)
            missing = [s for s in lines if s != row]
            for mutated in (missing, lines + [row], [row] + missing):
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(mutated), self.profile)
        result = lines.pop()
        lines.insert(next(i for i, s in enumerate(lines) if "[APIC-RETAINED-ABORT]" in s), result)
        with self.assertRaises(ValueError):
            check_cycle("\n".join(lines), self.profile)

    def test_version_evidence_excluded_from_controls(self):
        for profile in (None, "qemu-buddy-capacity-committed-descriptors", "qemu-exception", "qemu-ist"):
            with self.assertRaises(ValueError):
                check_cycle(self.sample(), profile)
        with self.assertRaises(ValueError):
            check_cycle(FULL_CYCLE, self.profile)
        with self.assertRaises(ValueError):
            check_log(SERIAL + self.sample().splitlines()[-1], DONE)

    def test_rejects_mismatched_fields_and_bad_cleanup(self):
        for old, new in (("0x30 ", "0x20 "), ("bytes=4 ", "bytes=8 "), ("reads=1", "reads=2"),
                         ("writes=0 raw", "writes=1 raw"), ("version=20", "version=19"),
                         ("max_lvt=5", "max_lvt=6"), ("eoi_suppression=0", "eoi_suppression=1"),
                         ("root_zero=1", "root_zero=0"), ("frames_released=3", "frames_released=2"),
                         ("0x0000000000050014", "0x0000000100050014")):
            self.assertIn(old, self.sample())
            with self.subTest(field=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(old, new), self.profile)


class IoApicDiscoveryTests(unittest.TestCase):
    profile = "qemu-ioapic-discovery"

    @staticmethod
    def sample(raw_id=0, raw_version=0x170020, base=0):
        number = (raw_id >> 24) & 15
        maximum = (raw_version >> 16) & 255
        registry = f"[APIC-IOAPIC] index=0 id={number} page=0x00000000fec00000 gsi_base={base}\n"
        sample = (f"[APIC-LIVE-IOAPIC-READ] saved=62 id_raw={raw_id:#018x} version_raw={raw_version:#018x} "
                  "restored=62 selector_writes=3 data_reads=2 data_writes=0\n")
        result = (f"[APIC-LIVE-IOAPIC-RESULT] id={number} version={raw_version & 255} "
                  f"entries={maximum+1} gsi_first={base} gsi_last={base+maximum} status=passed\n")
        return registry + LocalVersionTests.sample().replace("[APIC-LIVE-UNMAPPED]", sample +
                                                            "[APIC-LIVE-UNMAPPED]") + result

    def test_versions_bit_15_and_last_inclusive(self):
        for raw, version, base in ((0, 0x170020, 0), (0x03000000, 0x170011, 10),
                                   (0x0f008000, 0x778020, 0xffffffff-119)):
            check_plan(self.sample(raw, version, base).replace("\n", "\r\n"), self.profile)

    def test_rejects_reserved_bits_unsupported_maxima_and_overflow(self):
        for raw, version, base in ((0x8000, 0x170011, 0), (0, 0x178011, 0), (1, 0x170020, 0),
                                   (0x10000000, 0x170020, 0), (0, 0x170021, 0), (0, 0x170120, 0),
                                   (0, 0x780020, 0), (0, 0x160011, 0), (0, 0x170011, 0xffffffff-22)):
            with self.subTest(raw=raw, version=version, base=base), self.assertRaises(ValueError):
                check_cycle(self.sample(raw, version, base), self.profile)

    def test_registry_selection_and_teardown(self):
        log = self.sample()
        for old, new in (("index=0 id=0", "index=0 id=1"), ("gsi_base=0", "gsi_base=1"),
                         ("index=0", "index=1"), ("fec00000 gsi", "fee00000 gsi"),
                         ("restored=62", "restored=0"), ("selector_writes=3", "selector_writes=2"),
                         ("data_reads=2", "data_reads=1"), ("data_writes=0", "data_writes=1"),
                         ("entries=24", "entries=23"), ("gsi_last=23", "gsi_last=24"),
                         ("version=32", "version=17"), ("root_zero=1", "root_zero=0"),
                         ("target_aliases=0", "target_aliases=1")):
            self.assertIn(old, log)
            with self.subTest(field=old), self.assertRaises(ValueError):
                check_cycle(log.replace(old, new), self.profile)
        for invalid in (log.replace("=62 ", "=256 "), log.splitlines()[0] + "\n" + log):
            with self.assertRaises(ValueError):
                check_cycle(invalid, self.profile)

    def test_isolation_and_order(self):
        with self.assertRaises(ValueError):
            check_cycle(LocalVersionTests.sample(), self.profile)
        for profile in (None, "qemu-lapic-version", "qemu-buddy-capacity-committed-descriptors"):
            with self.assertRaises(ValueError):
                check_cycle(self.sample(), profile)
        for tag in ("-IOAPIC-READ]", "-IOAPIC-RESULT]"):
            rows = self.sample().splitlines()
            marker = next(line for line in rows if tag in line)
            rows.remove(marker)
            for altered in (rows, [marker] + rows, rows + [marker, marker]):
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(altered), self.profile)


class IoApicMaskTests(unittest.TestCase):
    profile = "qemu-ioapic-mask"

    @staticmethod
    def sample(version=0x170020, base=0):
        # Include status and reserved bits, routed fields and unmasked examples.
        discovery = IoApicDiscoveryTests.sample(raw_version=version, base=base)
        lines = []
        for i in range(24):
            before = 0xfffe5000 | (i << 8) | i
            write = (before & 0xafff) | 0x10000
            lines.append(f"[APIC-LIVE-RTE] index={i} selector={16+2*i} "
                         f"before={before:#018x} write={write:#018x} after={write | 0x1000:#018x}\n")
        lines.append("[APIC-LIVE-RTE-RESTORED] selector=62\n")
        return discovery.replace("[APIC-LIVE-UNMAPPED]", "".join(lines) + "[APIC-LIVE-UNMAPPED]") + (
            "[APIC-LIVE-MASK-RESULT] verified=24 status=passed\n")

    def test_mask_with_status_changes_and_crlf(self):
        for version in (0x170011, 0x170020):
            check_plan(self.sample(version).replace("\n", "\r\n"), self.profile)

    def test_no_echo_of_nonwritable_bits_or_drift(self):
        log = self.sample()
        for name, word in (("write", 0x10000), ("after", 0x11000)):
            old = f"{name}={word:#018x}"
            self.assertIn(old, log)
            for bit in range(32):
                if name == "after" and not 0x1afff & (1 << bit):
                    continue
                new = f"{name}={word ^ (1 << bit):#018x}"
                with self.subTest(field=name, bit=bit), self.assertRaises(ValueError):
                    check_cycle(log.replace(old, new, 1), self.profile)

    def test_missing_duplicate_reordered_and_high_half(self):
        lines = self.sample().splitlines()
        start = next(i for i, line in enumerate(lines) if line.startswith("[APIC-LIVE-RTE]"))
        for i in range(start, start + 24):
            for change in ([], [lines[i]] * 2, [lines[i].replace(f"selector={16+2*(i-start)}",
                                                               f"selector={17+2*(i-start)}")]):
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(lines[:i] + change + lines[i+1:]), self.profile)
            swapped = lines.copy()
            swapped[i], swapped[i+1] = swapped[i+1], swapped[i]
            with self.assertRaises(ValueError):
                check_cycle("\n".join(swapped), self.profile)

    def test_restore_topology_and_completion_are_mandatory(self):
        log = self.sample()
        result = log.splitlines(keepends=True)[-1]
        for invalid in (self.sample(base=1), self.sample(0x160020), self.sample(0x180020),
                        log.replace("selector=62\n", "selector=63\n"),
                        log.replace("verified=24", "verified=23"), log + result,
                        log.replace(result, "").replace("[APIC-LIVE-UNMAPPED]", result + "[APIC-LIVE-UNMAPPED]"),
                        log.replace("frames_released=3", "frames_released=2"), IoApicDiscoveryTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(invalid, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(log, IoApicDiscoveryTests.profile)


class IsrTests(unittest.TestCase):
    profile = "qemu-lapic-isr"

    @staticmethod
    def sample(active=0):
        reads = "".join(f"[APIC-LIVE-ISR-READ] offset={0x100+16*i:#018x} bytes=4 reads=1 writes=0 "
                        f"raw={(active >> (32*i)) & 0xffffffff:#018x}\n" for i in range(8))
        result = "[APIC-LIVE-ISR-RESULT] banks=8 active=0 hardware_eoi=0 status=passed\n"
        return LocalVersionTests.sample().replace("[APIC-LIVE-UNMAPPED]", reads + "[APIC-LIVE-UNMAPPED]") + result

    def test_only_idle_is_accepted(self):
        check_plan(self.sample().replace("\n", "\r\n"), self.profile)
        for vector in range(256):
            with self.subTest(vector=vector), self.assertRaises(ValueError):
                check_cycle(self.sample(1 << vector), self.profile)

    def test_read_order_and_release(self):
        lines = self.sample().splitlines()
        for i, line in enumerate(lines):
            if "ISR-" not in line:
                continue
            rest = lines[:i] + lines[i+1:]
            for bad in (rest, lines + [line], rest[:i-1] + [line] + rest[i-1:]):
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(bad), self.profile)
        with self.assertRaises(ValueError):
            check_cycle(self.sample().replace("frames_released=3", "frames_released=2"), self.profile)

    def test_no_device_writes_or_cross_profile_evidence(self):
        for old, new in (("bytes=4", "bytes=8"), ("reads=1", "reads=2"), ("writes=0", "writes=1"),
                         ("hardware_eoi=0", "hardware_eoi=1"), ("banks=8", "banks=7"),
                         ("active=0", "active=1"), ("00000170", "00000160")):
            first, tail = self.sample().split("[APIC-LIVE-ISR-READ]", 1)
            self.assertIn(old, tail)
            with self.subTest(field=old), self.assertRaises(ValueError):
                check_cycle(first + "[APIC-LIVE-ISR-READ]" + tail.replace(old, new, 1), self.profile)
        with self.assertRaises(ValueError):
            check_cycle(self.sample(), LocalVersionTests.profile)
        with self.assertRaises(ValueError):
            check_cycle(LocalVersionTests.sample(), self.profile)


class TimerStateTests(unittest.TestCase):
    profile = "qemu-lapic-isr"

    @staticmethod
    def sample(lvt=0x10000, initial=0, current=0, divider=0, divisor=2, pending=0):
        offsets = (0x320, 0x380, 0x390, 0x3e0, *range(0x200, 0x280, 16))
        words = (lvt, initial, current, divider, *((pending >> (i*32)) & 0xffffffff for i in range(8)))
        reads = "".join(f"[APIC-LIVE-TIMER-READ] offset={offset:#018x} bytes=4 reads=1 writes=0 "
                        f"raw={value:#018x}\n" for offset, value in zip(offsets, words))
        result = (f"[APIC-LIVE-TIMER-RESULT] masked=1 initial=0 current=0 divisor={divisor} "
                  "pending=0 hardware_eoi=0 status=passed\n")
        return IsrTests.sample().replace("[APIC-LIVE-UNMAPPED]", reads + "[APIC-LIVE-UNMAPPED]") + result

    def test_supported_divisors_and_bad_fields(self):
        for code, divisor in ((0, 2), (1, 4), (2, 8), (3, 16), (8, 32), (9, 64), (10, 128), (11, 1)):
            check_plan(self.sample(divider=code, divisor=divisor).replace("\n", "\r\n"), self.profile)
        for args in (dict(lvt=0), dict(lvt=0x30000), dict(lvt=0x10040), dict(initial=1),
                     dict(current=2), dict(divider=4), dict(divider=0x80000000), dict(divisor=1)):
            with self.subTest(args=args), self.assertRaises(ValueError):
                check_cycle(self.sample(**args), self.profile)

    def test_each_pending_bit_rejected(self):
        for vector in range(256):
            with self.subTest(vector=vector), self.assertRaises(ValueError):
                check_cycle(self.sample(pending=1 << vector), self.profile)

    def test_read_order_width_and_release(self):
        lines = self.sample().splitlines()
        for i, line in enumerate(lines):
            if "APIC-LIVE-TIMER-" not in line:
                continue
            rest = lines[:i] + lines[i+1:]
            for bad in (rest, lines + [line], rest[:i-1] + [line] + rest[i-1:]):
                with self.assertRaises(ValueError):
                    check_cycle("\n".join(bad), self.profile)
        for old, new in (("bytes=4", "bytes=8"), ("reads=1", "reads=0"), ("writes=0", "writes=1"),
                         ("pending=0", "pending=1"), ("hardware_eoi=0", "hardware_eoi=1"),
                         ("frames_released=3", "frames_released=2"), ("00000270", "00000260")):
            head, tail = self.sample().split("[APIC-LIVE-TIMER-READ]", 1)
            self.assertIn(old, tail)
            with self.subTest(field=old), self.assertRaises(ValueError):
                check_cycle(head + "[APIC-LIVE-TIMER-READ]" + tail.replace(old, new), self.profile)
        with self.assertRaises(ValueError):
            check_cycle(self.sample(), LocalVersionTests.profile)


class RestoreTests(unittest.TestCase):
    profile = "qemu-lapic-restore"
    marker = "[APIC-LIVE-RESTORE] lvtt=0x10040 restored=0x10000 writes=2 readbacks=21 armed=0 hardware_eoi=0"

    @classmethod
    def sample(cls):
        return TimerStateTests.sample().replace("[APIC-LIVE-UNMAPPED]", cls.marker + "\n[APIC-LIVE-UNMAPPED]")

    def test_restore_requires_distinct_profile_and_baseline(self):
        check_plan(self.sample().replace("\n", "\r\n"), self.profile)
        with self.assertRaises(ValueError):
            check_cycle(self.sample(), TimerStateTests.profile)
        for sample in (TimerStateTests.sample(), IsrTests.sample() + self.marker + "\n",
                       self.sample() + self.marker, self.marker + "\n" + TimerStateTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(sample, self.profile)

    def test_restore_rejects_drift_and_premature_release(self):
        for old, new in (("0x10040", "0x40"), ("0x10000 ", "0x10040 "), ("writes=2", "writes=1"),
                         ("readbacks=21", "readbacks=20"), ("armed=0", "armed=1"),
                         ("hardware_eoi=0", "hardware_eoi=1")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(self.marker, self.marker.replace(old, new)), self.profile)
        with self.assertRaises(ValueError):
            check_cycle(TimerStateTests.sample() + self.marker + "\n", self.profile)


class CountdownTests(unittest.TestCase):
    profile = "qemu-lapic-countdown"
    marker = ("[APIC-LIVE-COUNTDOWN] masked=1 initial=2147483647 first=101 last=99 "
              "samples=2 writes=2 stopped=1 restored=1 hardware_eoi=0")

    @classmethod
    def sample(cls):
        return RestoreTests.sample().replace(RestoreTests.marker, cls.marker)

    def test_countdown_at_both_observation_limits(self):
        for n in (2, 64):
            data = self.sample().replace("samples=2", f"samples={n}")
            check_plan(data.replace("\n", "\r\n"), self.profile)

    def test_reject_bad_progress_or_partial_cleanup(self):
        for old, new in (("masked=1", "masked=0"), ("first=101", "first=2147483648"),
                         ("initial=2147483647", "initial=0"), ("last=99", "last=101"),
                         ("last=99", "last=102"), ("last=99", "last=0"),
                         ("samples=2", "samples=1"), ("samples=2", "samples=65"),
                         ("stopped=1", "stopped=0"), ("writes=2", "writes=3"),
                         ("restored=1", "restored=0"), ("hardware_eoi=0", "hardware_eoi=1")):
            with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(self.marker, self.marker.replace(old, new)), self.profile)

    def test_require_unique_marker_before_unmap_in_its_own_profile(self):
        for profile in (RestoreTests.profile, TimerStateTests.profile, LocalVersionTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(self.sample(), profile)
        for sample in (RestoreTests.sample(), TimerStateTests.sample(), self.sample() + self.marker,
                       TimerStateTests.sample() + self.marker + "\n", self.marker + "\n" + IsrTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(sample, self.profile)


class CalibrationTests(unittest.TestCase):
    profile = "qemu-lapic-calibration"
    table = ("[ACPI-FADT] available=1 physical=0x000000000ffe2106 revision=3 length=244 "
             "pm_timer_width=24 pm_timer_available=1 hw_reduced=0 checksum=valid\n")
    rate = ("[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 reference_hz=3579545 "
            "min_hz=999773540 max_hz=1000192970 writes=2 stopped=1 restored=1 hardware_eoi=0")

    @classmethod
    def sample(cls, width=24, shift=0):
        rows = []
        for i in range(3):
            start = (14322 * i - shift) % (1 << width)
            end = (start + 2) % (1 << width)
            rows.append(f"[APIC-LIVE-CAL-SAMPLE] index={i} before={start} count={10000000-4001000*i} "
                        f"after={end} polls={i}")
        table = cls.table.replace("width=24", f"width={width}")
        return table + RestoreTests.sample().replace(RestoreTests.marker, "\n".join(rows + [cls.rate]))

    def test_bounds_round_outward_across_pm_wrap(self):
        for width in (24, 32):
            for shift in (0, 1, 14000, 14323, 28645):
                check_plan(self.sample(width, shift).replace("\n", "\r\n"), self.profile)

    def test_reject_partial_unsafe_or_inconsistent_evidence(self):
        for old, new in (("checksum=valid", "checksum=bad"), ("index=2", "index=1"),
                         ("before=14322", "before=14321"), ("after=2 ", "after=16777216 "),
                         ("count=5999000", "count=6009000"), ("polls=2", "polls=524289"),
                         ("polls=0", "polls=1"), ("min_hz=999773540", "min_hz=999773541"),
                         ("max_hz=1000192970", "max_hz=1000192969"), ("stopped=1", "stopped=0"),
                         ("masked=1", "masked=0"), ("restored=1", "restored=0"),
                         ("writes=2", "writes=3"), ("hardware_eoi=0", "hardware_eoi=1")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(old, new), self.profile)

    def test_require_order_and_isolation(self):
        good = self.sample()
        for data in (good + self.rate, self.table + good, good.replace(self.rate, "") + self.rate,
                     CountdownTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (RestoreTests.profile, CountdownTests.profile, TimerStateTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)


class PredictionTests(unittest.TestCase):
    profile = "qemu-lapic-prediction"
    result = ("[APIC-LIVE-PRED-RESULT] masked=1 initial=2147483647 reference_hz=3579545 "
              "observed=4001000 pred_min=3999322 pred_max=4002679 phase_writes=2 "
              "total_writes=4 stopped=1 restored=1 hardware_eoi=0")

    @classmethod
    def sample(cls, width=24, shift=0):
        rows = []
        for i in range(2):
            start = (28646 + 14322 * i - shift) % (1 << width)
            end = (start + 2) % (1 << width)
            rows.append(f"[APIC-LIVE-PRED-SAMPLE] index={i} before={start} "
                        f"count={10000000-4001000*i} after={end} polls={i}")
        return CalibrationTests.sample(width, shift).replace(
            CalibrationTests.rate, "\n".join([CalibrationTests.rate, *rows, cls.result]))

    def test_holdout_prediction_across_pm_wrap(self):
        for width in (24, 32):
            for shift in (0, 1, 14000, 28645, 42969):
                check_plan(self.sample(width, shift).replace("\n", "\r\n"), self.profile)

    def test_reject_partial_unsafe_or_outside_prediction(self):
        for old, new in (("index=1", "index=0"), ("before=42968", "before=42967"),
                         ("count=5999000", "count=4999000"), ("polls=1", "polls=524289"),
                         ("polls=0", "polls=1"), ("observed=4001000", "observed=4001001"),
                         ("pred_min=3999322", "pred_min=3999323"),
                         ("pred_max=4002679", "pred_max=4002678"),
                         ("phase_writes=2", "phase_writes=1"),
                         ("total_writes=4", "total_writes=2"), ("stopped=1", "stopped=0"),
                         ("masked=1", "masked=0"), ("restored=1", "restored=0"),
                         ("hardware_eoi=0", "hardware_eoi=1")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(old, new), self.profile)

    def test_require_order_and_isolation(self):
        good = self.sample()
        for data in (good + self.result, good.replace(self.result, "") + self.result,
                     CalibrationTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (CalibrationTests.profile, CountdownTests.profile, TimerStateTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)


class ExpiryTests(unittest.TestCase):
    profile = "qemu-lapic-expiry"
    result = ("[APIC-LIVE-EXPIRY-RESULT] masked=1 vector=64 initial=999900 "
              "reference_hz=3579545 elapsed_min_pm=3577 elapsed_max_pm=3587 "
              "pred_min_pm=3578 pred_max_pm=3580 polls=3 count_writes=4 "
              "lvtt_writes=2 stopped=1 restored=1 irr_pending=0 isr_active=0 "
              "hardware_eoi=0")

    @classmethod
    def sample(cls, width=24, shift=0):
        at = lambda value: (value - shift) % (1 << width)
        rows = [
            f"[APIC-LIVE-EXPIRY-LOAD] lvtt=0x10040 initial=999900 before={at(28648)} "
            f"after={at(28650)} pred_min_pm=3578 pred_max_pm=3580",
            f"[APIC-LIVE-EXPIRY-SAMPLE] index=0 before={at(32228)} count=100 "
            f"after={at(32230)} polls=2",
            f"[APIC-LIVE-EXPIRY-SAMPLE] index=1 before={at(32232)} count=0 "
            f"after={at(32234)} polls=3",
            f"[APIC-LIVE-EXPIRY-SAMPLE] index=2 before={at(35814)} count=0 "
            f"after={at(35816)} polls=1",
        ]
        return CalibrationTests.sample(width, shift).replace(
            CalibrationTests.rate, "\n".join([CalibrationTests.rate, *rows, cls.result]))

    def test_masked_expiry_across_pm_wrap(self):
        for width in (24, 32):
            for shift in (0, 1, 28646, 32234, 35816):
                check_plan(self.sample(width, shift).replace("\n", "\r\n"), self.profile)

    def test_reject_partial_unsafe_or_outside_expiry(self):
        for old, new in (("index=1", "index=0"), ("lvtt=0x10040", "lvtt=0x00040"),
                         ("initial=999900 before", "initial=999901 before"),
                         ("count=100", "count=0"), ("index=1 before=32232 count=0",
                         "index=1 before=32232 count=1"),
                         ("index=2 before=35814 count=0", "index=2 before=35814 count=1"),
                         ("polls=3 count_writes", "polls=524289 count_writes"),
                         ("elapsed_min_pm=3577", "elapsed_min_pm=3578"),
                         ("elapsed_max_pm=3587", "elapsed_max_pm=3588"),
                         ("pred_min_pm=3578 pred_max_pm=3580 polls", "pred_min_pm=3579 pred_max_pm=3580 polls"),
                         ("count_writes=4", "count_writes=3"), ("lvtt_writes=2", "lvtt_writes=1"),
                         ("stopped=1", "stopped=0"), ("masked=1", "masked=0"),
                         ("vector=64", "vector=0"), ("restored=1", "restored=0"),
                         ("irr_pending=0", "irr_pending=1"), ("isr_active=0", "isr_active=1"),
                         ("hardware_eoi=0", "hardware_eoi=1")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(old, new), self.profile)

    def test_require_order_and_isolation(self):
        good = self.sample()
        for data in (good + self.result, good.replace(self.result, "") + self.result,
                     CalibrationTests.sample(), PredictionTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (CalibrationTests.profile, PredictionTests.profile,
                      CountdownTests.profile, TimerStateTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)


class DeliveryPrepTests(unittest.TestCase):
    profile = "qemu-lapic-delivery-prep"
    base = ("[APIC-LIVE-PREP-BASE] svr=0x00000000000001ff tpr=0x0000000000000000 "
            "lvt_thermal=0x0000000000010000 lvt_perf=0x0000000000010000 "
            "lvt_lint0=0x0000000000010000 lvt_lint1=0x0000000000010000 "
            "lvt_error=0x0000000000010000 lvtt=65536 unmasked_lvt=0 "
            "irr_idle=1 isr_idle=1")
    result = ("[APIC-LIVE-PREP-RESULT] masked=1 vector=64 gates_installed=2 "
              "gates_restored=1 audit_equal=1 svr_writes=0 unmasked=0 sti=0 "
              "hardware_eoi=0")

    @classmethod
    def sample(cls, width=24, shift=0):
        return CalibrationTests.sample(width, shift).replace(
            CalibrationTests.rate, "\n".join([CalibrationTests.rate, cls.base, cls.result]))

    def test_delivery_prep_across_pm_wrap(self):
        for width in (24, 32):
            for shift in (0, 1, 28646):
                check_plan(self.sample(width, shift).replace("\n", "\r\n"), self.profile)

    def test_recorded_unmasked_lvt_is_recomputed(self):
        good = self.sample().replace(
            "lvt_lint0=0x0000000000010000", "lvt_lint0=0x0000000000000040").replace(
            "unmasked_lvt=0", "unmasked_lvt=1")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("unmasked_lvt=1", "unmasked_lvt=0"), self.profile)

    def test_reject_partial_unsafe_or_inconsistent_evidence(self):
        for old, new in (("svr=0x00000000000001ff", "svr=0x00000000000005ff"),
                         ("tpr=0x0000000000000000", "tpr=0x0000000000000100"),
                         ("lvt_error=0x0000000000010000", "lvt_error=0x0000000000020000"),
                         ("lvt_lint1=0x0000000000010000", "lvt_lint1=0x0000000000210000"),
                         ("lvt_thermal=0x0000000000010000", "lvt_thermal=0x000000000000000f"),
                         ("lvtt=65536", "lvtt=64"), ("irr_idle=1", "irr_idle=0"),
                         ("isr_idle=1", "isr_idle=0"), ("masked=1", "masked=0"),
                         ("vector=64", "vector=0"), ("gates_installed=2", "gates_installed=1"),
                         ("gates_restored=1", "gates_restored=0"),
                         ("audit_equal=1", "audit_equal=0"), ("svr_writes=0", "svr_writes=1"),
                         ("unmasked=0", "unmasked=1"), ("sti=0", "sti=1"),
                         ("hardware_eoi=0", "hardware_eoi=1")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(old, new), self.profile)

    def test_require_order_and_isolation(self):
        good = self.sample()
        for data in (good + self.result, good.replace(self.result, "") + self.result,
                     CalibrationTests.sample(), ExpiryTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (CalibrationTests.profile, PredictionTests.profile,
                      ExpiryTests.profile, CountdownTests.profile, TimerStateTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)


class DeliveryTests(unittest.TestCase):
    profile = "qemu-lapic-delivery"
    base = ("[APIC-LIVE-DELIVERY-BASE] svr=0x00000000000001ff tpr=0x0000000000000000 "
            "lvt_thermal=0x0000000000010000 lvt_perf=0x0000000000010000 "
            "lvt_lint0=0x0000000000010000 lvt_lint1=0x0000000000010000 "
            "lvt_error=0x0000000000010000 lvtt=65536 unmasked_lvt=0 "
            "irr_idle=1 isr_idle=1")
    result = ("[APIC-LIVE-DELIVERY-RESULT] masked=0 vector=64 ticks=1 hardware_eoi=1 "
              "spurious=0 isr_evidence=1 irr_pending=0 isr_active=0 if=0 "
              "gates_restored=1 initial=999900 elapsed_min_pm=3575 "
              "elapsed_max_pm=3580 pred_min_pm=3578 pred_max_pm=3580 polls=3577 "
              "masked_lvt=0 svr_writes=0 count_writes=4 lvtt_writes=3 "
              "stopped=1 restored=1")

    @classmethod
    def sample(cls, width=24, shift=0):
        at = lambda value: (value - shift) % (1 << width)
        load = (f"[APIC-LIVE-DELIVERY-LOAD] lvtt=64 initial=999900 "
                f"before={at(28648)} after={at(28650)} "
                f"pred_min_pm=3578 pred_max_pm=3580")
        return CalibrationTests.sample(width, shift).replace(
            CalibrationTests.rate,
            "\n".join([CalibrationTests.rate, cls.base, load, cls.result]))

    def test_live_delivery_across_pm_wrap(self):
        for width in (24, 32):
            for shift in (0, 1, 28646, 32234):
                check_plan(self.sample(width, shift).replace("\n", "\r\n"), self.profile)

    def test_svr_disabled_and_unmasked_lvt_recomputed(self):
        good = self.sample().replace(
            "svr=0x00000000000001ff", "svr=0x00000000000000ff").replace(
            "svr_writes=0", "svr_writes=2").replace(
            "lvt_lint0=0x0000000000010000", "lvt_lint0=0x0000000000000040").replace(
            "unmasked_lvt=0", "unmasked_lvt=1").replace(
            "masked_lvt=0", "masked_lvt=1")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("svr_writes=2", "svr_writes=0"), self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("masked_lvt=1", "masked_lvt=0"), self.profile)

    def test_entry_latency_allowance_bounded(self):
        # elapsed_min may exceed pred_max by the 716-tick entry
        # latency allowance, but not beyond it.
        good = self.sample().replace(
            "elapsed_min_pm=3575 elapsed_max_pm=3580",
            "elapsed_min_pm=4296 elapsed_max_pm=4400")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("elapsed_min_pm=4296",
                                     "elapsed_min_pm=4297"), self.profile)

    def test_reject_partial_unsafe_or_inconsistent_evidence(self):
        for old, new in (("ticks=1", "ticks=0"), ("ticks=1", "ticks=2"),
                         ("hardware_eoi=1", "hardware_eoi=0"),
                         ("spurious=0", "spurious=1"),
                         ("isr_evidence=1", "isr_evidence=0"),
                         ("irr_pending=0", "irr_pending=1"),
                         ("isr_active=0", "isr_active=1"), ("if=0", "if=1"),
                         ("gates_restored=1", "gates_restored=0"),
                         ("tpr=0x0000000000000000", "tpr=0x0000000000000040"),
                         ("svr=0x00000000000001ff", "svr=0x00000000000001fe"),
                         ("lvtt=64", "lvtt=65536"),
                         ("initial=999900 before", "initial=999901 before"),
                         ("elapsed_max_pm=3580", "elapsed_max_pm=3577"),
                         ("elapsed_min_pm=3575", "elapsed_min_pm=3581"),
                         ("polls=3577", "polls=524289"),
                         ("count_writes=4", "count_writes=3"),
                         ("lvtt_writes=3", "lvtt_writes=2"),
                         ("stopped=1", "stopped=0"), ("restored=1", "restored=0")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(old, new), self.profile)

    def test_require_order_and_isolation(self):
        good = self.sample()
        for data in (good + self.result, good.replace(self.result, "") + self.result,
                     CalibrationTests.sample(), DeliveryPrepTests.sample(),
                     ExpiryTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (CalibrationTests.profile, PredictionTests.profile,
                      ExpiryTests.profile, DeliveryPrepTests.profile,
                      CountdownTests.profile, TimerStateTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)


class PeriodicTests(unittest.TestCase):
    profile = "qemu-lapic-periodic"
    base = ("[APIC-PERIODIC-BASE] svr=0x00000000000001ff tpr=0x0000000000000000 "
            "lvt_thermal=0x0000000000010000 lvt_perf=0x0000000000010000 "
            "lvt_lint0=0x0000000000010000 lvt_lint1=0x0000000000010000 "
            "lvt_error=0x0000000000010000 lvtt=65536 unmasked_lvt=0 "
            "irr_idle=1 isr_idle=1")
    result = ("[APIC-PERIODIC-RESULT] masked=0 periodic=1 vector=64 ticks=16 "
              "hardware_eoi=16 spurious=0 isr_evidence=16 need_resched=1 "
              "irr_pending=0 isr_active=0 if=0 gates_restored=1 initial=999900 "
              "elapsed_min_pm=57260 elapsed_max_pm=57270 pred_min_pm=3578 "
              "pred_max_pm=3580 interval_min_pm=3570 interval_max_pm=3590 "
              "coalesced=0 max_jump=1 polls=57000 masked_lvt=0 svr_writes=0 "
              "count_writes=5 lvtt_writes=3 stopped=1 restored=1")

    @classmethod
    def sample(cls, width=24, shift=0):
        at = lambda value: (value - shift) % (1 << width)
        load = (f"[APIC-PERIODIC-LOAD] lvtt=131136 staged_lvtt=196672 "
                f"initial=999900 before={at(28648)} after={at(28650)} "
                f"pred_min_pm=3578 pred_max_pm=3580")
        return CalibrationTests.sample(width, shift).replace(
            CalibrationTests.rate,
            "\n".join([CalibrationTests.rate, cls.base, load, cls.result]))

    def test_periodic_ticks_across_pm_wrap(self):
        for width in (24, 32):
            for shift in (0, 1, 28646, 32234):
                check_plan(self.sample(width, shift).replace("\n", "\r\n"), self.profile)

    def test_svr_disabled_and_unmasked_lvt_recomputed(self):
        good = self.sample().replace(
            "svr=0x00000000000001ff", "svr=0x00000000000000ff").replace(
            "svr_writes=0", "svr_writes=2").replace(
            "lvt_lint0=0x0000000000010000", "lvt_lint0=0x0000000000000040").replace(
            "unmasked_lvt=0", "unmasked_lvt=1").replace(
            "masked_lvt=0", "masked_lvt=1")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("svr_writes=2", "svr_writes=0"), self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("masked_lvt=1", "masked_lvt=0"), self.profile)

    def test_cumulative_bounds_at_bound_passes_one_past_rejects(self):
        # Early bound: elapsed_max >= 16 * pred_min = 57248.
        good = self.sample().replace(
            "elapsed_min_pm=57260 elapsed_max_pm=57270",
            "elapsed_min_pm=57240 elapsed_max_pm=57248")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("elapsed_max_pm=57248",
                                     "elapsed_max_pm=57247"), self.profile)
        # Late bound: elapsed_min <= 16 * pred_max + 716 = 57996,
        # one entry-latency allowance for the whole run.
        good = self.sample().replace(
            "elapsed_min_pm=57260 elapsed_max_pm=57270",
            "elapsed_min_pm=57996 elapsed_max_pm=58000")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("elapsed_min_pm=57996",
                                     "elapsed_min_pm=57997"), self.profile)
        # Load bracket bound: pred_min // 10 = 357 PM ticks.
        good = self.sample().replace("after=28650", "after=29005")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("after=29005", "after=29006"), self.profile)
        # Interval bound: at most two periods plus the allowance.
        good = self.sample().replace("interval_max_pm=3590",
                                     "interval_max_pm=7876")
        check_cycle(good, self.profile)
        with self.assertRaises(ValueError):
            check_cycle(good.replace("interval_max_pm=7876",
                                     "interval_max_pm=7877"), self.profile)

    def test_coalescing_counted_and_bounded(self):
        good = self.sample().replace("coalesced=0 max_jump=1",
                                     "coalesced=1 max_jump=2")
        check_cycle(good, self.profile)
        for old, new in (("coalesced=1 max_jump=2", "coalesced=1 max_jump=1"),
                         ("coalesced=1 max_jump=2", "coalesced=0 max_jump=2"),
                         ("coalesced=1 max_jump=2", "coalesced=1 max_jump=3"),
                         ("coalesced=1 max_jump=2", "coalesced=16 max_jump=2")):
            with self.subTest(new=new), self.assertRaises(ValueError):
                check_cycle(good.replace(old, new), self.profile)

    def test_reject_partial_unsafe_or_inconsistent_evidence(self):
        for old, new in (("ticks=16", "ticks=15"), ("ticks=16", "ticks=17"),
                         ("hardware_eoi=16", "hardware_eoi=15"),
                         ("spurious=0", "spurious=1"),
                         ("isr_evidence=16", "isr_evidence=15"),
                         ("need_resched=1", "need_resched=0"),
                         ("periodic=1", "periodic=0"),
                         ("irr_pending=0", "irr_pending=1"),
                         ("isr_active=0", "isr_active=1"), ("if=0", "if=1"),
                         ("gates_restored=1", "gates_restored=0"),
                         ("tpr=0x0000000000000000", "tpr=0x0000000000000040"),
                         ("svr=0x00000000000001ff", "svr=0x00000000000001fe"),
                         ("lvtt=131136", "lvtt=64"),
                         ("staged_lvtt=196672", "staged_lvtt=65536"),
                         ("initial=999900 before", "initial=999901 before"),
                         ("polls=57000", "polls=2097153"),
                         ("count_writes=5", "count_writes=4"),
                         ("lvtt_writes=3", "lvtt_writes=2"),
                         ("stopped=1", "stopped=0"), ("restored=1", "restored=0")):
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_cycle(self.sample().replace(old, new), self.profile)

    def test_require_order_and_isolation(self):
        good = self.sample()
        for data in (good + self.result, good.replace(self.result, "") + self.result,
                     CalibrationTests.sample(), DeliveryTests.sample(),
                     DeliveryPrepTests.sample(), ExpiryTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (CalibrationTests.profile, PredictionTests.profile,
                      ExpiryTests.profile, DeliveryPrepTests.profile,
                      DeliveryTests.profile, CountdownTests.profile,
                      TimerStateTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)


class SchedTests(unittest.TestCase):
    profile = "qemu-kernel-sched"
    records = (
        "[SCHED-BASE] svr=0x00000000000001ff tpr=0x0000000000000000 "
        "lvt_thermal=0x0000000000010000 lvt_perf=0x0000000000010000 "
        "lvt_lint0=0x0000000000018700 lvt_lint1=0x0000000000010400 "
        "lvt_error=0x0000000000010000 lvtt=65536 unmasked_lvt=0 "
        "irr_idle=1 isr_idle=1 workers=4 capacity=8 quantum=1 "
        "min_preemptions=4 work_units=6000000 tick_cap=512 "
        "stack_bytes=16384 buddy_free_before=24 buddy_alloc_before=0\n"
        "[SCHED-LOAD] lvtt=131136 staged_lvtt=196672 initial=999900 "
        "before=28648 after=28650 pred_min_pm=3578 pred_max_pm=3580\n"
        "[SCHED-RESULT] masked=0 periodic=1 vector=64 ticks=104 "
        "hardware_eoi=104 spurious=0 isr_evidence=104 need_resched=0 "
        "switches=112 preemptions=104 solo_ticks=0 stop_ticks=0 exits=4 "
        "boot_dispatches=4 first_runs=4 work_total=24000000 "
        "preempt_min=25 preempt_max=27 preempt1=26 preempt2=27 "
        "preempt3=26 preempt4=25 run_sum=108 results_sum=42973672960 "
        "capacity_rejected=1 misuse_rejected=1 heap_allocs=8 "
        "heap_frees=8 heap_live=0 buddy_free_after=24 max_watermark=504 "
        "min_headroom=15880 closure_latched=0 irr_pending=0 isr_active=0 "
        "if=0 gates_restored=1 initial=999900 elapsed_min_pm=372323 "
        "elapsed_max_pm=372613 pred_min_pm=3578 pred_max_pm=3580 "
        "masked_lvt=0 svr_writes=0 count_writes=4 lvtt_writes=3 "
        "stopped=1 restored=1"
    )

    @classmethod
    def sample(cls):
        return CalibrationTests.sample().replace(
            CalibrationTests.rate,
            CalibrationTests.rate + "\n" + cls.records)

    def test_sched_cycle_accepted(self):
        check_plan(self.sample().replace("\n", "\r\n"), self.profile)

    def test_require_exact_sched_evidence_and_isolation(self):
        good = self.sample()
        result = self.records.splitlines()[-1]
        for data in (good + result,
                     good.replace(result, ""),
                     CalibrationTests.sample(),
                     PeriodicTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (CalibrationTests.profile, PeriodicTests.profile,
                      DeliveryTests.profile, CountdownTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)


class SchedpolTests(unittest.TestCase):
    profile = "qemu-kernel-sched-policy"
    records = (
        "[SCHEDPOL-BASE] svr=0x00000000000001ff tpr=0x0000000000000000 "
        "lvt_thermal=0x0000000000010000 lvt_perf=0x0000000000010000 "
        "lvt_lint0=0x0000000000018700 lvt_lint1=0x0000000000010400 "
        "lvt_error=0x0000000000010000 lvtt=65536 unmasked_lvt=0 "
        "irr_idle=1 isr_idle=1 workers=4 capacity=8 quantum=4 "
        "min_preemptions=4 work_units=6000000 yields_per_worker=8 "
        "sleeps_per_worker=2 heap_blocks_per_worker=16 tick_cap=512 "
        "stack_bytes=16384 buddy_free_before=24 buddy_alloc_before=0\n"
        "[SCHEDPOL-LOAD] lvtt=131136 staged_lvtt=196672 initial=999900 "
        "before=28648 after=28650 pred_min_pm=3578 pred_max_pm=3580\n"
        "[SCHEDPOL-RESULT] masked=0 periodic=1 vector=64 ticks=153 "
        "hardware_eoi=153 spurious=0 isr_evidence=153 need_resched=0 "
        "switches=81 preemptions=28 deferred_preemptions=0 "
        "quantum_ticks=93 solo_ticks=0 idle_ticks=32 stop_ticks=0 "
        "yields=32 yield_to_boot=0 sleep_switches=8 sleep_to_boot=5 "
        "exits=4 boot_dispatches=3 idle_dispatches=6 idle_entries=32 "
        "first_runs=4 work_total=24000000 preempt_min=7 preempt_max=7 "
        "preempt1=7 preempt2=7 preempt3=7 preempt4=7 runs1=18 runs2=18 "
        "runs3=18 runs4=18 run_sum=72 yield_sum=32 sleep_sum=8 "
        "wake_sum=8 wake_sequence=11232434 sleep_min_slack=0 "
        "sleep_max_slack=0 queue_max_len=3 queue_final_len=0 "
        "lock_acquisitions=144 lock_releases=144 lock_max_depth=1 "
        "lock_final_depth=0 worker_heap_allocs=64 worker_heap_frees=64 "
        "results_sum=42973672960 capacity_rejected=1 misuse_rejected=1 "
        "heap_allocs=72 heap_frees=72 heap_live=0 buddy_free_after=24 "
        "max_watermark=776 min_headroom=15608 closure_latched=0 "
        "irr_pending=0 isr_active=0 if=0 gates_restored=1 "
        "initial=999900 elapsed_min_pm=546103 elapsed_max_pm=546282 "
        "pred_min_pm=3578 pred_max_pm=3580 masked_lvt=0 svr_writes=0 "
        "count_writes=4 lvtt_writes=3 stopped=1 restored=1"
    )

    @classmethod
    def sample(cls):
        return CalibrationTests.sample().replace(
            CalibrationTests.rate,
            CalibrationTests.rate + "\n" + cls.records)

    def test_schedpol_cycle_accepted(self):
        check_plan(self.sample().replace("\n", "\r\n"), self.profile)

    def test_require_exact_schedpol_evidence_and_isolation(self):
        good = self.sample()
        result = self.records.splitlines()[-1]
        for data in (good + result,
                     good.replace(result, ""),
                     CalibrationTests.sample(),
                     PeriodicTests.sample(),
                     SchedTests.sample()):
            with self.assertRaises(ValueError):
                check_cycle(data, self.profile)
        for other in (CalibrationTests.profile, PeriodicTests.profile,
                      SchedTests.profile, DeliveryTests.profile,
                      CountdownTests.profile):
            with self.assertRaises(ValueError):
                check_cycle(good, other)
