#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
MODE="${1:-fast}"

usage() {
  cat <<'EOF'
Usage: bash scripts/dev-check.sh [fast|host|kernel]

  fast    Python regressions, metadata, Rustfmt and Git whitespace checks
  host    fast + memory-core and hosted-platform tests/checks/Clippy
  kernel  fast + release Kernel build, ELF/W^X audit and ELF footprint report

These are focused local feedback loops, not a replacement for full CI/QEMU.
EOF
}

run() {
  printf '\n>>> %s\n' "$*"
  "$@"
}

fast_checks() {
  run python3 -m unittest discover -s tests -p 'test_*.py' -v
  run python3 scripts/check-project-metadata.py
  run bash scripts/format-rust-workspaces.sh --check
  if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    run git diff HEAD --check
  else
    echo '[SKIP] Git whitespace check: no Git working tree is present.'
  fi
}

case "$MODE" in
  fast)
    fast_checks
    ;;
  host)
    fast_checks
    run cargo test --locked -p zyros-memory-core --target x86_64-unknown-linux-gnu
    run cargo test --locked -p zyros-device-model --target x86_64-unknown-linux-gnu
    run cargo check --locked -p zyros-device-model --target x86_64-unknown-none
    run cargo check --locked -p zyros-memory-core --target x86_64-unknown-none
    run cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
    run cargo clippy --locked -p zyros-memory-core --all-targets --target x86_64-unknown-linux-gnu
    run cargo clippy --manifest-path platform/Cargo.toml --workspace --all-targets --locked --target x86_64-unknown-linux-gnu
    ;;
  kernel)
    fast_checks
    run bash scripts/build.sh
    run bash scripts/check-elf-segments.sh target/x86_64-unknown-none/release/zyros-kernel
    source_commit="$(git rev-parse HEAD 2>/dev/null || printf 'working-tree')"
    if git status --porcelain 2>/dev/null | grep -q .; then
      source_commit="${source_commit}-dirty"
    fi
    run python3 scripts/resource_footprint.py \
      --elf target/x86_64-unknown-none/release/zyros-kernel \
      --linker-map target/x86_64-unknown-none/release/zyros-kernel.map \
      --output-dir build/resource-footprint \
      --source-commit "$source_commit" \
      --ci-run-id local \
      --toolchain "$(rustc --version)" \
      --target-triple x86_64-unknown-none \
      --build-profile release \
      --qemu-guest-ram-mib 256
    run python3 scripts/resource_workspace_inventory.py \
      --footprint-json build/resource-footprint/resource-footprint.json \
      --symbols-file build/resource-footprint/symbols.txt \
      --manifest docs/resource-workspaces.json \
      --output-dir build/resource-footprint
    ;;
  -h|--help|help)
    usage
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac
