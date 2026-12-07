#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

cd "$(dirname "$0")/.."

LIMINE_DIR="${LIMINE_DIR:-tools/limine}"
KERNEL="${KERNEL_PATH:-target/x86_64-unknown-none/release/zyros-kernel}"
ISO_ROOT="${ISO_ROOT:-build/iso-root}"
ISO_OUTPUT="${ISO_OUTPUT:-build/zyros.iso}"

for tool in cargo xorriso; do
  command -v "$tool" >/dev/null 2>&1 || { echo "Missing required tool: $tool" >&2; exit 1; }
done

# Limine binaries are intentionally not committed to Git. Bootstrap the pinned,
# checksum-verified official release whenever this clean checkout lacks them.
if [[ ! -x "$LIMINE_DIR/limine" \
   || ! -s "$LIMINE_DIR/limine-bios.sys" \
   || ! -s "$LIMINE_DIR/limine-bios-cd.bin" \
   || ! -s "$LIMINE_DIR/limine-uefi-cd.bin" \
   || ! -s "$LIMINE_DIR/BOOTX64.EFI" ]]; then
  bash ./scripts/fetch-limine.sh
fi

for file in limine limine-bios.sys limine-bios-cd.bin limine-uefi-cd.bin BOOTX64.EFI; do
  test -s "$LIMINE_DIR/$file" || {
    echo "Missing $LIMINE_DIR/$file after Limine bootstrap." >&2
    exit 1
  }
done

if [[ ! -f "$KERNEL" ]]; then
  if [[ -n "${KERNEL_PATH:-}" ]]; then
    echo "The requested KERNEL_PATH does not exist: $KERNEL" >&2
    exit 1
  fi
  bash ./scripts/build.sh
fi

case "$ISO_ROOT" in
  build/*) ;;
  *) echo "ISO_ROOT must be a directory under build/: $ISO_ROOT" >&2; exit 1 ;;
esac

rm -rf "$ISO_ROOT"
mkdir -p "$ISO_ROOT/boot/limine" "$ISO_ROOT/EFI/BOOT"

cp "$KERNEL" "$ISO_ROOT/boot/zyros-kernel"
cp boot/limine.conf "$ISO_ROOT/boot/limine/limine.conf"
cp "$LIMINE_DIR/limine-bios.sys" "$ISO_ROOT/boot/limine/limine-bios.sys"
cp "$LIMINE_DIR/limine-bios-cd.bin" "$ISO_ROOT/boot/limine/limine-bios-cd.bin"
cp "$LIMINE_DIR/limine-uefi-cd.bin" "$ISO_ROOT/boot/limine/limine-uefi-cd.bin"
cp "$LIMINE_DIR/BOOTX64.EFI" "$ISO_ROOT/EFI/BOOT/BOOTX64.EFI"

mkdir -p "$(dirname "$ISO_OUTPUT")"
xorriso -as mkisofs -R -r -J \
  -b boot/limine/limine-bios-cd.bin \
  -no-emul-boot -boot-load-size 4 -boot-info-table -hfsplus \
  -apm-block-size 2048 \
  --efi-boot boot/limine/limine-uefi-cd.bin \
  --efi-boot-part --efi-boot-image --protective-msdos-label \
  "$ISO_ROOT" -o "$ISO_OUTPUT"

"$LIMINE_DIR/limine" bios-install "$ISO_OUTPUT"

echo
echo "ISO created: $ISO_OUTPUT"
