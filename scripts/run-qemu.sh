#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
cd "$(dirname "$0")/.."

ISO="build/zyros.iso"
test -f "$ISO" || { echo "Missing $ISO. Run ./scripts/make-iso.sh first." >&2; exit 1; }

qemu-system-x86_64 \
  -machine q35 \
  -m 256M \
  -cdrom "$ISO" \
  -boot d \
  -display none \
  -serial stdio \
  -monitor none \
  -no-reboot \
  -no-shutdown
