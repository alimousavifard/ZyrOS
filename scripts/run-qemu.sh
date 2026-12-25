#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
cd "$(dirname "$0")/.."

ISO="build/zyros.iso"
test -f "$ISO" || { echo "Missing $ISO. Run ./scripts/make-iso.sh first." >&2; exit 1; }

# NV-07: normal boot requires the legacy virtio-blk disk
# (tiny persistent filesystem: boot counter + note). The
# image persists across runs; delete it for a fresh node.
DISK_IMAGE="${QEMU_DISK_IMAGE:-build/zyros-disk.img}"
mkdir -p build
if [[ ! -f "$DISK_IMAGE" ]]; then
  truncate -s 16M "$DISK_IMAGE"
fi

# NW-02: legacy virtio-net on user-net (slirp), fixed
# MAC, matching the test harness. QEMU_NO_NIC=1 boots
# the absent-NIC path (Node v0 demo still passes).
NET_ARGS=(-netdev user,id=nw02net -device virtio-net-pci,netdev=nw02net,disable-modern=on,mac=52:54:00:12:34:56)
if [[ "${QEMU_NO_NIC:-0}" == "1" ]]; then
  NET_ARGS=(-nic none)
fi

qemu-system-x86_64 \
  -machine q35 \
  -m 256M \
  -cdrom "$ISO" \
  -boot d \
  -display none \
  -serial stdio \
  -device isa-debug-exit,iobase=0x501,iosize=0x04 \
  -drive "file=$DISK_IMAGE,format=raw,if=none,id=nv07disk,cache=writethrough" \
  -device virtio-blk-pci,drive=nv07disk,disable-modern=on \
  "${NET_ARGS[@]}" \
  -monitor none \
  -no-reboot \
  -no-shutdown
