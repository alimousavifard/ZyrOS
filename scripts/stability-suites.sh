#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# STB-01 (ADR-109): thin wrapper over the stability
# suites driver. See scripts/stability_suites.py.
#   scripts/stability-suites.sh --suite churn --count 25
#   scripts/stability-suites.sh --suite idle --seconds 600
set -euo pipefail
cd "$(dirname "$0")/.."
exec python3 scripts/stability_suites.py "$@"
