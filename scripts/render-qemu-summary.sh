#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

PROFILE_RESULT_FILE="${QEMU_PROFILE_SUMMARY_FILE:-}"
SUMMARY_FILE="${GITHUB_STEP_SUMMARY:-}"

if [[ -z "$SUMMARY_FILE" ]]; then
  echo "GITHUB_STEP_SUMMARY must point to the summary output file." >&2
  exit 2
fi

profiles=(normal exception ist cr3-rollback hhdm-nx-rollback)
declare -A qemu_runtime=()
declare -A qemu_qmp_quit=()
declare -A qemu_exit_code=()
declare -A qemu_acceptance=()

if [[ -n "$PROFILE_RESULT_FILE" && -f "$PROFILE_RESULT_FILE" ]]; then
  while IFS=$'\t' read -r profile runtime qmp_quit qemu_exit acceptance; do
    [[ -n "${profile:-}" ]] || continue
    case "$profile" in
      normal|exception|ist|cr3-rollback|hhdm-nx-rollback) ;;
      *)
        echo "Ignoring unknown QEMU profile in summary: $profile" >&2
        continue
        ;;
    esac
    qemu_runtime["$profile"]="${runtime:-—}"
    qemu_qmp_quit["$profile"]="${qmp_quit:-—}"
    qemu_exit_code["$profile"]="${qemu_exit:-—}"
    qemu_acceptance["$profile"]="${acceptance:-INCOMPLETE}"
  done < "$PROFILE_RESULT_FILE"
fi

{
  echo "## QEMU profile runtimes"
  echo
  echo "| Profile | Runtime (seconds) | QMP quit sent | QEMU exit code | Acceptance |"
  echo "|---|---:|---:|---:|---|"
  for profile in "${profiles[@]}"; do
    if [[ -n "${qemu_acceptance[$profile]:-}" ]]; then
      printf '| `%s` | %s | %s | %s | %s |\n' \
        "$profile" \
        "${qemu_runtime[$profile]}" \
        "${qemu_qmp_quit[$profile]}" \
        "${qemu_exit_code[$profile]}" \
        "${qemu_acceptance[$profile]}"
    else
      printf '| `%s` | — | — | — | NOT RUN |\n' "$profile"
    fi
  done
} >> "$SUMMARY_FILE"
