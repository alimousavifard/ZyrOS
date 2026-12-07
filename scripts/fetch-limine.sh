#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

cd "$(dirname "$0")/.."

LIMINE_DIR="${LIMINE_DIR:-tools/limine}"
LIMINE_VERSION="v12.11.3"
ARCHIVE_NAME="limine-binary.tar.gz"
ARCHIVE_SHA256="1bd3116e73f58024abd4b288e6045aa5b2b74a3be5326820c7b06a0a9a6d30e6"
ARCHIVE_URL="https://github.com/Limine-Bootloader/Limine/releases/download/${LIMINE_VERSION}/${ARCHIVE_NAME}"

required_files=(
  limine
  limine-bios.sys
  limine-bios-cd.bin
  limine-uefi-cd.bin
  BOOTX64.EFI
)

is_complete=true
for file in "${required_files[@]}"; do
  if [[ ! -s "$LIMINE_DIR/$file" ]]; then
    is_complete=false
    break
  fi
done

if [[ "$is_complete" == true && -x "$LIMINE_DIR/limine" ]]; then
  echo "Limine ${LIMINE_VERSION} already available in ${LIMINE_DIR}."
  exit 0
fi

for tool in curl tar make sha256sum; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "Missing required tool for Limine bootstrap: $tool" >&2
    exit 1
  }
done

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

archive_path="$tmp_dir/$ARCHIVE_NAME"

echo "Downloading official Limine ${LIMINE_VERSION} binary release..."
curl --fail --location --retry 3 --retry-delay 1 \
  --proto '=https' --tlsv1.2 \
  "$ARCHIVE_URL" \
  --output "$archive_path"

echo "Verifying Limine release archive SHA-256..."
printf '%s  %s\n' "$ARCHIVE_SHA256" "$archive_path" | sha256sum --check -

echo "Extracting Limine binary release..."
tar -xzf "$archive_path" -C "$tmp_dir"

source_dir="$tmp_dir/limine-binary"
if [[ ! -d "$source_dir" ]]; then
  echo "Unexpected Limine archive layout: expected $source_dir" >&2
  find "$tmp_dir" -maxdepth 2 -type f -print >&2 || true
  exit 1
fi

echo "Building the host-side Limine utility..."
make -C "$source_dir"

for file in "${required_files[@]}"; do
  if [[ ! -s "$source_dir/$file" ]]; then
    echo "Official Limine archive/build did not produce required file: $file" >&2
    exit 1
  fi
done

mkdir -p "$LIMINE_DIR"
for file in "${required_files[@]}"; do
  install -m 0644 "$source_dir/$file" "$LIMINE_DIR/$file"
done
chmod 0755 "$LIMINE_DIR/limine"

echo "Limine ${LIMINE_VERSION} is ready in ${LIMINE_DIR}."
