#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Replay runtime evidence (NV-01b..NW-04, AD-05/06); enforce isolation.

Scenario classes (ADR-098): the two-boot replay below is the
validation (`demo`) scenario and pins its geometry exactly:
workers=4, entities=5, tick_cap=1024, mode=validation,
watchdog=bounded, four schedpol kernel test workers and
embedded init (pid 1) concurrent in a single FIFO queue (Q=4),
exact script counters, exact Buddy delta. Operational
scenarios (`serial` production, `shutdown`/`reboot`
diagnostic) are checked by check_operational() instead:
workers=0, entities=1, tick_cap=0, mode=production|diagnostic,
watchdog=progress, zero kernel-worker ticks/work/heap, no
[RT-WAKE] records, one [RT-LOAD] (init id 1), operational
Buddy delta, and no tick/dispatch bound. Evidence is
count-based only: tick/EOI/ISR identities, exactly-once tick
classification, dispatch-end identity, root-transition/CR3
recomputation, preemption floors, sleep lower bounds (slack
recorded, never capped). No elapsed-time bound is replayed.

Isolation is inverted: every isolated profile must carry zero
[RT- records, except the four Buddy capacity-fallback profiles,
which must carry exactly one [RT-SKIP] class=buddy-capacity and
nothing else. [RT-SKIP] in the normal log is a failure.
"""

import argparse
from pathlib import Path
import re
import sys

NORMAL_LOG = "qemu-normal-serial.log"
BOOT1_LOG = "qemu-normal-boot1.log"
CAPACITY_LOGS = {
    "qemu-buddy-capacity-free-blocks-serial.log",
    "qemu-buddy-capacity-bitmap-serial.log",
    "qemu-buddy-capacity-prepared-descriptors-serial.log",
    "qemu-buddy-capacity-committed-descriptors-serial.log",
}
APIC_WINDOW = "0xfffffe0000000000"
STACK_WINDOW = "0xfffffe0200000000"
WORKERS = 4
USERS = 1
ENTITIES = 5
QUANTUM = 4
TICK_CAP = 1024
MIN_PREEMPTIONS = 4
YIELDS_TOTAL = 33
SLEEPS_TOTAL = 14
SLEEP_REQUESTED_TOTAL = 192
RESUMES_PLUS_WAIT_BLOCKS = 527
RESUMES_PLUS_WAIT_BLOCKS_ABSENT = 450
CHILDREN = 31
EXITS_TOTAL = 36
HEAP_BLOCKS_PER_WORKER = 16
WORK_UNITS = 6_000_000
# Arena, stacks, tables and init. Device claims are derived from queue sizes.
PRE_DEVICE_FRAMES = 64 + 16 + 5 + 10
INIT_FRAMES = 10
INIT_SLEEP_REQUESTED = 112
INIT_SPIN = 24_000_000
INIT_WRITE_CHECKSUM = "0x4dcbdaaefdc849ad"
CONSOLE_OK = b"ZYROS-CONSOLE-OK\n"
BANNER = b"ZYROS-INIT\n"
# PERF-06 (ADR-103): echo coalesces per line burst.
ECHO_CHUNKS = [b"statux\x08 \x08s\r\n"]
# NV-06/NV-07 operator lines after the NV-03 first line, each
# echoed as one batched line+CRLF message (PERF-06).
OP_LINES = [b"bogus", b"help", b"health", b"status", b"spawn", b"kill",
            b"net status", b"ping 10.0.2.2", b"udp", b"kill net",
            b"ping 10.0.2.2", b"udp", b"read note",
            b"write note hello-zyros", b"read note", b"shutdown"]
OP_ECHO_CHUNKS = [line + b"\r\n" for line in OP_LINES]
UNKNOWN_MSG = b"unknown command\n"
HELP_MSG = b"commands: help health status spawn kill svc net ping udp read write reboot shutdown\n"
STATUS_MSG = b"status: faultsvc=failed oksvc=running oncesvc=stopped netsvc=running killsvc=idle\n"
SPAWN_MSG = b"spawn: exit=42\n"
KILL_MSG = b"kill: status=265 restarted=1\n"
KILL_NET_MSG = b"kill net: status=265 restarted=1\n"
PING_OK_MSG = b"ping: replies=4/4 arp=ok drops=0 timeout=0\n"
PING_ABSENT_MSG = b"ping: replies=0/4 arp=no drops=0 timeout=0\n"
UDP_READY_MSG = b"udp: waiting port=7777 echoes=4\n"
UDP_OK_MSG = b"udp: echoes=4/4 drops=4 timeout=0\n"
UDP_ABSENT_MSG = b"udp: echoes=0/4 drops=0 timeout=0\n"
NET_STATUS_PRESENT_MSG = (b"net: mac=52:54:00:12:34:56 "
                          b"ip=10.0.2.15 gw=10.0.2.2 present=1 link=1\n")
NET_STATUS_ABSENT_MSG = (b"net: mac=00:00:00:00:00:00 "
                         b"ip=10.0.2.15 gw=10.0.2.2 present=0 link=0\n")
HARNESS_MAC_BYTES = bytes([0x52, 0x54, 0x00, 0x12, 0x34, 0x56])
NOTE_EMPTY_MSG = b"note: empty\n"
NOTE_STORED_MSG = b"note: stored\n"
NOTE_MSG = b"note: hello-zyros\n"
NOTE = b"hello-zyros"
CONSOLE_PID = 18
PONG_PID = 19
PING_PID = 20
ELF_PID = 21
HELLO_PID = 22
NET_PID = 28
OP_ELF_PID = 29
WAITER_PID = 30
WAITER2_PID = 31
NET2_PID = 32
ELF_MSG = b"elf-ok\n"
HELLO_MSG = b"rust-ok\n"
# AD-07 proportional claim: tables 4 + stack 4 + data 1 +
# 7 segment pages (text 1 + rodata 3 + data/bss 3).
HELLO_FRAMES = 16
ELF_CHECKSUM = "0x0b54c0427f9e91aa"


def fnv1a64(data):
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return "0x%016x" % value


def msg(tag, seq, extra=b""):
    body = bytes([tag, seq]) + extra
    return body + bytes(8 - len(body))


def expected_ipc(note_at_boot, health_msg, net_present):
    """Per-channel exact (sender, via, payload) send sequence
    and (receiver, sender, payload) recv sequence (NV-03)."""
    sends = {0: [], 1: [], 2: [], 3: []}
    sends[0].append((1, "write", BANNER))
    for chunk in ECHO_CHUNKS:
        sends[0].append((0, "input", chunk))
    sends[0].append((ELF_PID, "write", ELF_MSG))
    sends[0].append((HELLO_PID, "write", HELLO_MSG))
    # NV-06 operator phase: each command line echoes, then
    # init (or the spawned ELF workload) writes its reply.
    # Order follows the scripted command sequence exactly.
    first_read = NOTE_MSG if note_at_boot else NOTE_EMPTY_MSG
    net_status_msg = (NET_STATUS_PRESENT_MSG if net_present
                      else NET_STATUS_ABSENT_MSG)
    ping_msg = PING_OK_MSG if net_present else PING_ABSENT_MSG
    udp_msg = UDP_OK_MSG if net_present else UDP_ABSENT_MSG
    op_replies = [
        [(1, "write", UNKNOWN_MSG)],
        [(1, "write", HELP_MSG)],
        [(1, "write", health_msg)],
        [(1, "write", STATUS_MSG)],
        [(OP_ELF_PID, "write", ELF_MSG), (1, "write", SPAWN_MSG)],
        [(1, "write", KILL_MSG)],
        [(1, "write", net_status_msg)],
        [(1, "write", ping_msg)],
        [(1, "write", UDP_READY_MSG), (1, "write", udp_msg)],
        [(1, "write", KILL_NET_MSG)],
        [(1, "write", ping_msg)],
        [(1, "write", UDP_READY_MSG), (1, "write", udp_msg)],
        [(1, "write", first_read)],
        [(1, "write", NOTE_STORED_MSG)],
        [(1, "write", NOTE_MSG)],
        [],
    ]
    for chunk, replies in zip(OP_ECHO_CHUNKS, op_replies):
        sends[0].append((0, "input", chunk))
        sends[0].extend(replies)
    sends[0].append((1, "write", CONSOLE_OK))
    sends[0].append((1, "send", b"\xff"))
    sends[1].append((PONG_PID, "send", msg(0xA0, 4)))
    sends[1].append((0, "input", b"status"))
    # SVC-01: oksvc heartbeat sends are kernel-consumed
    # (recorded, never queued), so no channel-1 heartbeat
    # IPC records exist.
    # NW-03 netsvc ack (first run) on channel 1.
    sends[1].append((NET_PID, "send",
                     msg(0xD0, NET_PID, bytes([net_present]))))
    # NV-06/NV-08 killsvc acks on channel 1 (two runs).
    sends[1].append((WAITER_PID, "send", msg(0xC0, WAITER_PID)))
    sends[1].append((WAITER2_PID, "send", msg(0xC0, WAITER2_PID)))
    # NW-03/NW-04 net status + ping/udp replies,
    # restart ack, ping/udp again.
    mac = HARNESS_MAC_BYTES if net_present else bytes(6)
    # NET-01: status byte is present | link<<1.
    sends[1].append((NET_PID, "send",
                     bytes([0xE1, net_present * 3]) + mac))
    replies = 4 if net_present else 0
    udp_drops = 4 if net_present else 0
    sends[1].append((NET_PID, "send",
                     msg(0xE2, replies, bytes([net_present, 0]))))
    sends[1].append((NET_PID, "send",
                     msg(0xE3, replies,
                         bytes([net_present, udp_drops]))))
    sends[1].append((NET2_PID, "send",
                     msg(0xD0, NET2_PID, bytes([net_present]))))
    sends[1].append((NET2_PID, "send",
                     msg(0xE2, replies, bytes([net_present, 0]))))
    sends[1].append((NET2_PID, "send",
                     msg(0xE3, replies,
                         bytes([net_present, udp_drops]))))
    for seq in range(4):
        sends[2].append((1, "send", msg(0xF0, seq)))
    for seq in range(16):
        sends[2].append((PING_PID, "send",
                         msg(0x50, seq, bytes([(seq * 3) & 0xFF,
                                               (seq * 5) & 0xFF]))))
    for i in range(32):
        value = (i + 1) * (i + 1)
        sends[2].append((PING_PID, "send",
                         msg(0x60, i, value.to_bytes(2, "little"))))
    for seq in range(16):
        sends[3].append((PONG_PID, "send",
                         msg(0x51, seq, bytes([(seq * 3) & 0xFF,
                                               (seq * 5) & 0xFF]))))
    for batch in range(8):
        total = sum((batch * 4 + j + 1) ** 2 for j in range(4))
        sends[3].append((PONG_PID, "send",
                         msg(0x61, batch, total.to_bytes(2, "little"))))
    # NW-03/NW-04 operator requests to netsvc on
    # channel 3 (status, ping, udp, ping/udp after
    # restart, clean stop).
    ping_req = msg(0xE0, 2, bytes([10, 0, 2, 2]))
    udp_req = msg(0xE0, 4)
    net_requests = [msg(0xE0, 1), ping_req, udp_req,
                    ping_req, udp_req, msg(0xE0, 3)]
    for payload in net_requests:
        sends[3].append((1, "send", payload))
    receivers = {0: CONSOLE_PID, 1: 1, 2: PONG_PID, 3: PING_PID}
    recvs = {
        chan: [(receivers[chan], sender, payload)
               for sender, _via, payload in items]
        for chan, items in sends.items()
    }
    # Channel 3 receiver changes: ping service first, then
    # netsvc runs (28 for status/ping/udp, 32 for
    # ping/udp/stop).
    net_receivers = [NET_PID, NET_PID, NET_PID,
                     NET2_PID, NET2_PID, NET2_PID]
    recvs[3] = recvs[3][:-6] + [
        (receiver, 1, payload)
        for receiver, payload in zip(net_receivers, net_requests)]
    return sends, recvs
SKIP = "[RT-SKIP] class=buddy-capacity retained=1"

BASE = re.compile(
    r"\[RT-BASE\] root=(0x[0-9a-f]{16}) gate_retained=(\d+) "
    r"arena_frames=(\d+) table_frames=(\d+) buddy_free_before=(\d+) "
    r"buddy_alloc_before=(\d+) workers=(\d+) users=(\d+) "
    r"entities=(\d+) quantum=(\d+) tick_cap=(\d+) init_pid=(\d+) "
    r"init_frames=(\d+) apic_window=(0x[0-9a-f]{16}) "
    r"stack_window=(0x[0-9a-f]{16}) mode=validation "
    r"watchdog=bounded if=0"
)
APIC = re.compile(
    r"\[RT-APIC\] window=(0x[0-9a-f]{16}) apic_phys=(0x[0-9a-f]{16}) "
    r"aliases=(\d+) pat_uc_index=(\d+) exact_uc=1 "
    r"calibration_lower=(\d+) calibration_upper=(\d+) "
    r"initial_count=(\d+) pred_min_pm=(\d+) pred_max_pm=(\d+) "
    r"svr=(\d+) tpr=(\d+) lvtt=(\d+) unmasked_lvt=(\d+) "
    r"published=1 retained=1 if=0"
)
INIT_BASE = re.compile(
    r"\[RT-INIT-BASE\] pid=1 root=(0x[0-9a-f]{16}) "
    r"production_root=(0x[0-9a-f]{16}) frames=10 user_leaves=6 "
    r"guard=1 kernel_half_equal=1 retained=1 if=0"
)
LOAD_WORKER = re.compile(
    r"\[RT-LOAD\] id=(\d+) kind=kernel_worker "
    r"stack=(0x[0-9a-f]{16}) guard=1 frames=4 heap_blocks=16"
)
LOAD_INIT = re.compile(
    r"\[RT-LOAD\] id=5 kind=user_process pid=1 "
    r"root=(0x[0-9a-f]{16}) user_leaves=6 guard=1 frames=10 "
    r"kernel_half_equal=1"
)
LIVE = re.compile(
    r"\[RT-LIVE\] lvtt=131136 vector=64 spurious_vector=255 "
    r"syscall_vector=128 quantum=4 workers=4 users=1 entities=5 "
    r"tick_cap=1024 mode=validation watchdog=bounded "
    r"masked_lvt=(\d+) svr_writes=(\d+) "
    r"gates_permanent=1 retained=1"
)
WAKE = re.compile(r"\[RT-WAKE\] seq=(\d+) id=(\d+) source=wake-sequence")
INIT_WRITE = re.compile(
    r"\[RT-INIT-WRITE\] pid=1 len=(\d+) checksum=(0x[0-9a-f]{16})"
)
IPC_SEND = re.compile(
    r"\[RT-IPC-SEND\] pid=(\d+) chan=(\d+) len=(\d+) "
    r"checksum=(0x[0-9a-f]{16}) via=(send|write|input)"
)
IPC_RECV = re.compile(
    r"\[RT-IPC-RECV\] pid=(\d+) chan=(\d+) len=(\d+) "
    r"checksum=(0x[0-9a-f]{16}) sender=(\d+)"
)
CONSOLE_OUT = re.compile(
    r"\[RT-CONSOLE-OUT\] pid=(\d+) len=(\d+) "
    r"checksum=(0x[0-9a-f]{16})"
)
CONSOLE_LINE = re.compile(
    r"\[RT-CONSOLE-LINE\] seq=(\d+) len=(\d+) "
    r"checksum=(0x[0-9a-f]{16}) "
    r"source=(injected|serial|mixed) injected_bytes=(\d+) "
    r"serial_bytes=(\d+)"
)
OP_CMD = re.compile(
    r"\[RT-OP-CMD\] seq=(\d+) cmd=([\w-]+) len=(\d+) "
    r"checksum=(0x[0-9a-f]{16}) result=(\d+|einval)"
)
STORE_BASE = re.compile(
    r"\[RT-STORE-BASE\] pci_device=(\d+) io_base=(0x[0-9a-f]{16}) "
    r"capacity_sectors=(\d+) queue_size=(\d+) dma_frames=(\d+) "
    r"buddy_free_before=(\d+) buddy_free_after=(\d+) slots=(\d+) "
    r"valid_slots=(\d+) corrupt_slots=(\d+) boot_count=(\d+) "
    r"seq=(\d+) note_len=(\d+) note_at_boot=(\d+) "
    r"mount=(fresh|healthy|degraded|corrupt|"
    r"unsupported-version|read-only) "
    r"unsupported_slots=(\d+) "
    r"flush=(virtio|writethrough) retained=1"
)
STORE_READ = re.compile(
    r"\[RT-STORE-READ\] result=(empty|ok) seq=(\d+) "
    r"boot_count=(\d+) note_len=(\d+)"
    r"(?: checksum=(0x[0-9a-f]{16}))?"
)
STORE_WRITE = re.compile(
    r"\[RT-STORE-WRITE\] seq=(\d+) boot_count=(\d+) "
    r"note_len=(\d+) checksum=(0x[0-9a-f]{16}) flushed=1"
)
STORE_FLUSH = re.compile(
    r"\[RT-STORE-FLUSH\] seq=(\d+) boot_count=(\d+) "
    r"class=power-stop"
)
NODE_ID = re.compile(
    r"\[RT-NODE-ID\] id=(0x[0-9a-f]{16}) boot_count=(\d+) "
    r"generated=([01]) persisted=1"
)
HEALTH = re.compile(
    r"\[RT-HEALTH\] id=(0x[0-9a-f]{16}) boot_count=(\d+) "
    r"uptime_ticks=(\d+) sampled_tick=(\d+) age_ticks=0 "
    r"svc=failed/2,running/0,stopped/0,running/0,idle/0 cpu=1 "
    r"ram_frames=(\d+) dev=blk,com1,lapic,net([01])"
)
INIT_EXIT = re.compile(
    r"\[RT-INIT-EXIT\] pid=1 code=0 dispatches=(\d+) "
    r"syscalls=(\d+) yields=(\d+) terminal=clean"
)
SPAWN = re.compile(
    r"\[RT-SPAWN\] pid=(\d+) parent=1 image=(\d+) slot=(\d+) "
    r"root=(0x[0-9a-f]{16}) frames=(\d+) buddy_free_before=(\d+) "
    r"buddy_free_after=(\d+)"
)
CHILD_EXIT = re.compile(
    r"\[RT-CHILD-EXIT\] pid=(\d+) parent=1 code=(\d+) "
    r"status=(\d+) zombie=1"
)
CHILD_KILL = re.compile(
    r"\[RT-CHILD-KILL\] pid=(\d+) parent=1 vector=14 error=5 "
    r"cr2=0xffffffff80000000 status=270 resumed=0 zombie=1"
)
REAP = re.compile(
    r"\[RT-REAP\] pid=(\d+) parent=1 status=(\d+) slot=(\d+) "
    r"frames=(\d+) buddy_free_before=(\d+) buddy_free_after=(\d+)"
)
RESULT_FIELDS = (
    "ticks", "eois", "isr_evidence", "spurious",
    "kernel_worker_ticks", "user_quantum_ticks",
    "user_preempt_ticks", "idle_ticks", "dispatcher_ticks",
    "irq_ticks", "preemptions", "deferred_preemptions",
    "preempt_min", "preempt_max", "worker_preempt_min",
    "dispatches", "switches", "yields", "sleeps", "wakes",
    "wake_sequence", "sleep_requested", "sleep_observed",
    "sleep_min_slack", "sleep_max_slack", "idle_entries",
    "idle_dispatches", "exits", "resumes", "first_runs",
    "queue_max_len", "trans_kk", "trans_ki", "trans_kc", "trans_ik", "trans_ii", "trans_ic", "trans_ck", "trans_ci", "trans_cc", "cr3_user_user_loads",
    "cr3_loads", "idle_cr3_loads",
    "cr3_setup_loads", "cr3_total_loads", "work_total",
    "lock_acquisitions", "lock_releases", "lock_max_depth",
    "heap_allocs", "heap_frees", "heap_live",
    "worker_heap_allocs", "worker_heap_frees",
    "buddy_free_before", "buddy_free_after", "buddy_delta",
    "arena_frames", "stack_frames", "table_frames",
    "init_frames", "guard_pages", "max_watermark",
    "min_headroom", "closure_latched", "masked_lvt",
    "svr_writes", "init_pid", "init_exit_code", "init_faults",
    "init_preemptions", "init_dispatches", "init_syscalls",
    "init_yields", "init_sleeps", "init_wakes",
    "init_sleep_observed", "init_sleep_slack_max",
    "init_write_ok", "init_write_efault", "init_write_einval",
    "init_enosys", "init_getpid", "init_spin", "init_error_mask",
    "spawn_ok", "spawn_enoent", "spawn_eagain", "wait_ok",
    "wait_echild", "wait_blocks", "reaps", "child_exits",
    "child_kills", "child_preemptions", "buddy_child_frames",
    "ipc_blocks", "net_blocks", "ipc_send_ok", "ipc_recv_ok",
    "ipc_kernel_sends", "ipc_send_eagain", "ipc_send_epipe",
    "ipc_send_eperm", "ipc_send_efault", "ipc_send_einval",
    "ipc_recv_efault", "ipc_recv_einval", "init_write_epipe",
    "console_out_msgs", "console_out_bytes",
    "console_line_len", "console_lines", "console_injected_bytes",
    "console_serial_bytes", "console_polls",
    "op_cmds", "op_unknown", "op_kills", "kill_esrch",
    "kill_eperm", "power_shutdown", "power_reboot",
    "elf_loads", "elf_rejects",
    "svc_starts", "svc_restarts", "svc_failed", "svc_stopped",
    "svc_heartbeats", "svc_rejects", "svc_status_queries",
    "store_boot_count", "store_seq", "store_note_len",
    "store_note_at_boot", "store_reads", "store_writes",
    "store_flushes", "store_corrupt_slots", "store_dma_frames",
    "store_requests", "node_health",
    "net_present", "net_tx", "net_rx", "net_drops",
    "net_eperm", "net_status", "net_mac", "net_dma_frames",
)
RESULT = re.compile(
    r"\[RT-RESULT\] terminal=clean "
    + " ".join(rf"{name}=(\d+)" for name in RESULT_FIELDS)
    + r" mode=validation watchdog=bounded"
    + r" node_id=(0x[0-9a-f]{16}) init_root=(0x[0-9a-f]{16}) retained=1 if=0"
)
GATE_ACTIVE = re.compile(
    r"\[GATE-ACTIVE\] active_root=(0x[0-9a-f]{16}) "
    r"active_cr3=(0x[0-9a-f]{16}) old_root_retained=1 "
    r"interrupts_disabled=1"
)


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def check_runtime(serial):
    """Verify one complete NV-01b record set; return evidence."""
    for forbidden in ("[RT-FAIL]", "[RT-SKIP]", "[PANIC]",
                      "[RT-INIT-KILL]", "[RT-INIT-LIVE]",
                      "[RT-IO-TIMEOUT]", "[RT-SVC-STALLED]",
                      "terminal=watchdog"):
        require(forbidden not in serial,
                f"forbidden record {forbidden} in runtime boot")
    for prefix in ("[RT-BASE]", "[RT-APIC]", "[RT-INIT-BASE]",
                   "[RT-STORE-BASE]", "[RT-NODE-ID]", "[RT-HEALTH]",
                   "[RT-NET-BASE]", "[RT-NET-SELFTEST]",
                   "[RT-NET-PROBE]",
                   "[RT-LIVE]", "[RT-INIT-EXIT]",
                   "[RT-RESULT]", "[RT-POWER]",
                   "[RT-STORE-WRITE]", "[RT-STORE-FLUSH]"):
        require(serial.count(prefix) == 1, f"wrong {prefix} count")
    require(serial.count("[RT-INIT-WRITE]") == 19,
            "wrong [RT-INIT-WRITE] count")
    require(serial.count("[RT-IPC-SEND]") == 133, "wrong ipc send count")
    require(serial.count("[RT-IPC-RECV]") == 133, "wrong ipc recv count")
    require(serial.count("[RT-CONSOLE-OUT]") == 39,
            "wrong console out count")
    require(serial.count("[RT-CONSOLE-LINE]") == 17,
            "wrong console line count")
    require(serial.count("[RT-OP-CMD]") == 16, "wrong op-cmd count")
    require(serial.count("[RT-POWER-STOP]") == 6,
            "wrong power-stop count")
    require(serial.count("[RT-LOAD]") == ENTITIES,
            "wrong [RT-LOAD] count")
    require(serial.count("[RT-WAKE]") == WORKERS * 2,
            "wrong [RT-WAKE] count")
    require(serial.count("[RT-SPAWN]") == CHILDREN, "wrong spawn count")
    require(serial.count("[RT-REAP]") == CHILDREN, "wrong reap count")
    require(serial.count("[RT-CHILD-EXIT]") == 23, "wrong child exit count")
    require(serial.count("[RT-ELF-LOAD]") == 6, "wrong elf load count")
    require(serial.count("[RT-ELF-REJECT]") == 2, "wrong elf reject count")
    require(serial.count("[RT-CHILD-KILL]") == 4, "wrong child kill count")
    require(serial.count("[RT-SVC-START]") == 9, "wrong svc start count")
    require(serial.count("[RT-SVC-EXIT]") == 9, "wrong svc exit count")
    require(serial.count("[RT-SVC-HEARTBEAT]") == 1,
            "wrong svc heartbeat count")
    require(serial.count("[RT-SVC-FAILED]") == 2, "wrong svc failed count")
    require(serial.count("[RT-SVC-REJECT]") == 2, "wrong svc reject count")
    require(serial.count("[RT-SVC-STATUS]") == 8, "wrong svc status count")
    require(serial.count("[RT-STORE-READ]") == 2,
            "wrong store-read count")
    require(serial.count("[RT-KILL]") == 4, "wrong kill count")
    require(serial.count("[RT-SVC-CONTROL]") == 2,
            "wrong svc control count")
    require(serial.count("[RT-SVC-STOP-TIMEOUT]") == 1,
            "wrong svc stop-timeout count")
    require(serial.count("[RT-") in (532, 578),
            "unexpected extra [RT- records")

    base = BASE.search(serial)
    apic = APIC.search(serial)
    live = LIVE.search(serial)
    result = RESULT.search(serial)
    gate = GATE_ACTIVE.search(serial)
    wakes = list(WAKE.finditer(serial))
    loads = list(LOAD_WORKER.finditer(serial))
    load_init = LOAD_INIT.search(serial)
    init_base = INIT_BASE.search(serial)
    store_base = STORE_BASE.search(serial)
    node_id_rec = NODE_ID.search(serial)
    health_rec = HEALTH.search(serial)
    init_writes = list(INIT_WRITE.finditer(serial))
    init_write = init_writes[0] if init_writes else None
    init_exit = INIT_EXIT.search(serial)
    for name, match in (("BASE", base), ("APIC", apic), ("LIVE", live),
                        ("INIT-BASE", init_base), ("STORE-BASE", store_base),
                        ("NODE-ID", node_id_rec), ("HEALTH", health_rec),
                        ("LOAD-INIT", load_init),
                        ("INIT-WRITE", init_write), ("INIT-EXIT", init_exit),
                        ("RESULT", result), ("GATE-ACTIVE", gate)):
        require(match is not None, f"malformed or missing {name} record")
    require(len(loads) == WORKERS, "worker [RT-LOAD] records malformed")
    order = [gate.start(), base.start(), apic.start(), init_base.start(),
             store_base.start(), node_id_rec.start(), loads[0].start(),
             load_init.start(),
             live.start(),
             init_write.start(), init_exit.start(), wakes[0].start(),
             result.start()]
    require(order == sorted(order), "runtime records out of order")
    require(result.start() > wakes[-1].start(),
            "RT-RESULT precedes last RT-WAKE")
    # Workers and init are queued together before the single
    # arming: every LOAD precedes LIVE.
    require(load_init.start() < live.start()
            and loads[-1].start() < live.start(),
            "entities not queued before the single arming")

    root = base.group(1)
    require(root == gate.group(1) == gate.group(2),
            "RT-BASE root is not the GATE-ACTIVE production root")
    require(init_base.group(2) == root,
            "init production_root is not the GATE-ACTIVE root")
    require(init_base.group(1) != root
            and int(init_base.group(1), 16) % 4096 == 0,
            "init root must be its own aligned clone root")
    require(load_init.group(1) == init_base.group(1),
            "LOAD init root differs from INIT-BASE root")
    note_at_boot = int(store_base.group(14))
    # FIX-02: demo disk is writable; mount class must
    # agree with the slot counts (fresh iff no valid slot
    # and no corruption, healthy/degraded otherwise).
    mount = store_base.group(15)
    require(int(store_base.group(16)) == 0,
            "demo disk has unsupported-version slots")
    require(mount in ("fresh", "healthy", "degraded"),
            f"demo mount is not writable: {mount}")
    require((mount == "fresh") == (int(store_base.group(9)) == 0),
            "mount class disagrees with valid_slots")
    # NV-08 identity/health: nonzero persistent id, health
    # sampled fresh, console line reconstructed exactly.
    require(int(node_id_rec.group(1), 16) != 0, "node id is zero")
    require(health_rec.group(1) == node_id_rec.group(1),
            "health id differs from node id")
    require(health_rec.group(3) == health_rec.group(4)
            and int(health_rec.group(3)) > 0,
            "health tick stamp not fresh")
    require(int(health_rec.group(5)) > 0, "health ram_frames empty")
    net_present_health = int(health_rec.group(6))
    health_msg = (
        f"health: id={node_id_rec.group(1)[2:]} "
        f"boot={int(health_rec.group(2)):04d} "
        f"up={int(health_rec.group(3)):06d} "
        "svc=fail/2,run/0,stop/0,run/0,idle/0 cpu=1 "
        f"ram={int(health_rec.group(5)):06d} "
        f"dev=blk,com1,lapic,net{net_present_health}\n").encode()
    require(len(health_msg) == 126, "health line length wrong")
    require(f"node: id={node_id_rec.group(1)} "
            f"boot_count={node_id_rec.group(2)}" in serial,
            "boot console identity line missing")
    require(note_at_boot in (0, 1), "store note_at_boot not boolean")
    first_read = NOTE_MSG if note_at_boot else NOTE_EMPTY_MSG
    net_status_msg = (NET_STATUS_PRESENT_MSG if net_present_health
                      else NET_STATUS_ABSENT_MSG)
    ping_msg = PING_OK_MSG if net_present_health else PING_ABSENT_MSG
    udp_msg = UDP_OK_MSG if net_present_health else UDP_ABSENT_MSG
    exp_init_writes = [BANNER, UNKNOWN_MSG, HELP_MSG, health_msg,
                       STATUS_MSG,
                       SPAWN_MSG, KILL_MSG, net_status_msg, ping_msg,
                       UDP_READY_MSG, udp_msg,
                       KILL_NET_MSG, ping_msg,
                       UDP_READY_MSG, udp_msg, first_read,
                       NOTE_STORED_MSG, NOTE_MSG, CONSOLE_OK]
    require(len(init_writes) == len(exp_init_writes)
            and [(int(m.group(1)), m.group(2)) for m in init_writes]
            == [(len(payload), fnv1a64(payload))
                for payload in exp_init_writes]
            and init_writes[0].group(2) == INIT_WRITE_CHECKSUM,
            "init write records mismatch")
    for index, load in enumerate(loads, start=1):
        require(int(load.group(1)) == index, "worker LOAD id out of order")
        expected_stack = int(STACK_WINDOW, 16) + (index - 1) * 20 * 1024 + 4096
        require(int(load.group(2), 16) == expected_stack,
                "worker LOAD stack outside the guarded window slot")

    (gate_retained, arena, table_frames, free_before, alloc_before,
     workers, users, entities, quantum, tick_cap, init_pid,
     base_init_frames) = (int(v) for v in base.groups()[1:13])
    require(base.group(14) == APIC_WINDOW
            and base.group(15) == STACK_WINDOW,
            "runtime windows differ from the reserved windows")
    require(workers == WORKERS and users == USERS
            and entities == ENTITIES and quantum == QUANTUM
            and tick_cap == TICK_CAP, "script geometry mismatch")
    require(arena == 64 and table_frames == 5,
            "arena/table frame geometry mismatch")
    require(init_pid == 1 and base_init_frames == INIT_FRAMES,
            "init geometry mismatch")
    require(alloc_before == gate_retained and gate_retained > 0,
            "Buddy baseline is not exactly the retained gate frames")

    require(apic.group(1) == APIC_WINDOW, "APIC window mismatch")
    require(int(apic.group(2), 16) % 4096 == 0
            and int(apic.group(2), 16) != 0, "APIC page unaligned")
    aliases, pat_uc = int(apic.group(3)), int(apic.group(4))
    require(aliases == 1, "APIC alias count is not exactly one")
    require(0 <= pat_uc < 8, "PAT UC index out of range")
    lower, upper, initial, pred_min, pred_max = (
        int(v) for v in apic.groups()[4:9])
    svr, tpr, lvtt, unmasked = (int(v) for v in apic.groups()[9:13])
    require(0 < lower <= upper and (upper - lower) * 100 <= lower * 3,
            "calibration interval implausible")
    require(100_000 <= initial <= 10_000_000,
            "calibration plan count out of range")
    require(0 < pred_min <= pred_max
            and (pred_max - pred_min) * 100 <= pred_min * 15,
            "prediction span exceeds the ADR-070 cap")
    require(tpr < 0x40, "TPR blocks the timer vector")
    require(not (svr & 0x100) or (svr & 0xff) == 0xff,
            "enabled SVR carries the wrong spurious vector")
    require(lvtt & (1 << 16), "LVTT was not masked at baseline audit")
    require(unmasked <= 5, "unmasked LVT count implausible")

    masked_lvt, svr_writes = int(live.group(1)), int(live.group(2))
    require(masked_lvt == unmasked, "masked LVT count != baseline")
    require(svr_writes == (0 if svr & 0x100 else 1),
            "SVR write count inconsistent with baseline")

    v = dict(zip(RESULT_FIELDS, (int(x) for x in result.groups()[:-2])))
    result_node_id = result.groups()[-2]
    result_init_root = result.groups()[-1]
    require(result_node_id == node_id_rec.group(1)
            and v["node_health"] == 1,
            "result node identity/health mismatch")

    require(0 < v["ticks"] < TICK_CAP, "ticks outside the watchdog cap")
    require(v["eois"] == v["ticks"] and v["isr_evidence"] == v["ticks"],
            "tick/EOI/ISR identity broken")
    require(v["spurious"] == 0, "spurious entries are a classed failure")
    require(v["dispatcher_ticks"] == 0 and v["irq_ticks"] == 0,
            "dispatcher/IRQ tick is a classed failure")
    require(v["ticks"] == v["kernel_worker_ticks"]
            + v["user_quantum_ticks"] + v["user_preempt_ticks"]
            + v["idle_ticks"],
            "tick classification does not sum to ticks")
    require(v["kernel_worker_ticks"] > 0 and v["user_quantum_ticks"] > 0,
            "worker/user tick evidence missing")
    require(v["user_preempt_ticks"]
            == v["init_preemptions"] + v["child_preemptions"],
            "user preempt ticks differ from user preemptions")
    require(v["deferred_preemptions"] <= v["preemptions"],
            "deferred exceeds preemptions")
    require(v["preempt_min"] >= MIN_PREEMPTIONS
            and v["worker_preempt_min"] >= MIN_PREEMPTIONS
            and v["preempt_max"] >= v["preempt_min"],
            "preemption floor not met")
    require(v["dispatches"] == v["preemptions"] + v["yields"]
            + (v["sleeps"] + 1) + v["resumes"] + v["wait_blocks"]
            + v["ipc_blocks"] + v["net_blocks"] + v["exits"]
            - v["op_kills"],
            "dispatch-end identity broken")
    require(v["switches"] == 2 * v["dispatches"],
            "switch identity broken")
    require(v["yields"] == YIELDS_TOTAL, "yield total wrong")
    require(v["sleeps"] == SLEEPS_TOTAL and v["wakes"] == SLEEPS_TOTAL,
            "sleep/wake totals wrong")
    require(v["sleep_requested"] == SLEEP_REQUESTED_TOTAL
            and v["sleep_observed"] >= v["sleep_requested"],
            "sleep requested/observed wrong")
    require(v["sleep_max_slack"] >= v["sleep_min_slack"],
            "sleep slack interval inverted")
    require(v["idle_dispatches"] <= v["idle_entries"],
            "idle dispatch without idle entry")
    require(v["exits"] == EXITS_TOTAL
            and v["resumes"] + v["wait_blocks"] + v["ipc_blocks"]
            + v["net_blocks"]
            == (RESUMES_PLUS_WAIT_BLOCKS if v["net_present"]
                else RESUMES_PLUS_WAIT_BLOCKS_ABSENT)
            and v["net_blocks"] == (26 if v["net_present"] else 0)
            and serial.count("[RT-")
            == (578 if v["net_present"] else 532)
            and v["first_runs"] == EXITS_TOTAL
            and ENTITIES <= v["queue_max_len"] <= 12,
            "exit/resume/first-run/queue totals wrong")
    require(v["spawn_ok"] == CHILDREN and v["spawn_enoent"] == 1
            and v["spawn_eagain"] == 2 and v["wait_ok"] == CHILDREN
            and v["wait_echild"] == 1 and v["reaps"] == CHILDREN
            and v["child_exits"] == 23 and v["child_kills"] == 8
            and v["buddy_child_frames"] == 10,
            "spawn/wait/reap totals wrong")
    require(sum(v[k] for k in ("trans_kk", "trans_ki", "trans_kc",
            "trans_ik", "trans_ii", "trans_ic", "trans_ck",
            "trans_ci", "trans_cc")) == v["dispatches"],
            "root-transition matrix does not sum to dispatches")
    require(v["cr3_loads"] == v["trans_ki"] + v["trans_kc"]
            + v["trans_ik"] + v["trans_ic"] + v["trans_ck"]
            + v["trans_ci"] + v["cr3_user_user_loads"],
            "CR3 loads differ from transition recomputation")
    require(v["idle_cr3_loads"] <= v["idle_entries"]
            and v["cr3_setup_loads"] <= 1 + CHILDREN
            and v["cr3_total_loads"] == v["cr3_loads"]
            + v["idle_cr3_loads"] + v["cr3_setup_loads"],
            "CR3 load accounting broken")
    require(v["work_total"] == WORKERS * WORK_UNITS, "work total wrong")
    require(v["lock_acquisitions"] == v["lock_releases"]
            == 2 * WORKERS * HEAP_BLOCKS_PER_WORKER
            and v["lock_max_depth"] >= 1, "heap lock accounting wrong")
    require(v["heap_allocs"] == v["heap_frees"]
            == WORKERS * HEAP_BLOCKS_PER_WORKER
            and v["heap_live"] == 0, "heap accounting wrong")
    require(v["worker_heap_allocs"] == v["worker_heap_frees"]
            == WORKERS * HEAP_BLOCKS_PER_WORKER,
            "worker heap accounting wrong")
    sys.path.insert(0, str(Path(__file__).parent))
    import check_network
    try:
        store_frames = check_network.queue_frames(int(store_base.group(4))) + 1
        net_present = check_network.check_network(serial, free_before)
    except check_network.CheckError as error:
        raise CheckError(f"device accounting: {error}")
    require(net_present == v["net_present"],
            "net presence differs between records and result")
    require(v["buddy_free_before"] == free_before
            and free_before - v["buddy_free_after"] == v["buddy_delta"]
            == PRE_DEVICE_FRAMES + store_frames + v["net_dma_frames"],
            "Buddy delta is not the exact retained geometry")
    require(v["arena_frames"] == 64 and v["stack_frames"] == 16
            and v["table_frames"] == 5
            and v["init_frames"] == INIT_FRAMES
            and v["guard_pages"] == WORKERS + 1,
            "retained geometry mismatch")
    require(0 < v["max_watermark"] < 16 * 1024 - 256
            and v["min_headroom"] >= 256 + 2048,
            "worker stack watermark/headroom implausible")
    require(v["closure_latched"] in (0, 1), "closure latch not boolean")
    require(v["masked_lvt"] == masked_lvt and v["svr_writes"] == svr_writes,
            "arm evidence differs between LIVE and RESULT")

    require(v["init_pid"] == 1 and v["init_exit_code"] == 0
            and v["init_faults"] == 0, "init terminal evidence not clean")
    require(v["init_preemptions"] >= MIN_PREEMPTIONS,
            "init preemption floor not met")
    require(v["init_dispatches"] == v["init_preemptions"]
            + v["init_yields"] + v["init_sleeps"] + 159 + 1
            and int(init_exit.group(1)) == v["init_dispatches"]
            and int(init_exit.group(2))
            == (559 if v["net_present"] else 482)
            and int(init_exit.group(3)) == v["init_yields"],
            "init dispatch identity or exit record mismatch")
    require(v["init_syscalls"] == 167 and v["init_yields"] == 1
            and v["init_sleeps"] == 6 and v["init_wakes"] == 6
            and v["init_sleep_observed"] >= INIT_SLEEP_REQUESTED,
            "init sleep/yield evidence wrong")
    require(v["init_write_ok"] == 19 and v["init_write_efault"] == 1
            and v["init_write_epipe"] == 1
            and v["init_write_einval"] == 0 and v["init_enosys"] == 1
            and v["init_getpid"] == 1 and v["init_spin"] == INIT_SPIN
            and v["init_error_mask"] == 0x3,
            "init syscall script evidence wrong")
    require(result_init_root == init_base.group(1),
            "RESULT init_root differs from INIT-BASE root")

    spawns = list(SPAWN.finditer(serial))
    reaps = list(REAP.finditer(serial))
    child_exits = list(CHILD_EXIT.finditer(serial))
    child_kills = list(CHILD_KILL.finditer(serial))
    require(len(spawns) == CHILDREN and len(reaps) == CHILDREN
            and len(child_exits) == 23 and len(child_kills) == 4,
            "malformed spawn/reap/child records")
    require([int(m.group(1)) for m in spawns] == list(range(2, 33)),
            "spawn pids not monotonic 2..32")
    require([int(m.group(2)) for m in spawns]
            == [1] * 8 + [2] + [1] * 7 + [3, 5, 4, 6, 11]
            + [2, 2, 2, 8, 1, 10] + [6, 9, 9, 10],
            "spawn image sequence wrong")
    require([int(m.group(1)) for m in reaps]
            == list(range(2, 18)) + [PING_PID, PONG_PID, ELF_PID,
                                     HELLO_PID, 23, 24, 25, 27,
                                     OP_ELF_PID, WAITER_PID, WAITER2_PID,
                                     NET_PID, NET2_PID, 26, CONSOLE_PID],
            "reap pids not in wait order")
    require([int(m.group(2)) for m in reaps]
            == [7] * 8 + [270] + [7] * 7 + [21, 22, 42, 43]
            + [270, 270, 270, 7, 42, 265, 265, 265, 0, 265, 0],
            "reap status sequence wrong")
    require([int(m.group(1)) for m in child_kills] == [10, 23, 24, 25],
            "fault children are not pids 10/23/24/25")
    exit_by_pid = {int(m.group(1)): (int(m.group(2)), int(m.group(3)))
                   for m in child_exits}
    require(len(exit_by_pid) == 23
            and all(exit_by_pid[pid] == (7, 7)
                    for pid in list(range(2, 10)) + list(range(11, 18)))
            and exit_by_pid[PING_PID] == (21, 21)
            and exit_by_pid[PONG_PID] == (22, 22)
            and exit_by_pid[ELF_PID] == (42, 42)
            and exit_by_pid[HELLO_PID] == (43, 43)
            and 26 not in exit_by_pid
            and exit_by_pid[27] == (7, 7)
            and exit_by_pid[OP_ELF_PID] == (42, 42)
            and WAITER_PID not in exit_by_pid
            and WAITER2_PID not in exit_by_pid
            and NET_PID not in exit_by_pid
            and exit_by_pid[NET2_PID] == (0, 0)
            and exit_by_pid[CONSOLE_PID] == (0, 0),
            "child exit records wrong")
    baseline_free = free_before - v["buddy_delta"]
    spawn_by_pid = {int(m.group(1)): m for m in spawns}
    reap_by_pid = {int(m.group(1)): m for m in reaps}
    for pid, spawn in spawn_by_pid.items():
        reap = reap_by_pid[pid]
        require(int(spawn.group(3)) == int(reap.group(3)),
                "reap slot differs from spawn slot")
        # NET-01: Rust netsvc (pids 28/32) claims 13
        # frames (4 tables + 4 stack + 1 data + 4 ELF
        # segment pages), oksvc 11, hello 16, blobs 10.
        expected_frames = (HELLO_FRAMES if pid == HELLO_PID
                           else 11 if pid == 26
                           else 13 if pid in (NET_PID, NET2_PID)
                           else 10)
        require(int(spawn.group(5)) == expected_frames
                and int(reap.group(4)) == expected_frames
                and int(spawn.group(6)) - int(spawn.group(7))
                == expected_frames
                and int(reap.group(6)) - int(reap.group(5))
                == expected_frames,
                "child frame claim/free is not proportional")
    for cycle in range(8):
        require(int(spawns[cycle].group(6)) == baseline_free
                and int(reaps[cycle].group(6)) == baseline_free,
                "spawn cycle Buddy delta does not return to baseline")
    require(int(spawn_by_pid[CONSOLE_PID].group(6)) == baseline_free
            and int(reap_by_pid[CONSOLE_PID].group(6)) == baseline_free,
            "console spawn/reap Buddy delta does not return to baseline")
    require(int(reaps[-1].group(6)) == baseline_free,
            "final reap does not return Buddy to baseline")
    require(all(m.start() < init_exit.start() for m in spawns + reaps),
            "spawn/reap records after init exit")

    # NV-03 IPC replay: exact per-channel FIFO sequences.
    exp_sends, exp_recvs = expected_ipc(note_at_boot, health_msg,
                                        v["net_present"])
    got_sends = {0: [], 1: [], 2: [], 3: []}
    for m in IPC_SEND.finditer(serial):
        got_sends[int(m.group(2))].append(
            (int(m.group(1)), m.group(5), int(m.group(3)), m.group(4)))
    got_recvs = {0: [], 1: [], 2: [], 3: []}
    for m in IPC_RECV.finditer(serial):
        got_recvs[int(m.group(2))].append(
            (int(m.group(1)), int(m.group(5)), int(m.group(3)),
             m.group(4)))
    for chan in range(4):
        require(got_sends[chan] == [
            (pid, via, len(payload), fnv1a64(payload))
            for pid, via, payload in exp_sends[chan]],
            f"ipc send sequence wrong on channel {chan}")
        require(got_recvs[chan] == [
            (pid, sender, len(payload), fnv1a64(payload))
            for pid, sender, payload in exp_recvs[chan]],
            f"ipc recv sequence wrong on channel {chan}")
    require(v["ipc_send_ok"] == 93 and v["ipc_recv_ok"] == 133
            and v["ipc_kernel_sends"] == 18
            and v["ipc_send_eagain"] == 1
            and v["ipc_send_epipe"] == 1
            and v["ipc_send_eperm"] == 1
            and v["ipc_send_efault"] == 1
            and v["ipc_send_einval"] == 2
            and v["ipc_recv_efault"] == 1
            and v["ipc_recv_einval"] == 1,
            "ipc totals wrong")
    console_out = list(CONSOLE_OUT.finditer(serial))
    # Every channel-0 message except the 0xff shutdown
    # message is written out by the console service.
    exp_out = [payload for _pid, _via, payload in exp_sends[0][:-1]]
    require([(int(m.group(1)), int(m.group(2)), m.group(3))
             for m in console_out]
            == [(CONSOLE_PID, len(payload), fnv1a64(payload))
                for payload in exp_out],
            "console out sequence wrong")
    require(v["console_out_msgs"] == 39
            and v["console_out_bytes"] == sum(len(p) for p in exp_out)
            and v["console_out_bytes"] == (943 if note_at_boot else 937)
            and v["console_line_len"] == 8
            and v["console_lines"] == 17
            and v["console_injected_bytes"] == 153
            and v["console_serial_bytes"] == 0
            and v["console_polls"] > 0,
            "console totals wrong")
    lines = list(CONSOLE_LINE.finditer(serial))
    exp_lines = [b"status"] + OP_LINES
    exp_injected = [9, 15, 20, 27, 34, 40, 45, 56, 70, 74, 83,
                    97, 101, 111, 134, 144, 153]
    require([(int(m.group(1)), int(m.group(2)), m.group(3),
              m.group(4), int(m.group(5)), int(m.group(6)))
             for m in lines]
            == [(seq, len(payload), fnv1a64(payload), "injected",
                 injected, 0)
                for seq, (payload, injected) in enumerate(
                    zip(exp_lines, exp_injected), start=1)],
            "console line records wrong")
    # Real bytes out through the console service.
    require("ZYROS-INIT\n" in serial and "ZYROS-CONSOLE-OK\n" in serial
            and "elf-ok\n" in serial and "rust-ok\n" in serial
            and UNKNOWN_MSG.decode() in serial
            and HELP_MSG.decode() in serial
            and STATUS_MSG.decode() in serial
            and SPAWN_MSG.decode() in serial
            and KILL_MSG.decode() in serial
            and KILL_NET_MSG.decode() in serial
            and ping_msg.decode() in serial
            and UDP_READY_MSG.decode() in serial
            and udp_msg.decode() in serial
            and net_status_msg.decode() in serial
            and health_msg.decode() in serial
            and NOTE_STORED_MSG.decode() in serial
            and NOTE_MSG.decode() in serial
            and (NOTE_EMPTY_MSG.decode() in serial) == (not note_at_boot),
            "console raw output missing")

    # NV-04/AD-07 ELF loader replay: exact load/reject
    # records and result totals; rejected spawns claimed no
    # frames (Buddy before/after of each ELF spawn/reap
    # pair is the console-held baseline minus its claim).
    for elf_pid in (ELF_PID, OP_ELF_PID):
        require(
            f"[RT-ELF-LOAD] pid={elf_pid} image=6 "
            "entry=0x00000000004000b0 "
            f"segments=2 filesz=338 memsz=387 checksum={ELF_CHECKSUM} "
            "pages=2 frames=10" in serial,
            "elf load record wrong")
    # The Rust hello image is compiler-built, so its exact
    # filesz/memsz/checksum are not pinned; its entry,
    # segment count, page count and proportional frame
    # claim are, and memsz must fit the 32 KiB quota.
    hello_load = re.search(
        rf"\[RT-ELF-LOAD\] pid={HELLO_PID} image=11 "
        r"entry=0x0000000000410000 segments=3 filesz=(\d+) "
        r"memsz=(\d+) checksum=0x[0-9a-f]{16} pages=7 "
        rf"frames={HELLO_FRAMES}", serial)
    require(hello_load is not None
            and 0 < int(hello_load.group(1)) <= 65536
            and 0 < int(hello_load.group(2)) <= 32768,
            "hello elf load record wrong")
    require("[RT-ELF-REJECT] image=7 class=wx errno=22 frames=0"
            in serial, "elf reject record wrong")
    require("[RT-ELF-REJECT] image=12 class=quota errno=12 frames=0"
            in serial, "elf quota reject record wrong")
    require(v["elf_loads"] == 6 and v["elf_rejects"] == 2,
            "elf totals wrong")
    # PERF-10/SVC-01: oksvc is a Rust ELF (image 8),
    # loaded once (production heartbeat service, stopped
    # at shutdown); compiler-built, so only entry,
    # segments, pages and frame claim are pinned.
    require(len(re.findall(
        r"\[RT-ELF-LOAD\] pid=26 image=8 "
        r"entry=0x0000000000410000 segments=2 filesz=\d+ "
        r"memsz=\d+ checksum=0x[0-9a-f]{16} pages=2 frames=11",
        serial)) == 1, "oksvc elf load records wrong")
    # NET-01: netsvc is a Rust ELF (image 10), loaded
    # twice (start + restart); compiler-built, so only
    # segment count, pages and frame claim are pinned.
    for net_pid in (NET_PID, NET2_PID):
        require(len(re.findall(
            rf"\[RT-ELF-LOAD\] pid={net_pid} image=10 "
            r"entry=0x[0-9a-f]{16} segments=3 filesz=\d+ "
            r"memsz=\d+ checksum=0x[0-9a-f]{16} pages=4 "
            r"frames=13", serial)) == 1,
            "netsvc elf load records wrong")
    require(int(spawn_by_pid[ELF_PID].group(6)) == baseline_free - 10
            and int(reap_by_pid[ELF_PID].group(6))
            == baseline_free - 10,
            "elf spawn/reap Buddy delta wrong")
    require(int(spawn_by_pid[HELLO_PID].group(6)) == baseline_free - 10
            and int(reap_by_pid[HELLO_PID].group(6))
            == baseline_free - 10,
            "hello spawn/reap Buddy delta wrong")
    require(serial.index("[RT-ELF-REJECT]")
            < serial.index("[RT-ELF-LOAD]"),
            "elf reject must precede elf load")

    # NV-05 supervision replay: exact start/exit/heartbeat/
    # failed/reject/status sequences; restarts land within a
    # bounded tick window after the backoff ready tick, and
    # the node stays up after faultsvc is marked failed
    # (oksvc/oncesvc/status/console shutdown all follow).
    svc_starts = re.findall(
        r"\[RT-SVC-START\] svc=(\d+) name=(\w+) image=(\d+) "
        r"pid=(\d+) start=(\d+) restart=(\d+) policy=([\w-]+) "
        r"max_restarts=(\d+) backoff_ticks=(\d+) "
        r"health=([\w-]+) tick=(\d+) "
        r"max_backoff_ticks=(\d+) stop_timeout_ticks=(\d+)",
        serial)
    require([(int(a), b, int(c), int(d), int(e), int(f), g, int(h),
              int(i), j, int(l), int(m))
             for a, b, c, d, e, f, g, h, i, j, _k, l, m
             in svc_starts]
            == [(1, "faultsvc", 2, 23, 1, 0, "on-failure", 2, 4,
                 "exit-watch", 32, 64),
                (1, "faultsvc", 2, 24, 2, 1, "on-failure", 2, 4,
                 "exit-watch", 32, 64),
                (1, "faultsvc", 2, 25, 3, 2, "on-failure", 2, 4,
                 "exit-watch", 32, 64),
                (2, "oksvc", 8, 26, 1, 0, "on-failure", 3, 2,
                 "heartbeat", 16, 64),
                (3, "oncesvc", 1, 27, 1, 0, "never", 0, 0,
                 "exit-watch", 0, 64),
                (4, "netsvc", 10, 28, 1, 0, "on-failure", 1, 2,
                 "exit-watch", 16, 64),
                (5, "killsvc", 9, 30, 1, 0, "on-failure", 1, 2,
                 "exit-watch", 16, 64),
                (5, "killsvc", 9, 31, 2, 1, "on-failure", 1, 2,
                 "exit-watch", 16, 64),
                (4, "netsvc", 10, 32, 2, 1, "on-failure", 1, 2,
                 "exit-watch", 16, 64)],
            "svc start sequence wrong")
    svc_exits = re.findall(
        r"\[RT-SVC-EXIT\] svc=(\d+) name=(\w+) pid=(\d+) "
        r"status=(\d+) class=(\w+) action=(\w+) restarts=(\d+) "
        r"ready_tick=(\d+)", serial)
    require([(int(a), int(c), int(d), e, f, int(g))
             for a, _b, c, d, e, f, g, _h in svc_exits]
            == [(1, 23, 270, "failure", "restart", 0),
                (1, 24, 270, "failure", "restart", 1),
                (1, 25, 270, "failure", "failed", 2),
                (3, 27, 7, "failure", "stopped", 0),
                (5, 30, 265, "failure", "restart", 0),
                (5, 31, 265, "failure", "failed", 1),
                (4, 28, 265, "failure", "restart", 0),
                (4, 32, 0, "success", "stopped", 1),
                (2, 26, 265, "success", "stopped", 0)],
            "svc exit sequence wrong")
    # Backoff honoured and restart bounded: each restart start
    # tick is at/after the previous exit ready_tick and within
    # 64 ticks of it (observed 1; bound is a watchdog, not a
    # timing claim).
    start_ticks = [int(row[10]) for row in svc_starts]
    ready_ticks = [int(row[7]) for row in svc_exits]
    for start_idx, exit_idx in ((1, 0), (2, 1), (7, 4), (8, 6)):
        require(ready_ticks[exit_idx] <= start_ticks[start_idx]
                <= ready_ticks[exit_idx] + 64,
                "svc restart outside bounded backoff window")
    require("[RT-SVC-FAILED] svc=1 name=faultsvc starts=3 "
            "restarts=2 class=budget-exhausted node=up" in serial
            and "[RT-SVC-FAILED] svc=5 name=killsvc starts=2 "
            "restarts=1 class=budget-exhausted node=up" in serial,
            "svc failed record wrong")
    require("[RT-SVC-REJECT] svc=1 name=faultsvc "
            "class=budget-exhausted errno=11 frames=0" in serial
            and "[RT-SVC-REJECT] svc=3 name=oncesvc "
            "class=policy-never errno=1 frames=0" in serial,
            "svc reject records wrong")
    require("[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=26 count=1"
            in serial,
            "svc heartbeat records wrong")
    # SVC-01 shutdown: netsvc clean stop then oksvc
    # stop-deadline escalation, in shutdown order.
    require("[RT-SVC-CONTROL] svc=4 name=netsvc op=stop "
            "state=stopping desired=stopped result=ok" in serial
            and "[RT-SVC-CONTROL] svc=2 name=oksvc op=stop "
            "state=stopping desired=stopped result=ok" in serial
            and "[RT-SVC-STOP-TIMEOUT] svc=2 name=oksvc pid=26 "
            "timeout_ticks=64 class=stop-timeout action=kill"
            in serial
            and "[RT-KILL] pid=26 parent=1 signal=9 status=265 "
            "mode=stop-timeout zombie=1" in serial
            and serial.index("[RT-SVC-CONTROL] svc=4")
            < serial.index("[RT-SVC-CONTROL] svc=2")
            < serial.index("[RT-SVC-STOP-TIMEOUT]")
            < serial.index("[RT-POWER]"),
            "svc shutdown stop/escalation records wrong")
    for status_record in (
            "[RT-SVC-STATUS] svc=1 name=faultsvc state=failed "
            "starts=3 restarts=2 heartbeats=0 last_status=270",
            "[RT-SVC-STATUS] svc=2 name=oksvc state=running "
            "starts=1 restarts=0 heartbeats=1 last_status=0",
            "[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped "
            "starts=1 restarts=0 heartbeats=0 last_status=7",
            "[RT-SVC-STATUS] svc=4 name=netsvc state=running "
            "starts=1 restarts=0 heartbeats=0 last_status=0"):
        # Once in the NV-05 phase, once for operator `status`.
        require(serial.count(status_record) == 2,
                "svc status records wrong")
    require(v["svc_starts"] == 9 and v["svc_restarts"] == 4
            and v["svc_failed"] == 2 and v["svc_stopped"] == 3
            and v["svc_heartbeats"] == 1 and v["svc_rejects"] == 2
            and v["svc_status_queries"] == 8,
            "svc result totals wrong")
    require(serial.index("[RT-SVC-FAILED]")
            < serial.index("[RT-SVC-START] svc=2")
            < serial.index("[RT-INIT-EXIT]"),
            "node did not stay up after svc failure")

    # NV-06 operator replay: exact command sequence, kill
    # record, power request and reverse-order service stop
    # before the console reap and init exit. The boot only
    # terminates because the shutdown command arrives.
    op_cmds = list(OP_CMD.finditer(serial))
    require([(int(m.group(1)), m.group(2), int(m.group(3)),
              m.group(4), m.group(5)) for m in op_cmds]
            == [(1, "unknown", 5, fnv1a64(b"bogus"), "einval"),
                (2, "help", 4, fnv1a64(b"help"), "1"),
                (3, "health", 6, fnv1a64(b"health"), "9"),
                (4, "status", 6, fnv1a64(b"status"), "2"),
                (5, "spawn", 5, fnv1a64(b"spawn"), "3"),
                (6, "kill", 4, fnv1a64(b"kill"), "4"),
                (7, "net-status", 10, fnv1a64(b"net status"), "10"),
                (8, "ping", 13, fnv1a64(b"ping 10.0.2.2"), "11"),
                (9, "udp", 3, fnv1a64(b"udp"), "13"),
                (10, "kill-net", 8, fnv1a64(b"kill net"), "12"),
                (11, "ping", 13, fnv1a64(b"ping 10.0.2.2"), "11"),
                (12, "udp", 3, fnv1a64(b"udp"), "13"),
                (13, "read-note", 9, fnv1a64(b"read note"), "8"),
                (14, "write-note", 22,
                 fnv1a64(b"write note hello-zyros"), "7"),
                (15, "read-note", 9, fnv1a64(b"read note"), "8"),
                (16, "shutdown", 8, fnv1a64(b"shutdown"), "6")],
            "operator command sequence wrong")
    require(f"[RT-KILL] pid={WAITER_PID} parent=1 signal=9 "
            "status=265 mode=" in serial
            and f"[RT-KILL] pid={WAITER2_PID} parent=1 signal=9 "
            "status=265 mode=" in serial
            and f"[RT-KILL] pid={NET_PID} parent=1 signal=9 "
            "status=265 mode=" in serial
            and ("mode=immediate zombie=1" in serial
                 or "mode=deferred zombie=1" in serial),
            "operator kill record wrong")
    require("[RT-POWER] request=shutdown mechanism=debug-exit "
            "port=0x501 deferred=finalize" in serial,
            "power request record wrong")
    power_stops = re.findall(
        r"\[RT-POWER-STOP\] step=(\d+) svc=(\d+) name=(\w+) "
        r"(?:state=(\w+)|pid=(\d+) state=(\w+)) class=([\w-]+)",
        serial)
    require([(int(a), int(b), c, g) for a, b, c, _d, _e, _f, g
             in power_stops]
            == [(1, 5, "killsvc", "already-terminal"),
                (2, 4, "netsvc", "already-terminal"),
                (3, 3, "oncesvc", "already-terminal"),
                (4, 2, "oksvc", "already-terminal"),
                (5, 1, "faultsvc", "already-terminal"),
                (7, 0, "console", "stop-next")],
            "power stop order wrong")
    require(v["op_cmds"] == 16 and v["op_unknown"] == 1
            and v["op_kills"] == 4 and v["kill_esrch"] == 1
            and v["kill_eperm"] == 1
            and v["power_shutdown"] == 1
            and v["power_reboot"] == 0,
            "operator result totals wrong")
    require(serial.index("[RT-OP-CMD] seq=16")
            < serial.index("[RT-POWER]")
            < serial.index("[RT-POWER-STOP] step=7")
            < serial.index(f"[RT-REAP] pid={CONSOLE_PID}")
            < serial.index("[RT-INIT-EXIT]"),
            "shutdown sequence out of order")


    # NV-07 storage replay: PCI/legacy-virtio base record with
    # exact DMA Buddy accounting, mount scan, boot-counter
    # append, read/write/read note sequence with checksums,
    # and the power-stop flush. Sequence/boot relations hold
    # for a fresh disk (boot 1), a reused disk (boot N) and a
    # torn-write recovery boot (corrupt newest slot ignored,
    # last-good sequence lagging by the torn append).
    (pci_device, io_base, capacity, queue_size, dma_frames,
     store_free_before, store_free_after, slots, valid_slots,
     corrupt_slots, base_boot, base_seq, base_note_len,
     _note_at_boot, _mount, _unsupported, flush_kind) = store_base.groups()
    require(int(io_base, 16) != 0 and int(io_base, 16) % 4 == 0,
            "store io_base invalid")
    require(int(capacity) >= 16 and int(dma_frames) == store_frames and int(slots) == 16,
            "store geometry wrong")
    require(int(store_free_before) == free_before - PRE_DEVICE_FRAMES
            and int(store_free_before) - int(store_free_after) == store_frames,
            "store DMA Buddy accounting wrong")
    require(int(valid_slots) + int(corrupt_slots) <= 16,
            "store slot scan exceeds slot count")
    require(v["store_boot_count"] == int(base_boot)
            and v["store_seq"] == int(base_seq) + 1
            and v["store_note_at_boot"] == note_at_boot
            and v["store_corrupt_slots"] == int(corrupt_slots)
            and v["store_dma_frames"] == store_frames
            and v["store_reads"] == 2 and v["store_writes"] == 1
            and v["store_flushes"] == 3 and v["store_requests"] == 21
            and v["store_note_len"] == len(NOTE),
            "store result totals wrong")
    require(int(base_boot) >= 1
            and int(base_boot) < v["store_seq"] <= 2 * int(base_boot)
            and int(base_note_len) == (len(NOTE) if note_at_boot else 0),
            "store boot/seq relation wrong")
    if not note_at_boot:
        require(int(base_boot) == 1 or int(corrupt_slots) > 0,
                "note absent without fresh disk or corruption")
    store_reads = list(STORE_READ.finditer(serial))
    store_write = STORE_WRITE.search(serial)
    store_flush = STORE_FLUSH.search(serial)
    require(store_write is not None and store_flush is not None
            and len(store_reads) == 2, "store records malformed")
    first, second = store_reads
    if note_at_boot:
        require(first.group(1) == "ok"
                and int(first.group(2)) == int(base_seq)
                and int(first.group(4)) == len(NOTE)
                and first.group(5) == fnv1a64(NOTE),
                "first store read must return the persisted note")
    else:
        require(first.group(1) == "empty"
                and int(first.group(2)) == int(base_seq)
                and int(first.group(4)) == 0,
                "first store read must be empty on a fresh disk")
    require(int(store_write.group(1)) == v["store_seq"]
            and int(store_write.group(2)) == v["store_boot_count"]
            and int(store_write.group(3)) == len(NOTE)
            and store_write.group(4) == fnv1a64(NOTE),
            "store write record wrong")
    require(second.group(1) == "ok"
            and int(second.group(2)) == v["store_seq"]
            and int(second.group(4)) == len(NOTE)
            and second.group(5) == fnv1a64(NOTE),
            "second store read record wrong")
    require(int(store_flush.group(1)) == v["store_seq"]
            and int(store_flush.group(2)) == v["store_boot_count"],
            "store flush record wrong")
    require(store_base.start() < first.start() < store_write.start()
            < second.start() < store_flush.start()
            < serial.index("[RT-REAP] pid=%d" % CONSOLE_PID),
            "store records out of order")

    wake_ids = []
    for index, match in enumerate(wakes, start=1):
        require(int(match.group(1)) == index, "RT-WAKE seq out of order")
        wake_ids.append(int(match.group(2)))
    require(all(1 <= i <= WORKERS for i in wake_ids),
            "RT-WAKE id out of range")
    require(all(wake_ids.count(i) == 2 for i in range(1, WORKERS + 1)),
            "per-worker wake count wrong")
    require(int("".join(str(i) for i in wake_ids)) == v["wake_sequence"],
            "RT-WAKE records differ from wake_sequence")

    return {
        "root": root,
        "ticks": v["ticks"],
        "preemptions": v["preemptions"],
        "deferred": v["deferred_preemptions"],
        "idle_ticks": v["idle_ticks"],
        "perf": check_perf(serial, "validation", v),
        "buddy_delta": v["buddy_delta"],
        "initial_count": initial,
        "dispatches": v["dispatches"],
        "init_preemptions": v["init_preemptions"],
        "store_boot_count": v["store_boot_count"],
        "store_seq": v["store_seq"],
        "store_note_at_boot": v["store_note_at_boot"],
        "store_corrupt_slots": v["store_corrupt_slots"],
        "node_id": node_id_rec.group(1),
        "node_generated": int(node_id_rec.group(3)),
        "net_present": net_present,
    }



PERF = re.compile(
    r"\[RT-PERF\] mode=(\w+) console_tick=(\d+) "
    r"console_dispatches=(\d+) console_trace_bytes=(\d+) "
    r"trace_bytes=(\d+) dispatches=(\d+) ticks=(\d+) "
    r"log_suppressed_records=(\d+) log_suppressed_bytes=(\d+) "
    r"log_ring_drains=(\d+) io_timeouts=(\d+) "
    r"io_last_success_tick=(\d+) "
    r"console_echo_batches=(\d+) console_echo_bytes=(\d+) "
    r"ipc_wake_coalesced=(\d+) sched_wake_scan_skips=(\d+) "
    r"spawn_frames=(\d+) spawn_zero_bytes=(\d+) "
    r"spawn_zero_skipped_bytes=(\d+) frames_freed=(\d+) "
    r"child_frames_max=(\d+) net_rx_polls=(\d+) "
    r"net_rx_harvested=(\d+) net_rx_batches=(\d+) "
    r"net_rx_held_max=(\d+) net_rx_isr_reads=(\d+) "
    r"net_rx_notifies=(\d+) tx_reap_skips=(\d+) "
    r"quota_cpu_ticks=(\d+) quota_cpu_throttled_skips=(\d+) "
    r"quota_cpu_throttle_idles=(\d+) quota_ipc_rejects=(\d+) "
    r"quota_storage_rejects=(\d+) quota_net_tx_rejects=(\d+) "
    r"quota_net_rx_drops=(\d+) quota_child_rejects=(\d+) "
    r"quota_log_drops=(\d+) net_rx_ring_drops=(\d+) "
    r"net_rx_queued=(\d+) net_tx_full_drops=(\d+) "
    r"net_tx_link_drops=(\d+) net_link_up=(\d+) "
    r"net_link_transitions=(\d+)")

PHASE = re.compile(
    r"\[RT-PHASE\] mode=(\w+) console_tick=(\d+) "
    r"net_first_rx_tick=(\d+) store_write_tick=(\d+) "
    r"shutdown_tick=(\d+) console_ticks=(\d+) "
    r"net_ticks=(\d+) store_ticks=(\d+) "
    r"shutdown_ticks=(\d+) console_over_budget=(\d+) "
    r"net_over_budget=(\d+) store_over_budget=(\d+) "
    r"shutdown_over_budget=(\d+) net_present=(\d+) "
    r"net_wait_ticks=(\d+) ticks=(\d+) "
    r"kernel_ticks=(\d+)")

# PERF-05 validation phase budgets (ADR-102); they sum
# to the 1024-tick cap. Over-budget is recorded only:
# the checker pins the flag arithmetic, never requires
# zero, so budgets cannot become a flake source.
PHASE_BUDGETS = (512, 160, 160, 192)


def check_phase(serial, mode, fields, console_tick):
    """PERF-05 phase record: exactly one, consistent.

    Milestone ticks are monotonic in validation-script
    order (console, first net rx, store write, shutdown;
    absent milestones keep tick 0). Operationally the
    first frame may precede the first prompt, so only
    console <= shutdown and present milestones <=
    shutdown are pinned there. net_wait_ticks is exact
    net_recv park time; kernel_ticks separates it from
    total ticks.
    """
    require(serial.count("[RT-PHASE]") == 1,
            f"{mode} log must carry exactly one [RT-PHASE]")
    match = PHASE.search(serial)
    require(match is not None, f"{mode} [RT-PHASE] record malformed")
    require(match.group(1) == mode,
            f"[RT-PHASE] mode {match.group(1)} != {mode}")
    values = [int(x) for x in match.groups()[1:]]
    phase_ticks, durations, over = values[:4], values[4:8], values[8:12]
    net_present, net_wait, ticks, kernel_ticks = values[12:]
    require(ticks == fields["ticks"],
            f"{mode} [RT-PHASE] ticks differ from [RT-RESULT]")
    require(phase_ticks[0] == console_tick,
            f"{mode} [RT-PHASE] console tick differs from [RT-PERF]")
    require(net_wait <= ticks and kernel_ticks == ticks - net_wait,
            f"{mode} [RT-PHASE] kernel/net-wait split broken")
    require(serial.index("[RT-PHASE]") < serial.index("[RT-RESULT]"),
            f"{mode} [RT-PHASE] must precede [RT-RESULT]")
    if "net_present" in fields:
        require(net_present == fields["net_present"],
                f"{mode} [RT-PHASE] net_present differs from [RT-RESULT]")
    for tick, duration, flag, budget in zip(
            phase_ticks, durations, over, PHASE_BUDGETS):
        require(tick <= ticks and duration <= ticks,
                f"{mode} [RT-PHASE] milestone past total ticks")
        if tick == 0:
            require(duration == 0 and flag == 0,
                    f"{mode} [RT-PHASE] absent milestone not zeroed")
        else:
            require(flag == (1 if duration > budget else 0),
                    f"{mode} [RT-PHASE] over-budget flag wrong")
    if net_present == 0:
        require(phase_ticks[1] == 0 and net_wait == 0,
                f"{mode} [RT-PHASE] net phase without a NIC")
    if mode == "validation":
        present = [tick for tick in phase_ticks if tick != 0]
        require(present == sorted(present)
                and phase_ticks[0] > 0 and phase_ticks[2] > 0
                and phase_ticks[3] > 0,
                "validation [RT-PHASE] milestones not monotonic")
        previous = 0
        for tick, duration in zip(phase_ticks, durations):
            if tick != 0:
                require(duration == tick - previous,
                        "validation [RT-PHASE] segment duration wrong")
                previous = tick
        require(sum(durations) == phase_ticks[3],
                "validation [RT-PHASE] segments do not sum "
                "to the shutdown tick")
    else:
        require(0 < phase_ticks[0] <= phase_ticks[3] <= ticks,
                f"{mode} [RT-PHASE] console/shutdown order broken")
        for tick in phase_ticks[1:3]:
            require(tick == 0 or tick <= phase_ticks[3],
                    f"{mode} [RT-PHASE] milestone after shutdown")
        if phase_ticks[2] != 0:
            require(phase_ticks[0] <= phase_ticks[2],
                    f"{mode} [RT-PHASE] store write before console")
    return {"phase_ticks": phase_ticks,
            "phase_durations": durations,
            "phase_over_budget": over,
            "net_wait_ticks": net_wait,
            "kernel_ticks": kernel_ticks}


def check_perf(serial, mode, fields):
    """PERF-01 baseline record: exactly one, consistent.

    PERF-03 (ADR-101): operational modes cap logging at
    Info, so suppressed Debug/Trace accounting must be
    positive and no Debug/Trace record may leak;
    validation keeps full detail (zero suppressed).
    """
    require(serial.count("[RT-PERF]") == 1,
            f"{mode} log must carry exactly one [RT-PERF]")
    match = PERF.search(serial)
    require(match is not None, f"{mode} [RT-PERF] record malformed")
    perf_mode = match.group(1)
    console_tick, console_dispatches, console_trace, \
        trace, dispatches, ticks, suppressed_records, \
        suppressed_bytes, ring_drains, io_timeouts, \
        io_last_success, echo_batches, echo_bytes, \
        ipc_coalesced, wake_scan_skips, spawn_frames, \
        spawn_zero, spawn_zero_skipped, frames_freed, \
        child_frames_max, net_rx_polls, net_rx_harvested, \
        net_rx_batches, net_rx_held_max, net_rx_isr_reads, \
        net_rx_notifies, tx_reap_skips, quota_cpu_ticks, \
        quota_cpu_throttled_skips, quota_cpu_throttle_idles, \
        quota_ipc_rejects, quota_storage_rejects, \
        quota_net_tx_rejects, quota_net_rx_drops, \
        quota_child_rejects, quota_log_drops, \
        net_rx_ring_drops, net_rx_queued, \
        net_tx_full_drops, net_tx_link_drops, \
        net_link_up, net_link_transitions = \
        (int(x) for x in match.groups()[1:])
    require(perf_mode == mode, f"[RT-PERF] mode {perf_mode} != {mode}")
    require(0 < console_dispatches <= dispatches
            and console_tick <= ticks
            and 0 < console_trace <= trace,
            f"{mode} [RT-PERF] baseline inconsistent")
    require(dispatches == fields["dispatches"]
            and ticks == fields["ticks"],
            f"{mode} [RT-PERF] totals differ from [RT-RESULT]")
    require(serial.index("[RT-PERF]") < serial.index("[RT-RESULT]"),
            f"{mode} [RT-PERF] must precede [RT-RESULT]")
    if mode == "validation":
        require(suppressed_records == 0 and suppressed_bytes == 0,
                "validation must keep full Debug/Trace detail")
    else:
        require(suppressed_records > 0 and suppressed_bytes > 0,
                f"{mode} must suppress Debug/Trace logging")
        for leaked in ("[DEBUG]", "[RT-IPC-SEND]", "[RT-IPC-RECV]",
                       "[RT-NET-FRAME]", "[BUDDY-ZONE-PLAN]"):
            require(leaked not in serial,
                    f"{mode} log leaked {leaked} past Info cap")
    require(ring_drains > 0, f"{mode} log ring never drained")
    # PERF-04: a storage I/O timeout fails classed before
    # this record, so a clean boot reports zero; the
    # stop-flush success stamp must be inside the boot.
    require(io_timeouts == 0,
            f"{mode} [RT-PERF] io_timeouts must be 0")
    require(0 < io_last_success <= ticks,
            f"{mode} [RT-PERF] io_last_success_tick out of range")
    require("[RT-IO-TIMEOUT]" not in serial
            and "[RT-SVC-STALLED]" not in serial,
            f"{mode} log carries a stall timeout record")
    # PERF-06/07 (ADR-103): echo batches are bounded
    # messages carrying at least one byte each; the
    # validation script echoes exactly 17 line batches
    # (172 bytes). Sleeper-scan skips must be positive
    # (most ticks have no due sleeper); coalesced IPC
    # wakes are counted, not floored, operationally.
    require(0 < echo_batches <= echo_bytes,
            f"{mode} [RT-PERF] echo batch accounting broken")
    if mode == "validation":
        require(echo_batches == 17 and echo_bytes == 172,
                "validation echo batches must be 17 lines / 172 bytes")
    require(wake_scan_skips > 0,
            f"{mode} [RT-PERF] sleeper scan never skipped")
    require(ipc_coalesced >= 0,
            f"{mode} [RT-PERF] coalesced count broken")
    # PERF-08 (ADR-104): every spawned child frame is
    # either pre-zeroed or provably overwritten in full
    # (root clone + stack fill alone skip 5 frames per
    # spawn); freed never exceeds claimed, and the live
    # high-water covers at least one whole child.
    require(spawn_frames > 0
            and spawn_zero + spawn_zero_skipped
            == spawn_frames * 4096,
            f"{mode} [RT-PERF] spawn zeroing accounting broken")
    require(spawn_zero_skipped >= fields["spawn_ok"] * 5 * 4096,
            f"{mode} [RT-PERF] spawn zero-skip below root+stack")
    require(0 <= frames_freed <= spawn_frames
            and 10 <= child_frames_max <= spawn_frames,
            f"{mode} [RT-PERF] frame reuse accounting broken")
    if mode == "validation":
        require(frames_freed == spawn_frames,
                "validation must free every spawned frame")
    # PERF-09 (ADR-104): batch RX harvest accounting.
    # Harvested frames are delivered (net_rx) or still
    # held; batches never exceed polls; ISR reads are
    # one per non-empty drain, never per frame; held
    # depth is bounded by the 8-buffer pool. Without a
    # NIC every RX counter stays zero.
    if fields.get("net_present", 1):
        require(net_rx_batches <= net_rx_polls
                and net_rx_isr_reads <= net_rx_polls
                and net_rx_held_max <= 16
                and net_rx_harvested >= fields["net_rx"],
            f"{mode} [RT-PERF] batch RX accounting broken")
    else:
        require(net_rx_polls == 0 and net_rx_harvested == 0
                and net_rx_batches == 0 and net_rx_held_max == 0
                and net_rx_isr_reads == 0
                and net_rx_notifies == 0,
            f"{mode} [RT-PERF] RX counters without a NIC")
    # NET-01 (ADR-112): backpressure/link telemetry. A
    # clean boot drops nothing classed, the link never
    # transitions, link_up matches presence (validation
    # and harness boots keep the link up), and the RX
    # ring queue depth is bounded by its 16 frames
    # (unsolicited frames may legitimately remain).
    require(net_rx_ring_drops == 0
            and net_tx_full_drops == 0
            and net_tx_link_drops == 0
            and net_link_transitions == 0
            and net_link_up == (1 if fields.get("net_present", 1) else 0)
            and net_rx_queued <= 16,
            f"{mode} [RT-PERF] NET-01 telemetry broken")
    # RES-01 (ADR-110): quota accounting. Charged CPU
    # ticks are positive and cannot exceed total ticks
    # (one charge per tick at most); reject/drop counters
    # are zero in a clean boot because the quotas are
    # generous, except the validation child quota: the
    # demo cap proof spawns 7 concurrent children and
    # the eighth attempt is exactly one classed
    # quota-child refusal, the guest-visible enforcement
    # proof. Other bounds are proven by host model tests.
    require(0 < quota_cpu_ticks <= ticks,
            f"{mode} [RT-PERF] quota_cpu_ticks out of range")
    require(quota_cpu_throttled_skips == 0
            and quota_cpu_throttle_idles == 0
            and quota_ipc_rejects == 0
            and quota_storage_rejects == 0
            and quota_net_tx_rejects == 0
            and quota_net_rx_drops == 0
            and quota_child_rejects == (1 if mode == "validation" else 0)
            and quota_log_drops == 0,
            f"{mode} [RT-PERF] quota reject/drop in clean boot")
    return {"console_tick": console_tick,
            "console_dispatches": console_dispatches,
            "console_trace_bytes": console_trace,
            "trace_bytes": trace,
            "log_suppressed_records": suppressed_records,
            "log_suppressed_bytes": suppressed_bytes,
            "log_ring_drains": ring_drains,
            "io_timeouts": io_timeouts,
            "io_last_success_tick": io_last_success,
            "console_echo_batches": echo_batches,
            "console_echo_bytes": echo_bytes,
            "ipc_wake_coalesced": ipc_coalesced,
            "sched_wake_scan_skips": wake_scan_skips,
            "spawn_frames": spawn_frames,
            "spawn_zero_bytes": spawn_zero,
            "spawn_zero_skipped_bytes": spawn_zero_skipped,
            "frames_freed": frames_freed,
            "child_frames_max": child_frames_max,
            "net_rx_polls": net_rx_polls,
            "net_rx_harvested": net_rx_harvested,
            "net_rx_batches": net_rx_batches,
            "net_rx_held_max": net_rx_held_max,
            "net_rx_isr_reads": net_rx_isr_reads,
            "net_rx_notifies": net_rx_notifies,
            "tx_reap_skips": tx_reap_skips,
            "quota_cpu_ticks": quota_cpu_ticks,
            "quota_cpu_throttled_skips": quota_cpu_throttled_skips,
            "quota_cpu_throttle_idles": quota_cpu_throttle_idles,
            "quota_ipc_rejects": quota_ipc_rejects,
            "quota_storage_rejects": quota_storage_rejects,
            "quota_net_tx_rejects": quota_net_tx_rejects,
            "quota_net_rx_drops": quota_net_rx_drops,
            "quota_child_rejects": quota_child_rejects,
            "quota_log_drops": quota_log_drops,
            "net_rx_ring_drops": net_rx_ring_drops,
            "net_rx_queued": net_rx_queued,
            "net_tx_full_drops": net_tx_full_drops,
            "net_tx_link_drops": net_tx_link_drops,
            "net_link_up": net_link_up,
            "net_link_transitions": net_link_transitions,
            "phase": check_phase(serial, mode, fields, console_tick)}


def check_operational(serial, mode, power):
    """Verify one operational (production/diagnostic) record set.

    ADR-098: no kernel test workers, init entity 1, no tick or
    dispatch bound, progress watchdog. Unlike the validation
    replay, script counters are not pinned (operator input is
    live); geometry, identities and no-leak accounting are.
    Returns evidence with ticks/dispatches/buddy_delta.
    """
    require(mode in ("production", "diagnostic"),
            f"operational mode {mode!r} is not production/diagnostic")
    require(power in ("shutdown", "reboot"),
            f"operational power {power!r} is not shutdown/reboot")
    for forbidden in ("[RT-FAIL]", "[RT-SKIP]", "[PANIC]",
                      "[RT-INIT-KILL]", "[RT-INIT-LIVE]",
                      "[RT-IO-TIMEOUT]", "[RT-SVC-STALLED]",
                      "terminal=watchdog", "kind=kernel_worker",
                      "[RT-WAKE]",
                      # PERF-02/SVC-01: validation-only
                      # services (fault/once) and ELF reject
                      # proofs never run operationally; oksvc
                      # (svc=2) is the production heartbeat
                      # service and must start.
                      "[RT-SVC-START] svc=1 ",
                      "[RT-SVC-START] svc=3 ", "[RT-ELF-REJECT]"):
        require(forbidden not in serial,
                f"operational {mode} log contains {forbidden}")
    for record in ("[RT-BASE]", "[RT-LIVE]", "[RT-RESULT]",
                   "[RT-LOAD]", "[RT-POWER]"):
        require(serial.count(record) == 1,
                f"operational {mode} log must carry exactly one "
                f"{record}, found {serial.count(record)}")
    base = re.search(
        r"\[RT-BASE\] .*workers=0 users=1 entities=1 quantum=4 "
        rf"tick_cap=0 init_pid=1 init_frames=10 .*mode={mode} "
        r"watchdog=progress if=0", serial)
    require(base is not None,
            f"operational {mode} [RT-BASE] geometry mismatch")
    live = re.search(
        r"\[RT-LIVE\] .*quantum=4 workers=0 users=1 entities=1 "
        rf"tick_cap=0 mode={mode} watchdog=progress .*retained=1",
        serial)
    require(live is not None,
            f"operational {mode} [RT-LIVE] geometry mismatch")
    require("[RT-LOAD] id=1 kind=user_process pid=1 " in serial,
            f"operational {mode} init is not entity 1")
    result = re.search(
        r"\[RT-RESULT\] terminal=clean "
        + " ".join(rf"{name}=(\d+)" for name in RESULT_FIELDS)
        + rf" mode={mode} watchdog=progress"
        + r" node_id=(0x[0-9a-f]{16}) init_root=(0x[0-9a-f]{16})"
        + r" retained=1 if=0", serial)
    require(result is not None,
            f"operational {mode} [RT-RESULT] record mismatch")
    f = {name: int(value) for name, value in
         zip(RESULT_FIELDS, result.groups())}
    require(f["ticks"] > 0 and f["ticks"] == f["eois"]
            == f["isr_evidence"] and f["spurious"] == 0,
            "operational tick/EOI/ISR identity broken")
    require(f["kernel_worker_ticks"] == 0
            and f["dispatcher_ticks"] == 0 and f["irq_ticks"] == 0
            and f["user_quantum_ticks"] + f["user_preempt_ticks"]
            + f["idle_ticks"] == f["ticks"],
            "operational tick classification broken")
    require(f["worker_preempt_min"] == 0 and f["work_total"] == 0
            and f["lock_acquisitions"] == 0
            and f["lock_releases"] == 0
            and f["lock_max_depth"] == 0
            and f["heap_allocs"] == 0 and f["heap_frees"] == 0
            and f["heap_live"] == 0
            and f["worker_heap_allocs"] == 0
            and f["worker_heap_frees"] == 0
            and f["max_watermark"] == 0 and f["min_headroom"] == 0
            and f["stack_frames"] == 0 and f["guard_pages"] == 1
            and f["arena_frames"] == 64 and f["table_frames"] == 5
            and f["init_frames"] == 10 and f["wake_sequence"] == 0
            and f["wakes"] >= f["init_wakes"],
            "operational zero-worker accounting broken")
    expected_delta = (f["arena_frames"] + f["table_frames"]
                      + f["init_frames"] + f["store_dma_frames"]
                      + f["net_dma_frames"])
    require(f["buddy_delta"] == expected_delta
            and f["buddy_free_before"] - f["buddy_free_after"]
            == expected_delta,
            "operational Buddy delta is not the retained set "
            f"({f['buddy_delta']} != {expected_delta})")
    require(f["spawn_ok"] == f["reaps"]
            and f["exits"] == 1 + f["reaps"]
            and f["first_runs"] == 1 + f["spawn_ok"]
            and f["buddy_child_frames"] == 10
            and f["switches"] == 2 * f["dispatches"],
            "operational spawn/reap no-leak identity broken")
    require(f["init_pid"] == 1 and f["init_exit_code"] == 0
            and f["init_faults"] == 0,
            "operational init did not exit clean")
    require(f[f"power_{power}"] == 1
            and f[f"power_{'reboot' if power == 'shutdown' else 'shutdown'}"] == 0
            and f"[RT-POWER] request={power} " in serial,
            f"operational power action is not {power}")
    if mode == "production":
        require(f["console_injected_bytes"] == 0,
                "production console input was injected, not live")
    return {"mode": mode, "ticks": f["ticks"],
            "dispatches": f["dispatches"],
            "buddy_delta": f["buddy_delta"],
            "idle_ticks": f["idle_ticks"],
            "perf": check_perf(serial, mode, f),
            "fields": f}


def replay(directory, require_runtime):
    directory = Path(directory)
    logs = sorted(directory.glob("qemu-*-serial.log"))
    names = {path.name for path in logs}
    if require_runtime:
        require(NORMAL_LOG in names, "normal serial log missing")
        require((directory / BOOT1_LOG).is_file(),
                "NV-07 boot-1 log missing (two-boot disk proof)")
    for path in logs:
        serial = path.read_text(encoding="utf-8", errors="replace")
        if path.name == NORMAL_LOG:
            evidence = check_runtime(serial)
            if require_runtime:
                boot1 = check_runtime(
                    (directory / BOOT1_LOG).read_text(
                        encoding="utf-8", errors="replace"))
                require(boot1["store_boot_count"] == 1
                        and boot1["store_seq"] == 2
                        and boot1["store_note_at_boot"] == 0
                        and boot1["store_corrupt_slots"] == 0,
                        "NV-07 boot 1 must start fresh and store "
                        "the note")
                require(evidence["store_boot_count"] == 2
                        and evidence["store_seq"] == 4
                        and evidence["store_note_at_boot"] == 1
                        and evidence["store_corrupt_slots"] == 0,
                        "NV-07 boot 2 must read the persisted "
                        "note with boot_count incremented")
                require(boot1["node_id"] == evidence["node_id"]
                        and boot1["node_generated"] == 1
                        and evidence["node_generated"] == 0,
                        "NV-08 node identity must be generated "
                        "on boot 1 and preserved on boot 2")
                # NV-08 demo gate, wired through this existing
                # replay step (no ci.yml change).
                sys.path.insert(0, str(Path(__file__).parent))
                import check_node_v0
                try:
                    check_node_v0.check_demo(
                        (directory / BOOT1_LOG).read_text(
                            encoding="utf-8", errors="replace"),
                        serial)
                except check_node_v0.CheckError as error:
                    raise CheckError(f"node-v0 demo: {error}")
                print("node-v0 demo gate OK: identity/health -> "
                      "status -> spawn -> kill/restart -> write "
                      "-> reboot same id/note -> shutdown clean")
                # NW-04 Node v0.1 demo gate, same replay
                # step (no ci.yml change).
                import check_node_v01
                try:
                    check_node_v01.check_demo(
                        (directory / BOOT1_LOG).read_text(
                            encoding="utf-8", errors="replace"),
                        serial)
                except check_node_v01.CheckError as error:
                    raise CheckError(f"node-v0.1 demo: {error}")
                print("node-v0.1 demo gate OK: net status -> "
                      "ping 4/4 -> udp 4/4 drops=4 -> "
                      "kill/restart -> ping 4/4 -> udp 4/4 "
                      "both boots")
                print("runtime-gate two-boot persistence OK: "
                      "boot1 seq=2 note_at_boot=0 -> boot2 "
                      "boot_count=2 seq=4 note_at_boot=1")
            print(
                "runtime-gate replay OK: root={root} ticks={ticks} "
                "preemptions={preemptions} deferred={deferred} "
                "idle_ticks={idle_ticks} buddy_delta={buddy_delta} "
                "initial_count={initial_count} "
                "dispatches={dispatches} "
                "init_preemptions={init_preemptions}".format(**evidence)
            )
        elif path.name in CAPACITY_LOGS:
            require(serial.count("[RT-") == 1 and SKIP in serial,
                    f"capacity profile {path.name} must carry exactly "
                    "one [RT-SKIP] class=buddy-capacity")
        else:
            require("[RT-" not in serial,
                    f"runtime records contaminate isolated profile "
                    f"{path.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--replay-dir", default="build")
    parser.add_argument("--require-runtime", action="store_true")
    args = parser.parse_args()
    try:
        replay(args.replay_dir, args.require_runtime)
    except CheckError as error:
        print(f"runtime-gate check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
