#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Exercise the actual serial input path of a default, unscripted ISO.

ADR-098 production scenario: no kernel test workers, no tick
or dispatch cap. The guest idles (sti; hlt) past the old
1024-tick validation bound, answers a late operator command,
absorbs an 80-command burst (PERF-06 echo batching keeps
it near 550 dispatches, where per-byte echo needed well
past 1024), then shuts down
clean with zero injected bytes. Set
ZYROS_SERIAL_IDLE_SECONDS for a longer idle (acceptance
long-run); the default already proves >1024 ticks.
"""
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_runtime_gate import check_operational

HELP_BURST = 80


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    idle_seconds = float(os.environ.get("ZYROS_SERIAL_IDLE_SECONDS", "3"))
    # SVC-01 lifecycle sequence after the AD-08 net
    # lifecycle: oksvc stop (deadline escalation), start,
    # restart; fault stop refused (validation-only);
    # killsvc start, net stop/restart refused while the
    # dependent runs (dependency order), killsvc stop
    # (escalation); status; health. Shutdown then stops
    # net (clean) and ok (escalation) in shutdown order.
    stage1 = (b"  write note sample  \rread note\rnet status\r"
              b"ping 10.0.2.2\rsvc restart net\rping 10.0.2.2\r"
              b"svc stop net\rping 10.0.2.2\rstatus\r"
              b"svc stop net\rsvc start net\r"
              b"svc stop ok\rsvc start ok\rsvc restart ok\r"
              b"svc stop fault\rsvc start kill\rsvc stop net\r"
              b"svc restart net\rsvc stop kill\rstatus\rdevice\rhealth\r")
    late = b"health\r"
    burst = b"help\r" * HELP_BURST + b"shutdown\r"
    commands = stage1 + late + burst
    health_marker = b"dev=blk,com1,lapic,net0"
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        disk = Path(tmp) / "blank.img"
        with disk.open("wb") as stream:
            stream.truncate(16 * 1024 * 1024)
        args = [
            "qemu-system-x86_64", "-machine", "q35", "-smp", "1", "-m", "256M",
            "-cdrom", str(build / "zyros.iso"), "-boot", "d", "-display", "none",
            "-monitor", "none", "-serial", "stdio", "-no-reboot", "-nic", "none",
            "-debugcon", f"file:{tmp}/debug", "-global", "isa-debugcon.iobase=0xe9",
            "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
            "-drive", f"file={disk},format=raw,if=none,id=store,cache=writethrough",
            "-device", "virtio-blk-pci,drive=store,disable-modern=on",
        ]
        output = bytearray()
        stage = 0
        idle_start = None
        deadline = time.monotonic() + idle_seconds + 120
        with subprocess.Popen(args, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as guest:
            fd = guest.stdout.fileno()
            while True:
                ready, _, _ = select.select([fd], [], [], 0.2)
                if ready:
                    chunk = os.read(fd, 65536)
                    if not chunk:
                        break
                    output.extend(chunk)
                now = time.monotonic()
                if stage == 0 and b"[RT-SVC-START] svc=4 " in output:
                    # Wait until init has started services.
                    # Firmware might eat earlier input.
                    guest.stdin.write(stage1)
                    guest.stdin.flush()
                    stage = 1
                elif stage == 1 and health_marker in output:
                    idle_start = now
                    stage = 2
                elif stage == 2 and now - idle_start >= idle_seconds:
                    guest.stdin.write(late)
                    guest.stdin.flush()
                    stage = 3
                elif stage == 3 and output.count(health_marker) >= 2:
                    guest.stdin.write(burst)
                    guest.stdin.flush()
                    stage = 4
                if guest.poll() is not None:
                    while True:
                        chunk = os.read(fd, 65536)
                        if not chunk:
                            break
                        output.extend(chunk)
                    break
                if now > deadline:
                    guest.kill()
                    break
            code = guest.wait()
        log = build / "runtime-serial.log"
        log.write_bytes(output)
        lines = bytes(output).splitlines()
        results = [line.split() for line in lines if line.startswith(b"[RT-RESULT] ")]
        expected = {b"terminal=clean", b"console_injected_bytes=0", b"power_shutdown=1",
                    b"store_note_len=6", b"mode=production", b"watchdog=progress",
                    f"console_serial_bytes={len(commands)}".encode()}
        evidence = check_operational(
            bytes(output).decode("utf-8", errors="replace"),
            "production", "shutdown")
        if (code != 33 or stage != 4 or len(results) != 1
                or not expected.issubset(results[0])
                or evidence["ticks"] <= 1024
                or evidence["dispatches"] <= 400
                or output.count(b"source=serial ") != 23 + HELP_BURST + 1
                or output.count(health_marker) < 2
                or output.count(b"commands: help health status") != HELP_BURST
                or b"net: mac=00:00:00:00:00:00 ip=10.0.2.15 gw=10.0.2.2 present=0 link=0" not in output
                or b"ping: replies=0/4 arp=no drops=0 timeout=0" not in output
                or b"[RT-NET-FRAME]" in output
                or b"[RT-SVC-START] svc=1 " in output
                or b"[RT-SVC-START] svc=3 " in output
                # SVC-01: oksvc is the production
                # heartbeat service (boot + start + restart
                # incarnations, each beating at least once).
                or output.count(b"[RT-SVC-START] svc=2 name=oksvc ")
                != 3
                or output.count(b"[RT-SVC-HEARTBEAT] svc=2 ") < 3
                # FIX-08: dynamic status; while netsvc is
                # stopped, ping is answered `net: stopped`
                # and status reports the stopped service
                # with its restart count and last cause.
                or output.count(b"\nnet: stopped\n") != 1
                or b"net=stopped/1/operator-stop" not in output
                or b"status: fault=idle/0/none ok=running/"
                not in output
                # D-01: native device-model inventory from
                # live state (no NIC in this profile).
                or b" native boot=1 health=healthy " not in output
                or b"dev=cpu:healthy/1,ram:healthy/" not in output
                or b"blk:healthy/1,com1:healthy/1" not in output
                or b"net:absent/0 svc=fault" not in output
                or b"svc=fault:idle/0,ok:running/3,once:idle/0,net:running/3,kill:stopped/1" not in output
                # AD-08 lifecycle: clean restart, stop,
                # refused second stop, manual start.
                or output.count(b"svc restart net: running") != 1
                or output.count(b"svc stop net: stopped") != 1
                or output.count(b"svc start net: running") != 1
                # Refusals: second net stop, fault stop
                # (validation-only), net stop + restart
                # while killsvc depends on it.
                or output.count(b"svc: error") != 4
                or output.count(b"svc: ok") != 5
                or output.count(b"[RT-SVC-CONTROL] svc=4 name=netsvc "
                                b"op=restart state=stopping "
                                b"desired=running result=ok") != 1
                # Operator classes: net + ok restarts;
                # net/ok/kill stops plus shutdown net/ok.
                or output.count(b"failure_class=operator-restart") != 2
                or output.count(b"failure_class=operator-stop") != 5
                or output.count(b"result=refused") != 4
                # Stop-deadline escalations: ok stop, ok
                # restart, kill stop, shutdown ok stop.
                or output.count(b"[RT-SVC-STOP-TIMEOUT] ") != 4
                or output.count(b"mode=stop-timeout") != 4
                or output.count(b"[RT-SVC-CONTROL] svc=2 name=oksvc "
                                b"op=stop state=stopping "
                                b"desired=stopped result=ok") != 2
                or output.count(b"[RT-SVC-CONTROL] svc=5 name=killsvc "
                                b"op=start") != 1
                # Shutdown order: dependent first, then
                # net, once, ok, fault, console last.
                or not (output.index(b"[RT-POWER-STOP] step=1 svc=5 ")
                        < output.index(b"[RT-POWER-STOP] step=2 svc=4 ")
                        < output.index(b"[RT-POWER-STOP] step=3 svc=3 ")
                        < output.index(b"[RT-POWER-STOP] step=4 svc=2 ")
                        < output.index(b"[RT-POWER-STOP] step=5 svc=1 ")
                        < output.index(b"[RT-POWER-STOP] step=7 svc=0 "))
                or b"[RT-ELF-REJECT]" in output
                or output.count(b"[RT-PERF] mode=production ") != 1
                or not all(any(line.startswith(prefix)
                               and b"note_len=6 checksum=0xf3d802fe7a8ba4c7" in line
                               for line in lines)
                           for prefix in (b"[RT-STORE-WRITE] ", b"[RT-STORE-READ] result=ok "))
                or b"ZYROS_DEBUG_EXIT" not in (Path(tmp) / "debug").read_bytes()):
            raise SystemExit(f"Serial input regression (exit {code}), see {log}")
        print("Serial production passed: write/read/net/ping, "
              "SVC-01 ok/kill lifecycle + dependency refusals, device inventory, health, "
              f"{idle_seconds:g}s idle, late health, {HELP_BURST}-help burst, "
              f"clean shutdown; ticks={evidence['ticks']} "
              f"dispatches={evidence['dispatches']} "
              f"buddy_delta={evidence['buddy_delta']} zero injected bytes "
              f"perf={evidence['perf']}")


if __name__ == "__main__":
    main()
