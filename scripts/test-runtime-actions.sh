#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Independent controls. The normal two-boot CI trace remains strict.
# ADR-098: shutdown/reboot are diagnostic operational scenarios
# (workers=0, entities=1, tick_cap=0, progress watchdog); the
# shared operational checker verifies geometry and accounting.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build
work=$(mktemp -d build/runtime-actions.XXXXXXXX)
echo "Runtime action evidence in $work"
for action in shutdown reboot; do
  ZYROS_SCENARIO="$action" cargo build --locked --release
  ISO_ROOT="$work/root" ISO_OUTPUT="$work/$action.iso" bash scripts/make-iso.sh
  # The device exists but there is no peer, DHCP server or gateway.
  # netsvc submits one gratuitous ARP; with no peer it is never
  # reaped, so the exact reaped counters stay net_tx=0 net_rx=0.
  net=(-netdev hubport,id=offline,hubid=0
       -device virtio-net-pci,netdev=offline,disable-modern=on,mac=52:54:00:12:34:56)
  block=virtio-blk-pci,drive=store,disable-modern=on
  expected=33
  marker=ZYROS_DEBUG_EXIT
  if [[ "$action" == reboot ]]; then
    net=(-nic none)
    block+=,queue-size=1024
    # -no-reboot exits on reset. A bare exit code alone is insufficient.
    expected=0
    marker=ZYROS_KEYBOARD_RESET
  fi
  log="$work/$action.serial"
  dbg="$work/$action.debug"
  truncate -s 16M "$work/$action.img"
  result=0
  timeout 30s qemu-system-x86_64 -machine q35 -smp 1 -m 256M \
    -cdrom "$work/$action.iso" -boot d -display none -monitor none -no-reboot \
    -serial "file:$log" -debugcon "file:$dbg" -global isa-debugcon.iobase=0xe9 \
    -device isa-debug-exit,iobase=0x501,iosize=0x04 \
    -drive "file=$work/$action.img,format=raw,if=none,id=store,cache=writethrough" \
    -device "$block" "${net[@]}" || result=$?
  [[ $result == "$expected" ]] || { tail -n 10 "$log"; exit 1; }
  grep -Fq "[RT-POWER] request=$action " "$log"
  grep -Fq '[RT-STORE-FLUSH]' "$log"
  grep -Fq '[RT-RESULT] terminal=clean ' "$log"
  grep -Fq '[RT-PERF] mode=diagnostic ' "$log"
  # SVC-01: oksvc (svc=2) is production; fault/once stay
  # validation-only.
  if grep -Fq -e '[RT-SVC-START] svc=1 ' -e '[RT-SVC-START] svc=3 ' -e '[RT-ELF-REJECT]' "$log"; then
    echo "diagnostic $action leaked validation services" >&2
    exit 1
  fi
  grep -Fq 'workers=0 users=1 entities=1 quantum=4 tick_cap=0' "$log"
  grep -Fq 'mode=diagnostic watchdog=progress' "$log"
  grep -Fq '[RT-LOAD] id=1 kind=user_process pid=1 ' "$log"
  if grep -Fq -e 'kind=kernel_worker' -e '[RT-WAKE]' "$log"; then
    echo "diagnostic $action leaked validation workers" >&2
    exit 1
  fi
  python3 - "$log" "$action" <<'PYEOF'
import sys
sys.path.insert(0, "scripts")
from check_runtime_gate import check_operational
serial = open(sys.argv[1], encoding="utf-8", errors="replace").read()
evidence = check_operational(serial, "diagnostic", sys.argv[2])
print(f"diagnostic {sys.argv[2]} operational OK: "
      f"ticks={evidence['ticks']} "
      f"dispatches={evidence['dispatches']} "
      f"buddy_delta={evidence['buddy_delta']}")
PYEOF
  grep -Fq "ZYROS_BOOT_MESSAGE_COMPLETE" "$dbg"
  grep -Fq "$marker" "$dbg"
  if [[ "$action" == shutdown ]]; then
    grep -Fq '[RT-NET-BASE] present=1' "$log"
    grep -Fq '[RT-NET-SELFTEST] result=skipped reason=local-boot' "$log"
    grep -Eq '^\[RT-RESULT\].*power_shutdown=1 power_reboot=0 .*net_tx=0 net_rx=0 ' "$log"
  else
    grep -Fq 'queue_size=1024 dma_frames=9 ' "$log"
    grep -Fq '[RT-NET-BASE] present=0' "$log"
    grep -Eq '^\[RT-RESULT\].*power_shutdown=0 power_reboot=1 ' "$log"
  fi
  echo "$action passed (exit $result, $marker)"
done

# Reuse the diagnostic shutdown image. Its input is scripted, so no
# working UART is required to prove progress through a clean power exit.
rustc --edition=2021 --test -D warnings src/arch/x86_64/serial/uart.rs -o "$work/test-uart"
"$work/test-uart"
for fault in absent stalled; do
  ports=()
  warning=COM1_UNAVAILABLE
  if [[ "$fault" == stalled ]]; then
    # A read-only stand-in for LSR at COM1 + 5, THRE permanently clear.
    ports=(-chardev null,id=stall -device isa-debugcon,chardev=stall,iobase=0x3fd,readback=0)
    warning=COM1_TX_TIMEOUT
  fi
  dbg="$work/com1-$fault.debug"
  result=0
  timeout 90s qemu-system-x86_64 -machine q35 -smp 1 -m 256M \
    -cdrom "$work/shutdown.iso" -boot d -display none -monitor none -no-reboot \
    -serial none -nic none -debugcon "file:$dbg" "${ports[@]}" \
    -device isa-debug-exit,iobase=0x501,iosize=0x04 || result=$?
  if [[ $result != 33 ]] || ! python3 - "$dbg" "$warning" <<'PYEOF'
from pathlib import Path
import sys

lines = Path(sys.argv[1]).read_bytes().splitlines()
observed = [line for line in lines if b"COM1_" in line or line in (
    b"[DEBUG] ZYROS_RUNTIME_LIVE", b"[DEBUG] ZYROS_RUNTIME_DONE",
    b"[DEBUG] ZYROS_DEBUG_EXIT")]
if observed != [b"[WARN] " + sys.argv[2].encode(), b"[DEBUG] ZYROS_RUNTIME_LIVE",
                b"[DEBUG] ZYROS_RUNTIME_DONE", b"[DEBUG] ZYROS_DEBUG_EXIT"]:
    sys.exit(f"Unexpected COM1 boot sequence: {observed!r}")
PYEOF
  then
    echo "COM1 $fault failed (exit $result, see $dbg)" >&2
    exit 1
  fi
  echo "COM1 $fault passed (exit $result, $warning)"
done
