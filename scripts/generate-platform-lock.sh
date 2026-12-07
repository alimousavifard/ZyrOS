#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ -f platform/Cargo.lock ]]; then
  echo "platform/Cargo.lock already exists; validate it with cargo metadata --locked." >&2
  cargo metadata --manifest-path platform/Cargo.toml --locked --format-version 1 >/dev/null
  echo "Existing platform lockfile is valid."
  exit 0
fi

cargo generate-lockfile --manifest-path platform/Cargo.toml
cargo metadata --manifest-path platform/Cargo.toml --locked --format-version 1 >/dev/null

echo "Generated and validated platform/Cargo.lock. Review and commit this exact file."
