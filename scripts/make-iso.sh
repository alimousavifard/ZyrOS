#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

# Keep the bootloader external to the ZyrOS kernel, but pin its version and
# verify the official binary release before using it.
LIMINE_VERSION="12.11.3"
LIMINE_SHA256="1bd3116e73f58024abd4b288e6045aa5b2b74a3be5326820c7b06a0a9a6d30e6"
LIMINE_DIR="build/limine-binary"
LIMINE_ARCHIVE="build/limine-binary.tar.gz"
KERNEL="target/x86_64-unknown-none/release/zyros-kernel"
ISO_ROOT="build/iso-root"

for tool in cargo curl make sha256sum tar xorriso; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "Missing required tool: $tool" >&2
    exit 1
  }
done

if [[ ! -f "$KERNEL" ]]; then
  ./scripts/build.sh
fi

mkdir -p build
curl --fail --location --retry 3 --retry-delay 2 \
  --output "$LIMINE_ARCHIVE" \
  "https://github.com/Limine-Bootloader/Limine/releases/download/v${LIMINE_VERSION}/limine-binary.tar.gz"

printf '%s  %s\n' "$LIMINE_SHA256" "$LIMINE_ARCHIVE" | sha256sum --check

rm -rf "$LIMINE_DIR"
tar -xzf "$LIMINE_ARCHIVE" -C build

if [[ ! -d "$LIMINE_DIR" ]]; then
  echo "Expected Limine directory not found: $LIMINE_DIR" >&2
  exit 1
fi

make -C "$LIMINE_DIR"

for file in limine limine-bios.sys limine-bios-cd.bin limine-uefi-cd.bin BOOTX64.EFI; do
  test -f "$LIMINE_DIR/$file" || {
    echo "Missing $LIMINE_DIR/$file in Limine v${LIMINE_VERSION}" >&2
    exit 1
  }
done

rm -rf "$ISO_ROOT"
mkdir -p "$ISO_ROOT/boot/limine" "$ISO_ROOT/EFI/BOOT"

cp "$KERNEL" "$ISO_ROOT/boot/zyros-kernel"
cp boot/limine.conf "$ISO_ROOT/boot/limine/limine.conf"
cp "$LIMINE_DIR/limine-bios.sys" "$ISO_ROOT/boot/limine/limine-bios.sys"
cp "$LIMINE_DIR/limine-bios-cd.bin" "$ISO_ROOT/boot/limine/limine-bios-cd.bin"
cp "$LIMINE_DIR/limine-uefi-cd.bin" "$ISO_ROOT/boot/limine/limine-uefi-cd.bin"
cp "$LIMINE_DIR/BOOTX64.EFI" "$ISO_ROOT/EFI/BOOT/BOOTX64.EFI"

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
