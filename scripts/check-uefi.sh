#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Focused regression gate for ADR-134. No ISO or writable data disk.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build
work="$(mktemp -d build/uefi-test.XXXXXXXX)"
trap 'rm -rf "$work"' EXIT
rustc --edition=2021 --test src/boot/orchestrator/runtime/firmware_timer.rs \
  -o "$work/test-firmware-timer"
"$work/test-firmware-timer"
python3 -m unittest discover -s tests -p 'test_uefi*.py' -v
python3 scripts/make_uefi_image.py --output "$work/zyros.img"
for memory in 256M 512M; do
  python3 scripts/test_uefi_guest.py "$work/zyros.img" --memory "$memory"
done
