#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ -f platform/Cargo.lock ]]; then
  echo "platform/Cargo.lock already exists; review/update it deliberately with cargo update." >&2
  exit 1
fi

cargo generate-lockfile --manifest-path platform/Cargo.toml
cargo metadata --manifest-path platform/Cargo.toml --locked --format-version 1 >/dev/null

echo "Generated and validated platform/Cargo.lock. Review and commit it before enabling --locked in platform CI."
