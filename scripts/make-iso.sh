#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

LIMINE_DIR="${LIMINE_DIR:-tools/limine}"
KERNEL="target/x86_64-unknown-none/release/zyros-kernel"
ISO_ROOT="build/iso-root"

for tool in cargo xorriso; do
  command -v "$tool" >/dev/null 2>&1 || { echo "Missing required tool: $tool" >&2; exit 1; }
done

for file in limine limine-bios.sys limine-bios-cd.bin limine-uefi-cd.bin BOOTX64.EFI; do
  test -f "$LIMINE_DIR/$file" || {
    echo "Missing $LIMINE_DIR/$file. See tools/limine/README.md" >&2
    exit 1
  }
done

if [[ ! -f "$KERNEL" ]]; then
  ./scripts/build.sh
fi

rm -rf "$ISO_ROOT"
mkdir -p "$ISO_ROOT/boot/limine" "$ISO_ROOT/EFI/BOOT"

cp "$KERNEL" "$ISO_ROOT/boot/zyros-kernel"
cp boot/limine.conf "$ISO_ROOT/boot/limine/limine.conf"
cp "$LIMINE_DIR/limine-bios.sys" "$ISO_ROOT/boot/limine/limine-bios.sys"
cp "$LIMINE_DIR/limine-bios-cd.bin" "$ISO_ROOT/boot/limine/limine-bios-cd.bin"
cp "$LIMINE_DIR/limine-uefi-cd.bin" "$ISO_ROOT/boot/limine/limine-uefi-cd.bin"
cp "$LIMINE_DIR/BOOTX64.EFI" "$ISO_ROOT/EFI/BOOT/BOOTX64.EFI"

mkdir -p build
xorriso -as mkisofs -R -r -J \
  -b boot/limine/limine-bios-cd.bin \
  -no-emul-boot -boot-load-size 4 -boot-info-table -hfsplus \
  -apm-block-size 2048 \
  --efi-boot boot/limine/limine-uefi-cd.bin \
  --efi-boot-part --efi-boot-image --protective-msdos-label \
  "$ISO_ROOT" -o build/zyros.iso

"$LIMINE_DIR/limine" bios-install build/zyros.iso

echo
echo "ISO created: build/zyros.iso"
