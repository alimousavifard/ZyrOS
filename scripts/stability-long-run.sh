#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# PERF-11 (ADR-105) long-run stability harness, strict
# verdict since FIX-01 (ADR-108), delegating since
# STB-01 (ADR-109) to the boot-loop suite in
# scripts/stability_suites.py: boot the production
# (serial) kernel in QEMU repeatedly on the same disk,
# drive the operator console to a clean shutdown each
# time, and fail on the first boot whose QEMU exit
# status, terminal record or operational record set is
# not exactly clean (scripts/check_stability_boot.py).
# A log merely containing "shutdown" never counts. The
# failed boot log is preserved under build/. Defaults
# are the 1-hour profile (3600 s wall clock, boots back
# to back); override with ZYROS_STABILITY_SECONDS for a
# shorter proof run, e.g.
# ZYROS_STABILITY_SECONDS=120 scripts/stability-long-run.sh
# The bounded in-CI proof is the 1000 spawn/reap host
# test (perf11_stability_1000_spawn_reap_cycles); this
# script is the wall-clock counterpart, not part of CI.
set -euo pipefail
cd "$(dirname "$0")/.."

SECONDS_TOTAL="${ZYROS_STABILITY_SECONDS:-3600}"
BOOT_TIMEOUT="${ZYROS_STABILITY_BOOT_TIMEOUT:-60}"

mkdir -p build
exec python3 scripts/stability_suites.py \
  --suite boot-loop \
  --seconds "$SECONDS_TOTAL" \
  --boot-timeout "$BOOT_TIMEOUT" \
  --disk build/zyros-disk.img
