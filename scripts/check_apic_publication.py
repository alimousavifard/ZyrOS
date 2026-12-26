#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Check live q35 publication or replay the Gate A.2 boot diagnostics."""

import argparse
import json
from pathlib import Path
import re
import signal
import subprocess
import time


BASE = 0xfffffe0000000000
PAGES = (0xfee00000, 0xfec00000)
FLAGS = (1 << 63) | 3
ACCESSED = 1 << 5
DONE = "[DEBUG] ZYROS_APIC_LIVE_VERIFIED"
PREFIX = "build/qemu-apic-publication-"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_log(serial, debug):
    require(debug.splitlines().count(DONE) == 1, "missing or repeated debug completion")
    for bad in ("[FAIL]", "[PANIC]", "_FAILED", "[APIC-RETAINED-ABORT]",
                "[APIC-PARENT-CAS-PROBE]", "buddy_apic_offline_subtree_frames_cleared"):
        require(bad not in serial + debug, f"unexpected terminal evidence {bad}")
    rows = [s for s in serial.splitlines() if s.startswith((
        "[APIC-LIVE-", "[STACK-CHECKPOINT] phase=buddy_apic_published "))]
    require(len(rows) == 5 and serial.splitlines()[-1] == rows[-1], "unexpected terminal sequence")
    entry, index, _ = check_mapping(serial, rows, terminal=True)
    return entry, index


VERSION_PROFILE = "qemu-lapic-version"
ISR_PROFILE = "qemu-lapic-isr"
RESTORE_PROFILE = "qemu-lapic-restore"
CAL_PROFILE = "qemu-lapic-calibration"
PRED_PROFILE = "qemu-lapic-prediction"
EXPIRY_PROFILE = "qemu-lapic-expiry"
PREP_PROFILE = "qemu-lapic-delivery-prep"
DELIVERY_PROFILE = "qemu-lapic-delivery"
PERIODIC_PROFILE = "qemu-lapic-periodic"
HEAP_PROFILE = "qemu-kernel-heap"
THREADS_PROFILE = "qemu-kernel-threads"
SCHED_PROFILE = "qemu-kernel-sched"
SCHEDPOL_PROFILE = "qemu-kernel-sched-policy"
CR3S_PROFILE = "qemu-cr3-sustained"
CR3G_PROFILE = "qemu-cr3-scheduler"
UMODE_PROFILE = "qemu-user-mode"
UPROC_PROFILE = "qemu-user-process"
UPRE_PROFILE = "qemu-user-preempt"
USCHED_PROFILE = "qemu-unified-sched"
COUNTDOWN_PROFILE = "qemu-lapic-countdown"
DISCOVERY_PROFILE = "qemu-ioapic-discovery"
MASK_PROFILE = "qemu-ioapic-mask"
Q35_ENTRIES = 24


def check_mask(rows, saved):
    # After removing the discovery sample, row six begins the live pass.
    # Independently derive each legal low word, including already masked inputs.
    for index in range(Q35_ENTRIES):
        entry = re.fullmatch(
            rf"\[APIC-LIVE-RTE\] index={index} selector={0x10 + 2 * index} "
            r"before=0x00000000([0-9a-f]{8}) write=0x00000000([0-9a-f]{8}) "
            r"after=0x00000000([0-9a-f]{8})", rows.pop(6))
        require(entry, f"missing or out-of-order RTE {index}")
        before, write, after = (int(raw, 16) for raw in entry.groups())
        require(write == (before & 0xafff) | 0x10000 and after & 0x1afff == write,
                f"unsafe mask write or readback for RTE {index}")
    require(rows.pop(6) == f"[APIC-LIVE-RTE-RESTORED] selector={saved}",
            "missing IOAPIC selector restore after masking")
    require(rows.pop() == f"[APIC-LIVE-MASK-RESULT] verified={Q35_ENTRIES} status=passed",
            "incorrect or premature mask result")


def check_ioapic(serial, rows, masking):
    # Match the second published page against the sole MADT resource.
    resource = re.fullmatch(
        r"\[APIC-IOAPIC\] index=0 id=([0-9]{1,2}) page=0x00000000fec00000 gsi_base=([0-9]{1,10})",
        one_line(serial, "[APIC-IOAPIC]"))
    require(resource, "missing q35 IOAPIC registry entry")
    madt_id, first = map(int, resource.groups())
    sample = re.fullmatch(
        r"\[APIC-LIVE-IOAPIC-READ\] saved=([0-9]{1,3}) id_raw=0x00000000([0-9a-f]{8}) "
        r"version_raw=0x00000000([0-9a-f]{8}) restored=([0-9]{1,3}) "
        r"selector_writes=3 data_reads=2 data_writes=0", rows.pop(6))
    require(sample and sample[1] == sample[4] and int(sample[1]) <= 255,
            "missing IOAPIC sample or unrestored selector")
    raw_id, raw_version = int(sample[2], 16), int(sample[3], 16)
    version = raw_version & 0xff
    maximum = (raw_version >> 16) & 0xff
    require(version in (0x11, 0x20), "unsupported IOAPIC version")
    extra = 0x8000 if version == 0x20 else 0
    require(not raw_id & ~(0x0f000000 | extra) and raw_id >> 24 == madt_id,
            "invalid or mismatched IOAPIC ID")
    require(not raw_version & ~(0x00ff00ff | extra)
            and maximum <= 119 and (version != 0x11 or maximum == 23),
            "invalid IOAPIC version fields")
    last = first + maximum
    require(last <= 0xffffffff, "IOAPIC GSI overflow")
    if masking:
        require(first == 0 and maximum + 1 == Q35_ENTRIES, "unsupported q35 mask topology")
        check_mask(rows, int(sample[1]))
    require(rows.pop() == f"[APIC-LIVE-IOAPIC-RESULT] id={madt_id} version={version} "
            f"entries={maximum+1} gsi_first={first} gsi_last={last} status=passed",
            "incorrect or premature IOAPIC topology result")


def check_calibration(serial, records):
    """Recompute both current-count rate intervals from PM brackets."""
    tables = re.findall(
        r"^\[ACPI-FADT\] available=1 physical=0x[0-9a-f]{16} revision=[0-9]+ length=([0-9]+) "
        r"pm_timer_width=(24|32) pm_timer_available=1 hw_reduced=0 checksum=valid\r?$",
        serial, re.M)
    require(len(tables) == serial.count("[ACPI-FADT]") == 1 and
            serial.index("[ACPI-FADT]") < serial.index("[APIC-LIVE-") and
            116 <= int(tables[0][0]) <= 4096 and not 208 < int(tables[0][0]) < 220,
            "calibration requires a validated FADT")
    mask = (1 << int(tables[0][1])) - 1
    samples = []
    for i, row in enumerate(records[:3]):
        match = re.fullmatch(
            rf"\[APIC-LIVE-CAL-SAMPLE\] index={i} before=([0-9]{{1,10}}) count=([0-9]{{1,10}}) "
            r"after=([0-9]{1,10}) polls=([0-9]{1,6})", row)
        require(match, "missing or reordered LAPIC sample")
        before, count, after, polls = map(int, match.groups())
        require(0 < count <= 0x7fffffff and max(before, after) <= mask and
                (polls == 0 if i == 0 else 1 <= polls <= 131072), "invalid calibration sample")
        samples.append((before, count, after))
    low, high = 0, 1 << 64
    for (a, first, b), (c, last, d) in zip(samples, samples[1:]):
        gap, left, right = (c - b) & mask, (b - a) & mask, (d - c) & mask
        n = first - last
        require(14320 <= gap <= 357954 and 20 * max(left, right) <= gap and n >= 2,
                "invalid bracket or countdown")
        low = max(low, (n - 1) * 3579545 // (gap + left + right + 1))
        high = min(high, -(-((n + 1) * 3579545) // (gap - 1)))
    require(0 < low <= high and high * 100 <= low * 103, "inconsistent or imprecise clock")
    require(records[3] == "[APIC-LIVE-CAL-RATE] masked=1 initial=2147483647 reference_hz=3579545 "
            f"min_hz={low} max_hz={high} writes=2 stopped=1 restored=1 hardware_eoi=0",
            "incorrect LAPIC rate or cleanup evidence")
    return low, high, mask


def check_prediction(serial, records):
    """Recompute the holdout prediction from the calibration interval."""
    low, high, mask = check_calibration(serial, records[:4])
    samples = []
    for i, row in enumerate(records[4:6]):
        match = re.fullmatch(
            rf"\[APIC-LIVE-PRED-SAMPLE\] index={i} before=([0-9]{{1,10}}) count=([0-9]{{1,10}}) "
            r"after=([0-9]{1,10}) polls=([0-9]{1,6})", row)
        require(match, "missing or reordered LAPIC prediction sample")
        before, count, after, polls = map(int, match.groups())
        require(0 < count <= 0x7fffffff and max(before, after) <= mask and
                (polls == 0 if i == 0 else 1 <= polls <= 131072),
                "invalid prediction sample")
        samples.append((before, count, after))
    (a, first, b), (c, last, d) = samples
    gap, left, right = (c - b) & mask, (b - a) & mask, (d - c) & mask
    observed = first - last
    require(14320 <= gap <= 357954 and 20 * max(left, right) <= gap and observed >= 2,
            "invalid prediction bracket or countdown")
    pred_min = low * (gap - 1) // 3579545 - 1
    pred_max = -(-(high * (gap + left + right + 1)) // 3579545) + 1
    require(0 < pred_min <= observed <= pred_max and
            (pred_max - pred_min) * 100 <= pred_min * 15,
            "observed counts outside the predicted interval")
    require(records[6] == "[APIC-LIVE-PRED-RESULT] masked=1 initial=2147483647 "
            "reference_hz=3579545 "
            f"observed={observed} pred_min={pred_min} pred_max={pred_max} "
            "phase_writes=2 total_writes=4 stopped=1 restored=1 hardware_eoi=0",
            "incorrect LAPIC prediction or cleanup evidence")


def check_expiry(serial, records):
    """Recompute masked expiry timing from the calibration interval."""
    low, high, mask = check_calibration(serial, records[:4])
    initial = low * 3580 // 3579545
    require(100000 <= initial <= 10000000, "expiry load outside bounded range")
    pred_min = -(-(3579545 * initial) // high) - 1
    pred_max = 3579545 * initial // low + 1
    load = re.fullmatch(
        r"\[APIC-LIVE-EXPIRY-LOAD\] lvtt=0x10040 initial=([0-9]{1,10}) "
        r"before=([0-9]{1,10}) after=([0-9]{1,10}) "
        r"pred_min_pm=([0-9]{1,10}) pred_max_pm=([0-9]{1,10})", records[4])
    require(load, "missing or reordered LAPIC expiry load")
    load_initial, load_before, load_after, load_min, load_max = map(int, load.groups())
    require(load_initial == initial and (load_min, load_max) == (pred_min, pred_max)
            and max(load_before, load_after) <= mask,
            "incorrect expiry load or prediction")
    samples = []
    for i, row in enumerate(records[5:8]):
        match = re.fullmatch(
            rf"\[APIC-LIVE-EXPIRY-SAMPLE\] index={i} before=([0-9]{{1,10}}) "
            r"count=([0-9]{1,10}) after=([0-9]{1,10}) polls=([0-9]{1,6})", row)
        require(match, "missing or reordered LAPIC expiry sample")
        before, count, after, polls = map(int, match.groups())
        require(count <= initial and max(before, after) <= mask,
                "invalid expiry sample")
        samples.append((before, count, after, polls))
    (last_before, last_count, last_after, last_polls), \
        (zero_before, zero_count, zero_after, zero_polls), \
        (confirm_before, confirm_count, confirm_after, confirm_polls) = samples
    delta = lambda a, b: (b - a) & mask
    require(0 < last_count and zero_count == confirm_count == 0
            and 1 <= last_polls < zero_polls <= 131072
            and 1 <= confirm_polls <= 32768,
            "expiry was not observed and confirmed at zero")
    for before, after in ((load_before, load_after), (last_before, last_after),
                          (zero_before, zero_after), (confirm_before, confirm_after)):
        require(delta(before, after) * 20 <= pred_min, "expiry bracket too wide")
    elapsed_min = delta(load_after, last_before) - 1
    elapsed_max = delta(load_before, zero_after) + 1
    require(0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15
            and elapsed_max <= 357954 and elapsed_min < elapsed_max
            and (elapsed_max - elapsed_min) * 100 <= pred_min * 15
            and elapsed_min <= pred_max and elapsed_max >= pred_min
            and 3580 <= delta(zero_after, confirm_before) <= 357954,
            "masked expiry outside the predicted interval")
    require(records[8] == "[APIC-LIVE-EXPIRY-RESULT] masked=1 vector=64 "
            f"initial={initial} reference_hz=3579545 "
            f"elapsed_min_pm={elapsed_min} elapsed_max_pm={elapsed_max} "
            f"pred_min_pm={pred_min} pred_max_pm={pred_max} polls={zero_polls} "
            "count_writes=4 lvtt_writes=2 stopped=1 restored=1 "
            "irr_pending=0 isr_active=0 hardware_eoi=0",
            "incorrect LAPIC expiry or cleanup evidence")


def check_delivery_prep(serial, records):
    """Recompute the delivery-prep audit from the recorded registers."""
    check_calibration(serial, records[:4])
    base = re.fullmatch(
        r"\[APIC-LIVE-PREP-BASE\] svr=0x00000000([0-9a-f]{8}) tpr=0x00000000([0-9a-f]{8}) "
        r"lvt_thermal=0x00000000([0-9a-f]{8}) lvt_perf=0x00000000([0-9a-f]{8}) "
        r"lvt_lint0=0x00000000([0-9a-f]{8}) lvt_lint1=0x00000000([0-9a-f]{8}) "
        r"lvt_error=0x00000000([0-9a-f]{8}) lvtt=65536 unmasked_lvt=([0-9]) "
        r"irr_idle=1 isr_idle=1", records[4])
    require(base, "missing or reordered delivery-prep audit")
    svr, tpr, *lvt = (int(raw, 16) for raw in base.groups()[:7])
    unmasked = int(base[8])
    require(not svr & ~0x1bff and not tpr & ~0xff,
            "reserved SVR or TPR bits in delivery-prep audit")
    counted = 0
    for index, entry in enumerate(lvt):
        defined = 0x1f7ff if index in (2, 3) else 0x117ff
        require(not entry & ~defined, "reserved LVT bits in delivery-prep audit")
        if not entry & 0x10000:
            require(entry & 0xff >= 0x10,
                    "unmasked LVT with undeliverable vector in delivery-prep audit")
            counted += 1
    require(unmasked == counted, "incorrect unmasked LVT count in delivery-prep audit")
    require(records[5] == "[APIC-LIVE-PREP-RESULT] masked=1 vector=64 "
            "gates_installed=2 gates_restored=1 audit_equal=1 svr_writes=0 "
            "unmasked=0 sti=0 hardware_eoi=0",
            "incorrect delivery-prep gate or cleanup evidence")


def check_delivery(serial, records):
    """Recompute live delivery timing and exactly-once evidence."""
    low, high, mask = check_calibration(serial, records[:4])
    initial = low * 3580 // 3579545
    require(100000 <= initial <= 10000000, "delivery load outside bounded range")
    pred_min = -(-(3579545 * initial) // high) - 1
    pred_max = 3579545 * initial // low + 1
    base = re.fullmatch(
        r"\[APIC-LIVE-DELIVERY-BASE\] svr=0x00000000([0-9a-f]{8}) tpr=0x00000000([0-9a-f]{8}) "
        r"lvt_thermal=0x00000000([0-9a-f]{8}) lvt_perf=0x00000000([0-9a-f]{8}) "
        r"lvt_lint0=0x00000000([0-9a-f]{8}) lvt_lint1=0x00000000([0-9a-f]{8}) "
        r"lvt_error=0x00000000([0-9a-f]{8}) lvtt=65536 unmasked_lvt=([0-9]) "
        r"irr_idle=1 isr_idle=1", records[4])
    require(base, "missing or reordered delivery audit")
    svr, tpr, *lvt = (int(raw, 16) for raw in base.groups()[:7])
    unmasked = int(base[8])
    require(not svr & ~0x1bff and not tpr & ~0xff and tpr < 0x40,
            "reserved or delivery-blocking SVR/TPR in delivery audit")
    require(not svr & 0x100 or svr & 0xff == 0xff,
            "enabled SVR names a spurious vector without a gate")
    counted = 0
    for index, entry in enumerate(lvt):
        defined = 0x1f7ff if index in (2, 3) else 0x117ff
        require(not entry & ~defined, "reserved LVT bits in delivery audit")
        if not entry & 0x10000:
            require(entry & 0xff >= 0x10,
                    "unmasked LVT with undeliverable vector in delivery audit")
            counted += 1
    require(unmasked == counted, "incorrect unmasked LVT count in delivery audit")
    load = re.fullmatch(
        r"\[APIC-LIVE-DELIVERY-LOAD\] lvtt=64 initial=([0-9]{1,10}) "
        r"before=([0-9]{1,10}) after=([0-9]{1,10}) "
        r"pred_min_pm=([0-9]{1,10}) pred_max_pm=([0-9]{1,10})", records[5])
    require(load, "missing or reordered delivery load")
    load_initial, load_before, load_after, load_min, load_max = map(int, load.groups())
    require(load_initial == initial and (load_min, load_max) == (pred_min, pred_max)
            and max(load_before, load_after) <= mask
            and (load_after - load_before) & mask <= pred_min // 20,
            "incorrect delivery load or prediction")
    result = re.fullmatch(
        r"\[APIC-LIVE-DELIVERY-RESULT\] masked=0 vector=64 ticks=1 hardware_eoi=1 "
        r"spurious=0 isr_evidence=1 irr_pending=0 isr_active=0 if=0 gates_restored=1 "
        r"initial=([0-9]{1,10}) elapsed_min_pm=([0-9]{1,10}) elapsed_max_pm=([0-9]{1,10}) "
        r"pred_min_pm=([0-9]{1,10}) pred_max_pm=([0-9]{1,10}) polls=([0-9]{1,6}) "
        r"masked_lvt=([0-9]) svr_writes=([0-9]) count_writes=4 lvtt_writes=3 "
        r"stopped=1 restored=1", records[6])
    require(result, "missing or incorrect delivery result")
    r_initial, elapsed_min, elapsed_max, r_min, r_max, polls, masked_lvt, svr_writes = \
        map(int, result.groups())
    require(r_initial == initial and (r_min, r_max) == (pred_min, pred_max)
            and 0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15
            and elapsed_min <= elapsed_max
            and elapsed_max >= pred_min and elapsed_min <= pred_max + 716
            and elapsed_max <= pred_max + 3580 + 64
            and polls <= 131072
            and masked_lvt == unmasked
            and svr_writes == (0 if svr & 0x100 else 2),
            "delivery outside the predicted interval or cleanup evidence incorrect")



def check_periodic(serial, records):
    """Recompute periodic tick timing and exactly-N evidence."""
    low, high, mask = check_calibration(serial, records[:4])
    initial = low * 3580 // 3579545
    require(100000 <= initial <= 10000000, "periodic load outside bounded range")
    pred_min = -(-(3579545 * initial) // high) - 1
    pred_max = 3579545 * initial // low + 1
    ticks = 16
    base = re.fullmatch(
        r"\[APIC-PERIODIC-BASE\] svr=0x00000000([0-9a-f]{8}) tpr=0x00000000([0-9a-f]{8}) "
        r"lvt_thermal=0x00000000([0-9a-f]{8}) lvt_perf=0x00000000([0-9a-f]{8}) "
        r"lvt_lint0=0x00000000([0-9a-f]{8}) lvt_lint1=0x00000000([0-9a-f]{8}) "
        r"lvt_error=0x00000000([0-9a-f]{8}) lvtt=65536 unmasked_lvt=([0-9]) "
        r"irr_idle=1 isr_idle=1", records[4])
    require(base, "missing or reordered periodic audit")
    svr, tpr, *lvt = (int(raw, 16) for raw in base.groups()[:7])
    unmasked = int(base[8])
    require(not svr & ~0x1bff and not tpr & ~0xff and tpr < 0x40,
            "reserved or delivery-blocking SVR/TPR in periodic audit")
    require(not svr & 0x100 or svr & 0xff == 0xff,
            "enabled SVR names a spurious vector without a gate")
    counted = 0
    for index, entry in enumerate(lvt):
        defined = 0x1f7ff if index in (2, 3) else 0x117ff
        require(not entry & ~defined, "reserved LVT bits in periodic audit")
        if not entry & 0x10000:
            require(entry & 0xff >= 0x10,
                    "unmasked LVT with undeliverable vector in periodic audit")
            counted += 1
    require(unmasked == counted, "incorrect unmasked LVT count in periodic audit")
    load = re.fullmatch(
        r"\[APIC-PERIODIC-LOAD\] lvtt=131136 staged_lvtt=196672 initial=([0-9]{1,10}) "
        r"before=([0-9]{1,10}) after=([0-9]{1,10}) "
        r"pred_min_pm=([0-9]{1,10}) pred_max_pm=([0-9]{1,10})", records[5])
    require(load, "missing or reordered periodic load")
    load_initial, load_before, load_after, load_min, load_max = map(int, load.groups())
    # The load bracket (write plus readback) bounds load-instant
    # uncertainty. Delivery bounds it to pred_min // 20 for its
    # single period; over this cumulative 16-period window
    # pred_min // 10 keeps uncertainty under 1% of the measured
    # interval while staying well inside the entry allowance.
    require(load_initial == initial and (load_min, load_max) == (pred_min, pred_max)
            and max(load_before, load_after) <= mask
            and (load_after - load_before) & mask <= pred_min // 10,
            "incorrect periodic load or prediction")
    result = re.fullmatch(
        r"\[APIC-PERIODIC-RESULT\] masked=0 periodic=1 vector=64 ticks=16 hardware_eoi=16 "
        r"spurious=0 isr_evidence=16 need_resched=1 irr_pending=0 isr_active=0 if=0 "
        r"gates_restored=1 initial=([0-9]{1,10}) elapsed_min_pm=([0-9]{1,10}) "
        r"elapsed_max_pm=([0-9]{1,10}) pred_min_pm=([0-9]{1,10}) pred_max_pm=([0-9]{1,10}) "
        r"interval_min_pm=([0-9]{1,10}) interval_max_pm=([0-9]{1,10}) "
        r"coalesced=([0-9]{1,2}) max_jump=([0-9]) polls=([0-9]{1,7}) "
        r"masked_lvt=([0-9]) svr_writes=([0-9]) count_writes=5 lvtt_writes=3 "
        r"stopped=1 restored=1", records[6])
    require(result, "missing or incorrect periodic result")
    (r_initial, elapsed_min, elapsed_max, r_min, r_max, interval_min, interval_max,
     coalesced, max_jump, polls, masked_lvt, svr_writes) = map(int, result.groups())
    require(r_initial == initial and (r_min, r_max) == (pred_min, pred_max)
            and 0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15
            and elapsed_min <= elapsed_max
            and elapsed_max >= ticks * pred_min
            and elapsed_min <= ticks * pred_max + 716
            and elapsed_max <= ticks * pred_max + 3580 + 64
            and interval_min <= interval_max
            and interval_max <= 2 * pred_max + 716
            and coalesced <= ticks - 1
            and max_jump == (2 if coalesced else 1)
            and polls <= ticks * 131072
            and masked_lvt == unmasked
            and svr_writes == (0 if svr & 0x100 else 2),
            "periodic ticks outside the cumulative interval or cleanup evidence incorrect")


def check_countdown(row):
    match = re.fullmatch(
        r"\[APIC-LIVE-COUNTDOWN\] masked=1 initial=2147483647 first=([1-9][0-9]{0,9}) "
        r"last=([1-9][0-9]{0,9}) samples=([1-9][0-9]?) writes=2 stopped=1 restored=1 hardware_eoi=0",
        row)
    require(match, "missing masked countdown or stop evidence")
    first, last, samples = map(int, match.groups())
    require(0 < last < first <= 0x7fffffff and 2 <= samples <= 64,
            "no bounded progress in masked timer")


def check_timer_state(rows):
    # Eight ISR reads precede this sample. Remove the twelve timer/IRR
    # records only after checking each address, width and observed value.
    divisor = None
    for offset in (0x320, 0x380, 0x390, 0x3e0, *range(0x200, 0x280, 16)):
        sample = re.fullmatch(
            rf"\[APIC-LIVE-TIMER-READ\] offset={offset:#018x} bytes=4 reads=1 writes=0 "
            r"raw=0x00000000([0-9a-f]{8})", rows.pop(14))
        require(sample, f"missing or misplaced timer/IRR register {offset:#x}")
        value = int(sample[1], 16)
        if offset == 0x3e0:
            require(value & ~0xb == 0, "invalid timer divider bits")
            code = (value & 3) | ((value & 8) >> 1)
            divisor = 1 << ((code + 1) % 8)
        else:
            require(value == (0x10000 if offset == 0x320 else 0),
                    f"unexpected timer/IRR state at {offset:#x}")
    require(rows.pop() == f"[APIC-LIVE-TIMER-RESULT] masked=1 initial=0 current=0 divisor={divisor} "
            "pending=0 hardware_eoi=0 status=passed", "incorrect or premature timer result")


def check_isr(rows):
    # The eight reads follow the version read and precede unmap. The
    # classification must come last, after release and version validation.
    for offset in range(0x100, 0x180, 16):
        require(rows.pop(6) == f"[APIC-LIVE-ISR-READ] offset={offset:#018x} "
                "bytes=4 reads=1 writes=0 raw=0x0000000000000000",
                f"missing, active or out-of-order ISR bank at {offset:#x}")
    require(rows.pop() == "[APIC-LIVE-ISR-RESULT] banks=8 active=0 hardware_eoi=0 status=passed",
            "incorrect or premature ISR result")


def check_version(rows):
    # Remove only the two expected records. The original Gate A shape
    # and order must still match, including the complete release proof.
    sample = re.fullmatch(
        r"\[APIC-LIVE-VERSION-READ\] offset=0x30 bytes=4 reads=1 writes=0 raw=0x00000000([0-9a-f]{8})",
        rows.pop(5))
    require(sample, "missing or misplaced Local APIC version read")
    raw = int(sample[1], 16)
    version = raw & 0xff
    require(0x10 <= version <= 0x15 and not raw & ~0x01ff00ff,
            "unsupported Local APIC version or reserved bits")
    require(rows.pop() == f"[APIC-LIVE-VERSION-RESULT] version={version} "
            f"max_lvt={(raw >> 16) & 0xff} eoi_suppression={raw >> 24} status=passed",
            "missing, premature or inconsistent Local APIC result")


# The host chooses the expected cut independently of guest output.
CUTS = {
    "qemu-exception": 1,
    "qemu-ist": 2,
    "qemu-cr3-rollback": 3,
    "qemu-hhdm-nx-rollback": 4,
    "qemu-buddy-capacity-free-blocks": 5,
    "qemu-buddy-capacity-bitmap": 0,
    "qemu-buddy-capacity-committed-descriptors": 0,
    "qemu-buddy-capacity-prepared-descriptors": 0,
}


CANCELLATIONS = {
    "qemu-buddy-capacity-bitmap": ("install", 0),
    "qemu-ist": ("partial", 1),
    "qemu-cr3-rollback": ("partial", 2),
    "qemu-hhdm-nx-rollback": ("partial", 3),
    "qemu-buddy-capacity-prepared-descriptors": ("flush", 4),
}


# Independent final-flush expectations. Each differs from the install cut.
FINAL_CUTS = {
    "qemu-buddy-capacity-bitmap": 2,
    "qemu-ist": 3,
    "qemu-cr3-rollback": 4,
    "qemu-hhdm-nx-rollback": 0,
    "qemu-buddy-capacity-prepared-descriptors": 1,
}


def check_cycle(serial, profile=None):
    """Require live proof, then unmap, then scrub and release in this order."""
    stack = "[STACK-CHECKPOINT] phase=buddy_apic_"
    clear = stack + "offline_subtree_frames_cleared "
    release = stack + "active_plan_frames_released "
    rows = [line for line in serial.splitlines() if line.startswith((
        "[APIC-LIVE-", "[APIC-PERIODIC-", stack + "published ", clear, release,
        "[APIC-RETAINED-ABORT]"))]
    masking = profile == MASK_PROFILE
    discovery = masking or profile == DISCOVERY_PROFILE
    restore = profile == RESTORE_PROFILE
    countdown = profile == COUNTDOWN_PROFILE
    calibration = profile == CAL_PROFILE
    prediction = profile == PRED_PROFILE
    expiry = profile == EXPIRY_PROFILE
    prep = profile == PREP_PROFILE
    delivery = profile == DELIVERY_PROFILE
    periodic = profile == PERIODIC_PROFILE
    sched = profile == SCHED_PROFILE
    schedpol = profile == SCHEDPOL_PROFILE
    cr3g = profile == CR3G_PROFILE
    upre = profile == UPRE_PROFILE
    usched = profile == USCHED_PROFILE
    isr = restore or countdown or calibration or prediction or expiry or prep or delivery or periodic or sched or schedpol or cr3g or upre or usched or profile == ISR_PROFILE
    # Earlier ISR archives have no timer records. A partial set is invalid.
    timer = "[APIC-LIVE-TIMER-" in serial
    require(not (restore or countdown or calibration or prediction or expiry or prep or delivery or periodic or sched or schedpol or cr3g or upre or usched) or timer, "timer probe needs an idle baseline")
    require(serial.count("[APIC-LIVE-CAL") == 4 * (calibration or prediction or expiry or prep or delivery or periodic or sched or schedpol or cr3g or upre or usched), "wrong calibration evidence count")
    require(serial.count("[APIC-LIVE-PRED") == 3 * prediction, "wrong prediction evidence count")
    require(serial.count("[APIC-LIVE-EXPIRY") == 5 * expiry, "wrong expiry evidence count")
    require(serial.count("[APIC-LIVE-PREP") == 2 * prep, "wrong delivery-prep evidence count")
    require(serial.count("[APIC-LIVE-DELIVERY") == 3 * delivery, "wrong delivery evidence count")
    require(serial.count("[APIC-PERIODIC-") == 3 * periodic, "wrong periodic evidence count")
    require(serial.count("[SCHED-") == 3 * sched, "wrong sched evidence count")
    require(serial.count("[SCHEDPOL-") == 3 * schedpol, "wrong sched-policy evidence count")
    require(serial.count("[CR3S-") == 5 * (profile == CR3S_PROFILE), "wrong cr3-sustained evidence count")
    require(serial.count("[CR3G-") == 4 * cr3g, "wrong cr3-scheduler evidence count")
    require(serial.count("[UMODE-") == 5 * (profile == UMODE_PROFILE), "wrong user-mode evidence count")
    # UM-02a: BASE/WRITE/EXIT/RESULT once, LOAD three times, KILL
    # twice, plus one DISPATCH record per dispatch reported in RESULT
    # (9 + dispatches).
    if profile == UPROC_PROFILE:
        result = re.search(r"\[UPROC-RESULT\][^\n]*\bdispatches=(\d+)", serial)
        require(result is not None, "missing user-process RESULT dispatches")
        dispatches = int(result.group(1))
        require(serial.count("[UPROC-DISPATCH]") == dispatches,
                "wrong user-process dispatch evidence count")
        require(serial.count("[UPROC-") == 9 + dispatches,
                "wrong user-process evidence count")
    else:
        require("[UPROC-" not in serial, "wrong user-process evidence count")
    # UM-02b: BASE/WRITE/EXIT/RESULT once, per-process LOAD three
    # times, timer LOAD once, KILL twice (10 records total).
    # GATE-02: runtime records belong to normal boot only; every
    # isolated cycle profile carries zero [RT- records, except
    # capacity-fallback profiles with exactly one [RT-SKIP].
    if profile is not None and "buddy-capacity-" in profile:
        # Exactly-one [RT-SKIP] is enforced by test-qemu.sh and the
        # runtime replay; here only forbid any other runtime record.
        require(serial.count("[RT-")
                == serial.count("[RT-SKIP] class=buddy-capacity retained=1")
                and serial.count("[RT-SKIP]") <= 1,
                "capacity profile carries a non-skip runtime record")
    else:
        require("[RT-" not in serial,
                "runtime records contaminate isolated APIC profile")
    require(serial.count("[UPRE-") == 10 * upre,
            "wrong user-preempt evidence count")
    # NV-01a: BASE/RESULT once, LOAD four times (6 records).
    require(serial.count("[USCHED-") == 6 * usched,
            "wrong unified-sched evidence count")
    require(serial.count("[APIC-LIVE-COUNTDOWN") == int(countdown), "wrong countdown evidence count")
    require(serial.count("[APIC-LIVE-RESTORE") == int(restore), "wrong restore evidence count")
    require(not timer or isr, "timer evidence outside ISR probe")
    version_test = profile == VERSION_PROFILE or discovery or isr
    require(profile is None or profile in CUTS or version_test or profile in (HEAP_PROFILE, THREADS_PROFILE, CR3S_PROFILE, UMODE_PROFILE, UPROC_PROFILE, UPRE_PROFILE, USCHED_PROFILE), "unknown APIC cycle profile")
    cut = CUTS.get(profile, 0)
    cancel = CANCELLATIONS.get(profile)
    final_cut = FINAL_CUTS.get(profile)
    expected = 9 + bool(cut) + 2 * bool(cancel) + 2 * (final_cut is not None) + 2 * version_test + 2 * discovery
    if isr:
        expected += 9 + 13 * timer + restore + countdown + 4 * calibration + 7 * prediction + 9 * expiry + 6 * prep + 7 * delivery + 7 * periodic + 4 * sched + 4 * schedpol + 4 * cr3g + 4 * upre + 4 * usched
    if masking:
        expected += Q35_ENTRIES + 2
    require(len(rows) == expected and "[FAIL]" not in serial, "missing or duplicate APIC cycle record")
    if version_test:
        require("[PANIC]" not in serial, "unexpected panic in Local APIC version test")
        if discovery:
            check_ioapic(serial, rows, masking)
        if periodic:
            check_periodic(serial, rows[26:33])
            del rows[26:33]
        if sched:
            # SCHED-BASE/LOAD/RESULT are validated by
            # check_kernel_sched.py; here only the calibration rows
            # join the cycle accounting.
            check_calibration(serial, rows[26:30])
            del rows[26:30]
        if schedpol:
            # SCHEDPOL-BASE/LOAD/RESULT are validated by
            # check_kernel_sched_policy.py; here only the
            # calibration rows join the cycle accounting.
            check_calibration(serial, rows[26:30])
            del rows[26:30]
        if cr3g:
            # CR3G-BASE/LOAD/KILL/RESULT are validated by
            # check_cr3_scheduler.py; here only the calibration
            # rows join the cycle accounting.
            check_calibration(serial, rows[26:30])
            del rows[26:30]
        if upre:
            # UPRE records are validated by check_user_preempt.py;
            # here only the calibration rows join the cycle
            # accounting.
            check_calibration(serial, rows[26:30])
            del rows[26:30]
        if usched:
            # USCHED records are validated by
            # check_unified_sched.py; here only the calibration
            # rows join the cycle accounting.
            check_calibration(serial, rows[26:30])
            del rows[26:30]
        if delivery:
            check_delivery(serial, rows[26:33])
            del rows[26:33]
        if prep:
            check_delivery_prep(serial, rows[26:32])
            del rows[26:32]
        if expiry:
            check_expiry(serial, rows[26:35])
            del rows[26:35]
        if prediction:
            check_prediction(serial, rows[26:33])
            del rows[26:33]
        if calibration:
            check_calibration(serial, rows[26:30])
            del rows[26:30]
        if countdown:
            check_countdown(rows.pop(26))
        if restore:
            # After version, 8 ISR and 12 timer reads, immediately before unmap.
            require(rows.pop(26) == "[APIC-LIVE-RESTORE] lvtt=0x10040 restored=0x10000 "
                    "writes=2 readbacks=21 armed=0 hardware_eoi=0", "masked restore mismatch")
        if isr:
            if timer:
                check_timer_state(rows)
            check_isr(rows)
        check_version(rows)
    if cancel:
        stage, completed = cancel
        require(rows.pop(1) == f"[APIC-LIVE-CANCELLED] after={stage} "
                f"completed_invlpg={completed} held_tokens=3",
                "wrong cancellation boundary or incomplete TLB batch")
        require(rows.pop(1) == f"[APIC-LIVE-FLUSH-COMPLETE] prefix={completed} "
                f"suffix={4-completed} total=4 root_unchanged=1 held_tokens=3",
                "wrong post-install invalidation suffix or missing root proof")
    _, index, before = check_mapping(serial, rows, terminal=False, rollback=bool(cancel))
    if cut:
        active = before + 3 - max(0, cut - 2)
        require(rows.pop(5) == f"[APIC-LIVE-RESUMED] cleared={cut} remaining={5-cut} "
                f"active_tables={active} checked_words=1536 held_tokens=3 attempts=1",
                "incorrect APIC resume position or inventory")
    if final_cut is not None:
        require(rows.pop(5) == f"[APIC-LIVE-UNMAP-PAUSED] cleared=5 prefix={final_cut} held_tokens=3",
                "missing final invalidation pause or wrong prefix")
        require(rows.pop(5) == f"[APIC-LIVE-UNMAP-FLUSH] prefix={final_cut} suffix={4-final_cut} "
                "total=4 root_zero=1 zero_entries=1536 held_tokens=3",
                "incomplete final invalidation or detached-page proof")
    require(re.fullmatch(
        r"\[APIC-LIVE-UNMAPPED\] leaves=2 parents=3 zero_entries=1536 retries=[0-5] "
        rf"unmap_invlpg=4 tables_restored={before} target_aliases=0 guards=2 "
        r"held_tokens=3 root_zero=1 cpu_unchanged=1", rows[5]), "bad teardown proof")
    require(rows[6].startswith(clear) and rows[7].startswith(release)
            and rows[8].startswith("[APIC-RETAINED-ABORT] frames_cleared=3 zero_entries=1536 "
                                   "frames_released=3 free_frames=16 ")
            and rows[8].endswith(" status=passed"), "out-of-order reclaim")
    return index, before


def check_mapping(serial, rows, terminal, rollback=False):
    pub = re.fullmatch(r"\[APIC-LIVE-PUBLISHED\] parent_level=4 parent_index=508 "
                       r"entry=(0x[0-9a-f]{16}) publications=1 retries=0 pre_invlpg=4", rows[0])
    require(pub, "bad publication")
    entry = int(pub[1], 16)
    physical = entry & ~FLAGS
    require(entry == physical | FLAGS and 0x100000 <= physical < 256 << 20
            and physical % 4096 == 0, "invalid root child")
    pat = re.findall(r"^\[CPU-PAT\] available=1 raw=(0x[0-9a-f]+) uc_index=([0-7])\r?$",
                     serial, re.M)
    require(len(pat) == 1, "ambiguous PAT snapshot")
    raw, index = int(pat[0][0], 16), int(pat[0][1])
    require((raw >> (8 * index)) & 255 == 0, "selector is not exact UC")
    for i, pa in enumerate(PAGES):
        require(rows[1+i] == f"[APIC-LIVE-LEAF] va={BASE+4096*i:#018x} pa={pa:#018x} "
                f"pat_uc_index={index} bytes=4096 rw=1 supervisor=1 nx=1 global=0 aliases=1",
                "wrong q35 target, permissions or alias count")
    stack = re.fullmatch(r"\[STACK-CHECKPOINT\] phase=buddy_apic_published .+ stack_bytes=81920 "
                         r".+ high_water_bytes=(\d+) headroom_bytes=(\d+) canary_bytes=256", rows[3])
    require(stack and sum(map(int, stack.groups())) + 256 == 81920 and int(stack[2]) >= 32768,
            "invalid terminal stack checkpoint")
    require(not (terminal and rollback), "terminal image must hold a verified mapping")
    proof = ("[APIC-LIVE-ROLLBACK-ONLY] checked_words=1536" if rollback
             else "[APIC-LIVE-VERIFIED]")
    verified = re.fullmatch(re.escape(proof) + r" targets=2 guards=2 post_invlpg=4 "
                            r"tables_before=(\d+) tables_after=(\d+) held_tokens=3 free_frames=13 "
                            rf"cpu_unchanged=1 mmio_dereferences=0 terminal={int(terminal)}", rows[4])
    require(verified and int(verified[2]) == int(verified[1]) + 3 and int(verified[1]) > 0,
            "bad final inventory")
    return entry, index, int(verified[1])


def walk(root, installed, index, read):
    # Bound every monitor read to a RAM table. Never follow an MMIO leaf.
    seen = set()

    def table(address):
        require(0x100000 <= address < 256 << 20 and address % 4096 == 0
                and address not in seen, "invalid or shared table")
        seen.add(address)
        words = read(address)
        require(len(words) == 512, "short page")
        return words

    words = table(root)
    require(words[507] == 0 and words[508] & ~ACCESSED == installed, "root mismatch")
    entry = installed
    for level in (3, 2, 1):
        address = entry & ~FLAGS
        require(entry == address | FLAGS, "bad parent flags")
        words = table(address)
        if level > 1:
            require(not any(words[1:]), "extra intermediate entry")
            entry = words[0] & ~ACCESSED
        else:
            pat = ((index & 3) << 3) | ((index & 4) << 5)
            for i, pa in enumerate(PAGES):
                require(words[i] & ~ACCESSED == pa | FLAGS | pat, "bad hardware leaf")
            require(not any(words[2:]), "nonzero guard or unused slot")


def qmp(proc, command, **arguments):
    proc.stdin.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
    proc.stdin.flush()
    while True:
        msg = json.loads(proc.stdout.readline())
        if "event" not in msg:
            require("return" in msg, str(msg))
            return msg["return"]


def one_line(serial, prefix):
    rows = [line for line in serial.splitlines() if line.startswith(prefix)]
    require(len(rows) == 1, f"expected one {prefix} record")
    return rows[0]


def cpu_snapshot(serial):
    # The allocator can place the root at different addresses across boots.
    # Bind each walk to the CPU and paging records from that same boot.
    madt = one_line(serial, "[ACPI-MADT] available=")
    require(" processors=1 io_apics=1 " in madt and madt.endswith(
        f" local_apic={PAGES[0]:#018x} checksum=valid"), "unexpected q35 topology")
    require(one_line(serial, "[APIC-BASE]") ==
            f"[APIC-BASE] mode=xapic physical_base={PAGES[0]:#018x} raw={PAGES[0] | 0x900:#018x} "
            "bsp=1 madt_reconciliation=match", "expected xAPIC BSP")
    cpu = re.fullmatch(r"\[CPU\] CR0=(0x[0-9a-f]{16}) CR3=(0x[0-9a-f]{16}) "
                       r"CR4=(0x[0-9a-f]{16}) EFER=(0x[0-9a-f]{16})",
                       one_line(serial, "[CPU] CR0="))
    require(cpu, "invalid CPU snapshot")
    state = {k: int(v, 16) for k, v in zip(("CR0", "CR3", "CR4", "EFER"), cpu.groups())}
    root = state["CR3"] & ~4095
    # CR0.PG/WP/PE, CR4.PAE without LA57 and EFER.LMA/NXE.
    require(0x100000 <= root < 256 << 20 and state["CR0"] & 0x80010001 == 0x80010001
            and state["CR4"] & (1 << 5) and not state["CR4"] & (1 << 12)
            and state["EFER"] & 0xc00 == 0xc00, "expected four-level long mode with NX")
    require(one_line(serial, "[PAGING] levels=").startswith(f"[PAGING] levels=4 root={root:#018x} "),
            "paging root differs from CR3")
    return state


def inspect(monitor, serial, debug):
    installed, index = check_log(serial, debug)
    state = cpu_snapshot(serial)
    regs = monitor("info registers")
    for name, expected in {**state, "HLT": 1, "CPL": 0, "RFL": None}.items():
        values = re.findall(rf"\b{name}=([^\s]+)", regs)
        require(len(values) == 1 and re.fullmatch(r"[0-9a-fA-F]{1,16}", values[0]),
                f"missing or ambiguous {name}")
        value = int(values[0], 16)
        if name == "RFL":
            require(not value & 512, "expected IF clear")
        else:
            require(value == expected, f"unexpected halted {name}")

    def read(address):
        words = []
        for line in monitor(f"xp /512gx {address:#x}").splitlines():
            location, values = line.split(":", 1)
            require(int(location, 16) == address + len(words)*8, "discontinuous table dump")
            require(re.fullmatch(r"(?:\s+0x[0-9a-fA-F]{1,16})+\s*", values), "invalid table words")
            words.extend(int(v, 16) for v in values.split())
        return words

    walk(state["CR3"] & ~4095, installed, index, read)


def replay_walk(serial, debug, trace):
    # The shared walker requests the next address. Never let a recorded
    # command select a page or trigger a real monitor operation.
    blocks = iter(re.split(r"(?=^xp )", trace.replace("\r\n", "\n"), flags=re.M))

    def recorded(command):
        block = next(blocks, "")
        heading, _, reply = block.partition("\n")
        require(heading == command, f"expected recorded {command}")
        return reply.rstrip()

    inspect(recorded, serial, debug)
    require(next(blocks, None) is None, "unexpected extra table dump")


def check_plan(serial, profile):
    index, before = check_cycle(serial, profile)
    root = cpu_snapshot(serial)["CR3"] & ~4095
    # A self-consistent live cycle can still disagree with its source plan.
    tokens = one_line(serial, "[APIC-ACTIVE-TXN-PLAN]").split()[1:]
    plan = dict(token.split("=", 1) for token in tokens)
    require(len(plan) == len(tokens), "duplicate plan field")
    expected = dict(pages=2, guard_pages=2, active_tables=before, missing_tables=3,
                    frames_zeroed=3, frames_released=3, aliases=0, tlb_plans=4,
                    pat_uc_index=index, paging_levels=4, target_missing_parent_table=f"{root:#018x}",
                    target_missing_parent_index=508, leading_guard_missing_parent_table=f"{root:#018x}",
                    leading_guard_missing_parent_index=507, paging_state_verified=1, nxe_enabled=1,
                    apic_base_verified=1, active_root_unchanged=1, interrupts_disabled=1, status="passed")
    for key, value in expected.items():
        require(plan.get(key) == str(value), f"{profile} inconsistent plan field {key}")
    require(one_line(serial, "[APIC-RETAINED-ABORT]") ==
            "[APIC-RETAINED-ABORT] frames_cleared=3 zero_entries=1536 frames_released=3 free_frames=16 "
            "conflict_rejected=1 atomic_parent_zero=1 bad_slots_rejected=2 "
            "active_root_pte_writes=0 tlb_invalidations=0 status=passed", "incomplete release proof")


def replay_directory(directory, require_lapic=False, require_ioapic=False, require_mask=False,
                     require_isr=False, require_timer_state=False, require_restore=False, require_countdown=False,
                     require_calibration=False, require_prediction=False, require_expiry=False, require_delivery_prep=False, require_delivery=False, require_periodic=False, require_sched=False, require_schedpol=False, require_cr3g=False, require_upre=False, require_usched=False):
    def read(name):
        return (directory / f"qemu-{name}.log").read_text()

    normal = read("normal-serial")
    cpu_snapshot(normal)
    debug = read("normal-debugcon")
    forbidden = ("[FAIL]", "[PANIC]", "_FAILED", "ZYROS_APIC_LIVE_", "[APIC-LIVE-", "[APIC-PERIODIC-",
                 "[SCHED-", "[SCHEDPOL-", "[CR3S-", "[CR3G-", "[UMODE-", "[UPROC-", "[UPRE-", "[USCHED-", "[APIC-RETAINED-", "[APIC-ACTIVE-", "[APIC-PARENT-CAS-PROBE]")
    require(debug.splitlines().count("[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE") == 1
            and not any(marker in normal + debug for marker in forbidden),
            "missing normal boot or unexpected transaction")
    # GATE-01: normal boot must carry the complete production gate set
    # exactly once (pre-gate NO-GO mask, rollback probe, GO, commit,
    # retained live tables) with no failure or reclamation record.
    for prefix in ("[GATE-PENDING]", "[GATE-BASE]", "[GATE-ROLLBACK]",
                   "[GATE-GO]", "[GATE-ACTIVE]",
                   "[PMM-CRITICAL-TABLES-RETAINED]",
                   "[BUDDY-RETAINED-TABLES]"):
        require(normal.count(prefix) == 1,
                f"normal boot wrong {prefix} count")
    require("blocker_mask=524288" in one_line(normal, "[GATE-BASE]")
            and one_line(normal, "[GATE-GO]") ==
            "[GATE-GO] decision=GO blockers=0 passed_checks=21 blocker_mask=0"
            and "root_active_production=1" in
            one_line(normal, "[PMM-CRITICAL-TABLES-RETAINED]")
            and "reserve_exact=1" in
            one_line(normal, "[BUDDY-RETAINED-TABLES]")
            and "[GATE-FAIL]" not in normal and "[NO-GO]" not in normal
            and "[PMM-CRITICAL-TABLES-RECLAIMED]" not in normal
            and debug.splitlines().count("[DEBUG] ZYROS_CR3_GATE_ACTIVE") == 1
            and debug.splitlines().count(
                "[DEBUG] ZYROS_CRITICAL_TABLE_FRAMES_RETAINED") == 1,
            "normal boot GATE-01 production activation evidence incomplete")
    # NV-01b: normal boot carries the complete unified-runtime
    # set exactly once with a clean terminal state and no
    # skip/fail/kill or stale second-phase record. NV-07: init
    # writes 10 times (banner, eight operator replies, final
    # console-ok), so [RT-INIT-WRITE] is exactly 10.
    for prefix in ("[RT-BASE]", "[RT-APIC]", "[RT-INIT-BASE]", "[RT-STORE-BASE]", "[RT-NODE-ID]", "[RT-HEALTH]", "[RT-NET-BASE]", "[RT-NET-SELFTEST]", "[RT-NET-PROBE]", "[RT-LIVE]",
                   "[RT-INIT-EXIT]", "[RT-RESULT]"):
        require(normal.count(prefix) == 1,
                f"normal boot wrong {prefix} count")
    require(normal.count("[RT-INIT-WRITE]") == 11,
            "normal boot wrong [RT-INIT-WRITE] count")
    # NV-04/NV-06: two ELF loads (scripted workload plus
    # operator spawn) and one malformed-ELF rejection.
    require(normal.count("[RT-ELF-LOAD]") == 2
            and normal.count("[RT-ELF-REJECT]") == 1,
            "normal boot wrong [RT-ELF-*] count")
    # NV-05: supervision evidence counts in normal boot
    # (ADR-090); watchdog terminal is a failure here too.
    require(normal.count("[RT-SVC-START]") == 8
            and normal.count("[RT-SVC-EXIT]") == 8
            and normal.count("[RT-SVC-HEARTBEAT]") == 2
            and normal.count("[RT-SVC-FAILED]") == 2
            and normal.count("[RT-SVC-REJECT]") == 2
            and normal.count("[RT-SVC-STATUS]") == 6
            and "terminal=watchdog" not in normal,
            "normal boot wrong [RT-SVC-*] count")
    # NV-06/NV-07: operator command, kill, storage and power
    # evidence in normal boot (ADR-091/092); the boot
    # terminates only via the scripted shutdown command.
    require(normal.count("[RT-OP-CMD]") == 10
            and normal.count("[RT-CONSOLE-LINE]") == 11
            and normal.count("[RT-STORE-READ]") == 2
            and normal.count("[RT-STORE-WRITE]") == 1
            and normal.count("[RT-STORE-FLUSH]") == 1
            and normal.count("[RT-KILL]") == 2
            and normal.count("[RT-POWER]") == 1
            and normal.count("[RT-POWER-STOP]") == 5
            and "[RT-POWER] request=shutdown mechanism=debug-exit"
            in normal,
            "normal boot wrong NV-07 operator/storage count")
    require(normal.count("[RT-LOAD]") == 5
            and normal.count("[RT-WAKE]") == 8
            and "[RT-FAIL]" not in normal and "[RT-SKIP]" not in normal
            and "[RT-INIT-KILL]" not in normal
            and "[RT-INIT-LIVE]" not in normal
            and "terminal=clean" in one_line(normal, "[RT-RESULT]")
            and "spurious=0" in one_line(normal, "[RT-RESULT]")
            and "dispatcher_ticks=0" in one_line(normal, "[RT-RESULT]")
            and "irq_ticks=0" in one_line(normal, "[RT-RESULT]")
            and ("buddy_delta=116" in one_line(normal, "[RT-RESULT]")
                 or "buddy_delta=100" in one_line(normal, "[RT-RESULT]"))
            and debug.splitlines().count("[DEBUG] ZYROS_RUNTIME_LOAD") == 1
            and debug.splitlines().count("[DEBUG] ZYROS_RUNTIME_LIVE") == 1
            and debug.splitlines().count("[DEBUG] ZYROS_RUNTIME_DONE") == 1,
            "normal boot NV-01b runtime evidence incomplete")
    # Run 359 and earlier Gate A artifacts have no device profile.
    # Require every prior control even if both of its logs are missing.
    profiles = list(CUTS)
    usched = require_usched or (directory / f"{USCHED_PROFILE}-serial.log").exists()
    upre = usched or require_upre or (directory / f"{UPRE_PROFILE}-serial.log").exists()
    cr3g = upre or require_cr3g or (directory / f"{CR3G_PROFILE}-serial.log").exists()
    schedpol = cr3g or require_schedpol or (directory / f"{SCHEDPOL_PROFILE}-serial.log").exists()
    sched = schedpol or require_sched or (directory / f"{SCHED_PROFILE}-serial.log").exists()
    periodic = sched or require_periodic or (directory / f"{PERIODIC_PROFILE}-serial.log").exists()
    delivery = periodic or require_delivery or (directory / f"{DELIVERY_PROFILE}-serial.log").exists()
    prep = delivery or require_delivery_prep or any(directory.glob(f"{PREP_PROFILE}-*.log"))
    expiry = prep or require_expiry or any(directory.glob(f"{EXPIRY_PROFILE}-*.log"))
    prediction = expiry or require_prediction or any(directory.glob(f"{PRED_PROFILE}-*.log"))
    calibration = prediction or require_calibration or any(directory.glob(f"{CAL_PROFILE}-*.log"))
    countdown = calibration or require_countdown or any(directory.glob(f"{COUNTDOWN_PROFILE}-*.log"))
    restore = countdown or require_restore or any(directory.glob(f"{RESTORE_PROFILE}-*.log"))
    isr = restore or require_timer_state or require_isr or any(directory.glob(f"{ISR_PROFILE}-*.log"))
    masking = isr or require_mask or any(directory.glob(f"{MASK_PROFILE}-*.log"))
    discovery = masking or require_ioapic or any(directory.glob(f"{DISCOVERY_PROFILE}-*.log"))
    if discovery or require_lapic or any(directory.glob(f"{VERSION_PROFILE}-*.log")):
        profiles.append(VERSION_PROFILE)
    if discovery:
        profiles.append(DISCOVERY_PROFILE)
    if masking:
        profiles.append(MASK_PROFILE)
    if isr:
        profiles.append(ISR_PROFILE)
    if restore:
        profiles.append(RESTORE_PROFILE)
    if countdown:
        profiles.append(COUNTDOWN_PROFILE)
    if calibration:
        profiles.append(CAL_PROFILE)
    if prediction:
        profiles.append(PRED_PROFILE)
    if expiry:
        profiles.append(EXPIRY_PROFILE)
    if prep:
        profiles.append(PREP_PROFILE)
    if delivery:
        profiles.append(DELIVERY_PROFILE)
    if periodic:
        profiles.append(PERIODIC_PROFILE)
    if sched:
        profiles.append(SCHED_PROFILE)
    if schedpol:
        profiles.append(SCHEDPOL_PROFILE)
    if cr3g:
        profiles.append(CR3G_PROFILE)
    if (directory / f"{HEAP_PROFILE}-serial.log").exists():
        profiles.append(HEAP_PROFILE)
    if (directory / f"{THREADS_PROFILE}-serial.log").exists():
        profiles.append(THREADS_PROFILE)
    if (directory / f"{CR3S_PROFILE}-serial.log").exists():
        profiles.append(CR3S_PROFILE)
    if (directory / f"{UMODE_PROFILE}-serial.log").exists():
        profiles.append(UMODE_PROFILE)
    if (directory / f"{UPROC_PROFILE}-serial.log").exists():
        profiles.append(UPROC_PROFILE)
    if upre:
        profiles.append(UPRE_PROFILE)
    if usched:
        profiles.append(USCHED_PROFILE)
    for path in directory.glob("qemu-*.log"):
        if not path.name.endswith(("-debugcon.log", "-serial.log")):
            continue
        data = path.read_text()
        if path.name not in {f"{CAL_PROFILE}-serial.log", f"{PRED_PROFILE}-serial.log", f"{EXPIRY_PROFILE}-serial.log", f"{PREP_PROFILE}-serial.log", f"{DELIVERY_PROFILE}-serial.log", f"{PERIODIC_PROFILE}-serial.log", f"{SCHED_PROFILE}-serial.log", f"{SCHEDPOL_PROFILE}-serial.log", f"{CR3G_PROFILE}-serial.log", f"{UPRE_PROFILE}-serial.log", f"{USCHED_PROFILE}-serial.log"}:
            require("[APIC-LIVE-CAL" not in data, f"calibration outside probe in {path.name}")
        if path.name != f"{PRED_PROFILE}-serial.log":
            require("[APIC-LIVE-PRED" not in data, f"prediction outside probe in {path.name}")
        if path.name != f"{EXPIRY_PROFILE}-serial.log":
            require("[APIC-LIVE-EXPIRY" not in data, f"expiry outside probe in {path.name}")
        if path.name != f"{PREP_PROFILE}-serial.log":
            require("[APIC-LIVE-PREP" not in data, f"delivery-prep outside probe in {path.name}")
        if path.name != f"{DELIVERY_PROFILE}-serial.log":
            require("[APIC-LIVE-DELIVERY" not in data, f"delivery outside probe in {path.name}")
        if path.name != f"{PERIODIC_PROFILE}-serial.log":
            require("[APIC-PERIODIC-" not in data, f"periodic outside probe in {path.name}")
        if path.name != f"{SCHED_PROFILE}-serial.log":
            require("[SCHED-" not in data, f"sched outside probe in {path.name}")
        if path.name != f"{SCHEDPOL_PROFILE}-serial.log":
            require("[SCHEDPOL-" not in data, f"sched-policy outside probe in {path.name}")
        if path.name != f"{CR3S_PROFILE}-serial.log":
            require("[CR3S-" not in data, f"cr3-sustained outside probe in {path.name}")
        if path.name != f"{CR3G_PROFILE}-serial.log":
            require("[CR3G-" not in data, f"cr3-scheduler outside probe in {path.name}")
        if path.name != f"{UMODE_PROFILE}-serial.log":
            require("[UMODE-" not in data, f"user-mode outside probe in {path.name}")
        if path.name != f"{UPROC_PROFILE}-serial.log":
            require("[UPROC-" not in data, f"user-process outside probe in {path.name}")
        if path.name != f"{UPRE_PROFILE}-serial.log":
            require("[UPRE-" not in data, f"user-preempt outside probe in {path.name}")
        if path.name != f"{USCHED_PROFILE}-serial.log":
            require("[USCHED-" not in data, f"unified-sched outside probe in {path.name}")
        if path.name != f"{COUNTDOWN_PROFILE}-serial.log":
            require("[APIC-LIVE-COUNTDOWN" not in data, f"countdown outside probe in {path.name}")
        if path.name != f"{RESTORE_PROFILE}-serial.log":
            require("[APIC-LIVE-RESTORE" not in data, f"restore outside probe in {path.name}")
        if path.name not in {f"{p}-serial.log" for p in (ISR_PROFILE, RESTORE_PROFILE, COUNTDOWN_PROFILE, CAL_PROFILE, PRED_PROFILE, EXPIRY_PROFILE, PREP_PROFILE, DELIVERY_PROFILE, PERIODIC_PROFILE, SCHED_PROFILE, SCHEDPOL_PROFILE, CR3G_PROFILE, UPRE_PROFILE, USCHED_PROFILE)}:
            require("[APIC-LIVE-ISR-" not in data and "[APIC-LIVE-TIMER-" not in data,
                    f"ISR or timer records outside probe in {path.name}")
    for profile in profiles:
        serial = (directory / f"{profile}-serial.log").read_text()
        debug = (directory / f"{profile}-debugcon.log").read_text()
        require(debug.splitlines().count("[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED") == 1
                and "_FAILED" not in debug and DONE not in debug, f"{profile} invalid debug evidence")
        # Only the intentional INT3 profile ends in an exception.
        if profile == "qemu-exception":
            require(serial.count("[PANIC]") == 1 and "[EXCEPTION] vector=3 " in serial
                    and serial.rstrip().endswith("[PANIC] ZyrOS halted after a CPU exception."),
                    "expected controlled INT3")
        else:
            require("[PANIC]" not in serial, f"{profile} unexpected panic")
        if profile == ISR_PROFILE and (require_timer_state or restore):
            require("[APIC-LIVE-TIMER-RESULT]" in serial, "missing timer and IRR evidence")
        check_plan(serial, profile)
        if profile in (VERSION_PROFILE, DISCOVERY_PROFILE, MASK_PROFILE, ISR_PROFILE, RESTORE_PROFILE, COUNTDOWN_PROFILE, CAL_PROFILE, PRED_PROFILE, EXPIRY_PROFILE, PREP_PROFILE, DELIVERY_PROFILE, PERIODIC_PROFILE, HEAP_PROFILE, THREADS_PROFILE, SCHED_PROFILE, SCHEDPOL_PROFILE, CR3S_PROFILE, CR3G_PROFILE, UMODE_PROFILE, UPROC_PROFILE, UPRE_PROFILE, USCHED_PROFILE):
            require(debug.splitlines().count("[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE") == 1
                    and serial.rstrip().endswith("[ OK ] ZyrOS is alive. CPU halted safely."),
                    "APIC device boot did not complete")
    replay_walk(read("apic-publication-serial"), read("apic-publication-debugcon"),
                read("apic-publication-walk"))
    print("Gate A.2 q35 replay passed. Normal boot, eight reclaiming cycles and halted BSP verified.")
    if VERSION_PROFILE in profiles:
        print("B.1 q35 replay passed. Local APIC version decoded after frame release.")
    if discovery:
        print("B.2/B.3 q35 replay passed. IOAPIC selector restored and GSI bounds verified.")
    if masking:
        print("B.4 q35 replay passed. All 24 low words and selector restoration verified.")
    if isr:
        print("WP06-03 q35 replay passed. Eight idle ISR banks and frame release verified.")
    if require_timer_state or restore:
        print("WP06-04 q35 replay passed. Masked timer, zero counts and idle IRR verified.")
    if restore:
        print("WP06-07 q35 replay passed. Masked LVTT restored before unmap.")
    if countdown:
        print("WP06-08 q35 replay passed. Masked count decreased and stopped before unmap.")
    if calibration:
        print("WP06-10 q35 replay passed. Two masked LAPIC rate intervals and stop verified.")
    if prediction:
        print("WP06-11 q35 replay passed. Holdout masked window matched the predicted interval.")
    if expiry:
        print("WP06-11 q35 replay passed. Masked expiry reached zero inside the predicted interval.")
    if prep:
        print("WP06-12 q35 replay passed. Delivery registers audited and gates restored without delivery.")
    if delivery:
        print("WP06-13 q35 replay passed. One live delivery, one EOI and exact baseline restoration verified.")
    if periodic:
        print("TM-01 q35 replay passed. Sixteen periodic ticks, sixteen EOIs and exact baseline restoration verified.")
    if sched:
        print("KS-01a q35 replay passed. Tick-preempted workers, exact accounting and baseline restoration verified.")
    if schedpol:
        print("KS-01b q35 replay passed. Scheduler policy, yield, sleep, idle, locked heap and baseline restoration verified.")
    if cr3g:
        print("CR3-02 q35 replay passed. Scheduler under candidate root, guard kill and baseline restoration verified.")
    if upre:
        print("UM-02b q35 replay passed. Timer-preempted processes, sleep, idle and baseline restoration verified.")


def boot(iso, firmware):
    serial, debug, trace = [Path(PREFIX + s + ".log") for s in ("serial", "debugcon", "walk")]
    for path in (serial, debug, trace):
        path.unlink(missing_ok=True)
    cmd = ["qemu-system-x86_64"]
    for directory in firmware:
        cmd.extend(["-L", directory])
    cmd += ["-machine", "q35", "-smp", "1", "-m", "256M", "-nic", "none", "-boot", "d",
            "-cdrom", iso, "-display", "none", "-monitor", "none", "-serial", f"file:{serial}",
            "-debugcon", f"file:{debug}", "-global", "isa-debugcon.iobase=0xe9",
            "-no-reboot", "-no-shutdown", "-qmp", "stdio"]
    with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as proc:
        try:
            require("QMP" in json.loads(proc.stdout.readline()), "missing QMP greeting")
            qmp(proc, "qmp_capabilities")
            text = ""
            while proc.poll() is None:
                time.sleep(0.05)
                text = debug.read_text() if debug.exists() else ""
                if DONE in text or "_FAILED" in text or "[PANIC]" in text:
                    break
            require(proc.poll() is None, "QEMU exited before inspection")
            # Debug output precedes CLI/HLT. Wait until the BSP reaches it
            # instead of pausing between the last OUT and the HLT.
            if DONE in text:
                while "HLT=1" not in qmp(proc, "human-monitor-command",
                                         **{"command-line": "info registers"}):
                    time.sleep(0.01)
            qmp(proc, "stop")
            with trace.open("w") as log:
                def monitor(command):
                    reply = qmp(proc, "human-monitor-command", **{"command-line": command})
                    print(command, reply, sep="\n", file=log, flush=True)
                    return reply

                inspect(monitor, serial.read_text(), debug.read_text())
            qmp(proc, "quit")
            require(proc.wait(timeout=5) == 0, "QEMU shutdown failed")
        finally:
            if proc.poll() is None:
                proc.kill()
    print("QEMU APIC publication passed. Halted CR3 walk verified both guards and 1536 suffix entries.")


def timeout(*_):
    raise TimeoutError("terminal APIC test exceeded 45 seconds")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("iso", nargs="?")
    mode.add_argument("--cycle-log", type=Path)
    mode.add_argument("--replay-dir", type=Path, help="extracted zyros-boot-diagnostics directory")
    parser.add_argument("--firmware", action="append", default=[])
    parser.add_argument("--profile", choices=[*CUTS, VERSION_PROFILE, DISCOVERY_PROFILE, MASK_PROFILE, ISR_PROFILE, RESTORE_PROFILE, COUNTDOWN_PROFILE, CAL_PROFILE, PRED_PROFILE, EXPIRY_PROFILE, PREP_PROFILE, DELIVERY_PROFILE, PERIODIC_PROFILE, HEAP_PROFILE, THREADS_PROFILE, SCHED_PROFILE, SCHEDPOL_PROFILE, CR3S_PROFILE, CR3G_PROFILE, UMODE_PROFILE, UPROC_PROFILE, UPRE_PROFILE, USCHED_PROFILE])
    parser.add_argument("--require-lapic", action="store_true", help="require B.1 logs during replay")
    parser.add_argument("--require-ioapic", action="store_true", help="require both device profiles")
    parser.add_argument("--require-mask", action="store_true", help="require all three device profiles")
    parser.add_argument("--require-isr", action="store_true", help="require the ISR probe and all APIC controls")
    parser.add_argument("--require-timer-state", action="store_true",
                        help="require the timer and IRR snapshot in the ISR profile")
    parser.add_argument("--require-restore", action="store_true", help="require masked restoration and all controls")
    parser.add_argument("--require-calibration", action="store_true", help="require PM-bracketed samples and controls")
    parser.add_argument("--require-prediction", action="store_true", help="require holdout prediction samples and controls")
    parser.add_argument("--require-expiry", action="store_true", help="require masked expiry samples and controls")
    parser.add_argument("--require-delivery-prep", action="store_true", help="require delivery-prep audit and controls")
    parser.add_argument("--require-delivery", action="store_true", help="require live delivery and controls")
    parser.add_argument("--require-periodic", action="store_true", help="require periodic tick and controls")
    parser.add_argument("--require-sched", action="store_true", help="require preemptive scheduling and controls")
    parser.add_argument("--require-sched-policy", action="store_true", help="require scheduler policy and controls")
    parser.add_argument("--require-cr3-scheduler", action="store_true", help="require scheduler under candidate root and controls")
    parser.add_argument("--require-user-preempt", action="store_true", help="require timer preemption and sleep for processes and controls")
    parser.add_argument("--require-unified-sched", action="store_true", help="require unified kernel+user dispatcher and controls")
    parser.add_argument("--require-countdown", action="store_true", help="require masked countdown and controls")
    args = parser.parse_args()
    if (args.require_lapic or args.require_ioapic or args.require_mask or args.require_isr or args.require_timer_state or args.require_restore or args.require_countdown or args.require_calibration or args.require_prediction or args.require_expiry or args.require_delivery_prep or args.require_delivery or args.require_periodic or args.require_sched or args.require_sched_policy or args.require_cr3_scheduler or args.require_user_preempt or args.require_unified_sched) and not args.replay_dir:
        parser.error("device profile requirements need --replay-dir")
    signal.signal(signal.SIGALRM, timeout)
    signal.alarm(45)
    if args.replay_dir:
        replay_directory(args.replay_dir, args.require_lapic, args.require_ioapic, args.require_mask,
                         args.require_isr, args.require_timer_state, args.require_restore, args.require_countdown,
                         args.require_calibration, args.require_prediction, args.require_expiry, args.require_delivery_prep, args.require_delivery, args.require_periodic, args.require_sched, args.require_sched_policy, args.require_cr3_scheduler, args.require_user_preempt, args.require_unified_sched)
    elif args.cycle_log:
        check_cycle(args.cycle_log.read_text(), args.profile or args.cycle_log.name.removesuffix("-serial.log"))
    else:
        boot(args.iso, args.firmware)
