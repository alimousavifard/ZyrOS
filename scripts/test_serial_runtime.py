#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Exercise the actual serial input path of a default, unscripted ISO."""
from pathlib import Path
import subprocess
import tempfile


def main():
    root = Path(__file__).resolve().parents[1]
    build = root / "build"
    commands = (b"  write note sample  \rread note\rnet status\r"
                b"ping 10.0.2.2\rhealth\rshutdown\r")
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
        # Wait until init has started services. Firmware might eat earlier input.
        output = bytearray()
        sent = False
        with subprocess.Popen(["timeout", "30s", *args], stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as guest:
            for line in guest.stdout:
                output.extend(line)
                if not sent and line.startswith(b"[RT-SVC-STATUS] svc=3 "):
                    guest.stdin.write(commands)
                    guest.stdin.flush()
                    sent = True
            code = guest.wait()
        log = build / "runtime-serial.log"
        log.write_bytes(output)
        lines = bytes(output).splitlines()
        results = [line.split() for line in lines if line.startswith(b"[RT-RESULT] ")]
        expected = {b"terminal=clean", b"console_injected_bytes=0", b"power_shutdown=1",
                    b"store_note_len=6", f"console_serial_bytes={len(commands)}".encode()}
        if (code != 33 or not sent or len(results) != 1
                or not expected.issubset(results[0])
                or output.count(b"source=serial ") != 6
                or b"net: mac=00:00:00:00:00:00 ip=10.0.2.15 gw=10.0.2.2 present=0" not in output
                or b"ping: replies=0/4 arp=no drops=0" not in output
                or b"dev=blk,com1,lapic,net0" not in output
                or b"[RT-NET-FRAME]" in output
                or not all(any(line.startswith(prefix)
                               and b"note_len=6 checksum=0xf3d802fe7a8ba4c7" in line
                               for line in lines)
                           for prefix in (b"[RT-STORE-WRITE] ", b"[RT-STORE-READ] result=ok "))
                or b"ZYROS_DEBUG_EXIT" not in (Path(tmp) / "debug").read_bytes()):
            raise SystemExit(f"Serial input regression (exit {code}), see {log}")
        print("Serial write, read, net status, ping, health and shutdown passed "
              "with zero injected bytes")


if __name__ == "__main__":
    main()
