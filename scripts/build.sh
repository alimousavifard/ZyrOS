#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

command -v rustup >/dev/null 2>&1 || {
  echo "rustup is required. Install Rust from https://rustup.rs/" >&2
  exit 1
}

rustup target add x86_64-unknown-none
cargo build --release

echo
echo "Kernel built: target/x86_64-unknown-none/release/zyros-kernel"
