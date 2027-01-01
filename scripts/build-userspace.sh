#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# AD-07 (ADR-099): build the independent userspace workspace
# as static multi-page ELF64 images. The kernel build
# (build.rs) runs the same cargo invocation and embeds the
# hello/oksvc/netsvc/init images; this script is the
# standalone entry point.
#
# RUSTFLAGS is set explicitly because the repository-root
# .cargo/config.toml carries kernel-only rustflags (kernel
# linker script, kernel code model) that cargo would
# otherwise merge into this freestanding userspace build.
# An explicit RUSTFLAGS replaces, never merges with, the
# config-file rustflags.
set -euo pipefail

cd "$(dirname "$0")/.."

command -v cargo >/dev/null 2>&1 || {
  echo "cargo is required. Install Rust from https://rustup.rs/" >&2
  exit 1
}

RUSTFLAGS="-C relocation-model=static -C code-model=small -C no-redzone=yes" \
  cargo build --locked --offline --release \
  --manifest-path userspace/Cargo.toml \
  --target x86_64-unknown-none

echo
echo "Userspace built: zyros-hello, zyros-oksvc, zyros-netsvc, zyros-uidprobe, zyros-init (userspace/target/x86_64-unknown-none/release/)"
