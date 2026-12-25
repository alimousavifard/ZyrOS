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
  -monitor none \
  -no-reboot \
  -no-shutdown
