#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# PERF-11 (ADR-105) long-run stability harness, strict
# verdict since FIX-01 (ADR-108): boot the production
# (serial) kernel in QEMU repeatedly, drive the operator
# console to a clean shutdown each time, and fail on the
# first boot whose QEMU exit status, terminal record or
# operational record set is not exactly clean (see
# scripts/check_stability_boot.py). A log merely
# containing "shutdown" never counts. The failed boot log
# is preserved under build/. Defaults are the 1-hour
# profile (3600 s wall clock, boots back to back);
# override with ZYROS_STABILITY_SECONDS for a shorter
# proof run, e.g.
# ZYROS_STABILITY_SECONDS=120 scripts/stability-long-run.sh
# The bounded in-CI proof is the 1000 spawn/reap host test
# (perf11_stability_1000_spawn_reap_cycles); this script is
# the wall-clock counterpart and is not part of CI.
set -euo pipefail
cd "$(dirname "$0")/.."

SECONDS_TOTAL="${ZYROS_STABILITY_SECONDS:-3600}"
BOOT_TIMEOUT="${ZYROS_STABILITY_BOOT_TIMEOUT:-60}"

export PATH="$HOME/.cargo/bin:$PATH"
ZYROS_SCENARIO=serial cargo build --locked --release
# Boot through the same Limine ISO + virtio-blk/net shape
# as scripts/run-qemu.sh.
bash scripts/make-iso.sh >/dev/null
mkdir -p build
[ -f build/zyros-disk.img ] || truncate -s 16M build/zyros-disk.img

deadline=$((SECONDS + SECONDS_TOTAL))
boots=0
while [ "$SECONDS" -lt "$deadline" ]; do
  boots=$((boots + 1))
  log="$(mktemp)"
  # Feed one clean shutdown command; the console must
  # answer and the guest must power off on its own via
  # isa-debug-exit (QEMU status 33).
  qemu_exit=0
  { sleep 5; printf 'shutdown\r'; sleep 5; } | timeout "$BOOT_TIMEOUT" qemu-system-x86_64 \
    -machine q35 -smp 1 -m 256M \
    -cdrom build/zyros.iso -boot d \
    -serial stdio -display none -monitor none -no-reboot \
    -device isa-debug-exit,iobase=0x501,iosize=0x04 \
    -drive "file=build/zyros-disk.img,format=raw,if=none,id=nv07disk,cache=writethrough" \
    -device virtio-blk-pci,drive=nv07disk,disable-modern=on \
    -netdev "user,id=nw02net" \
    -device virtio-net-pci,netdev=nw02net,disable-modern=on,mac=52:54:00:12:34:56 \
    >"$log" 2>&1 || qemu_exit=$?
  if ! python3 scripts/check_stability_boot.py "$log" "$qemu_exit"; then
    preserved="build/stability-failed-boot${boots}.log"
    cp "$log" "$preserved"
    echo "FAIL: boot $boots not clean (qemu exit $qemu_exit); log preserved at $preserved" >&2
    tail -20 "$log" >&2
    rm -f "$log"
    exit 1
  fi
  rm -f "$log"
  echo "boot $boots: clean shutdown"
done
echo "PASS: $boots clean boots in ${SECONDS_TOTAL}s budget"
