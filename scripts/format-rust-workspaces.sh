#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MODE="${1:---check}"
mkdir -p build

case "$MODE" in
  --bootstrap)
    echo "[RUSTFMT] Applying canonical formatting to the Kernel workspace"
    cargo fmt --all
    echo "[RUSTFMT] Applying canonical formatting to the Hosted Platform workspace"
    cargo fmt --manifest-path platform/Cargo.toml --all

    echo "[RUSTFMT] Verifying Kernel workspace"
    cargo fmt --all -- --check
    echo "[RUSTFMT] Verifying Hosted Platform workspace"
    cargo fmt --manifest-path platform/Cargo.toml --all -- --check

    git diff --name-only -- '*.rs' | sort -u > build/rustfmt-changed-files.txt
    changed_count="$(wc -l < build/rustfmt-changed-files.txt | tr -d ' ')"
    echo "[RUSTFMT] formatted_source_files_changed=$changed_count"
    if [[ "$changed_count" -gt 0 ]]; then
      echo "[RUSTFMT] This is a one-time bootstrap. The full-source artifact captures the formatted working tree."
    else
      echo "[RUSTFMT] Source was already formatted."
    fi
    ;;
  --check)
    cargo fmt --all -- --check
    cargo fmt --manifest-path platform/Cargo.toml --all -- --check
    : > build/rustfmt-changed-files.txt
    ;;
  *)
    echo "usage: $0 [--bootstrap|--check]" >&2
    exit 2
    ;;
esac
