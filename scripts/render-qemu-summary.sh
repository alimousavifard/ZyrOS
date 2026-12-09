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
declare -A qemu_pre_reclaim_headroom=()
declare -A qemu_pre_cr3_transition_headroom=()
declare -A qemu_final_headroom=()
declare -A qemu_buddy_run_entry_headroom=()
declare -A qemu_buddy_alias_audit_headroom=()
declare -A qemu_buddy_nx_transition_headroom=()
declare -A qemu_buddy_final_audit_headroom=()

if [[ -n "$PROFILE_RESULT_FILE" && -f "$PROFILE_RESULT_FILE" ]]; then
  while IFS=$'\t' read -r profile runtime qmp_quit qemu_exit acceptance pre_reclaim_headroom pre_cr3_transition_headroom final_headroom buddy_run_entry_headroom buddy_alias_audit_headroom buddy_nx_transition_headroom buddy_final_audit_headroom; do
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
    qemu_pre_reclaim_headroom["$profile"]="${pre_reclaim_headroom:-—}"
    qemu_pre_cr3_transition_headroom["$profile"]="${pre_cr3_transition_headroom:-—}"
    qemu_final_headroom["$profile"]="${final_headroom:-—}"
    qemu_buddy_run_entry_headroom["$profile"]="${buddy_run_entry_headroom:-—}"
    qemu_buddy_alias_audit_headroom["$profile"]="${buddy_alias_audit_headroom:-—}"
    qemu_buddy_nx_transition_headroom["$profile"]="${buddy_nx_transition_headroom:-—}"
    qemu_buddy_final_audit_headroom["$profile"]="${buddy_final_audit_headroom:-—}"
  done < "$PROFILE_RESULT_FILE"
fi

{
  echo "## QEMU profile runtimes and bootstrap stack headroom"
  echo
  echo "| Profile | Runtime (seconds) | QMP quit sent | QEMU exit code | Pre-reclaim headroom (bytes) | Pre-CR3 headroom (bytes) | Buddy entry (bytes) | Alias audit (bytes) | NX transition (bytes) | Buddy final audit (bytes) | Final headroom (bytes) | Acceptance |"
  echo "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|"
  for profile in "${profiles[@]}"; do
    if [[ -n "${qemu_acceptance[$profile]:-}" ]]; then
      printf '| `%s` | %s | %s | %s | %s | %s | %s | %s | %s | %s | %s | %s |\n' \
        "$profile" \
        "${qemu_runtime[$profile]}" \
        "${qemu_qmp_quit[$profile]}" \
        "${qemu_exit_code[$profile]}" \
        "${qemu_pre_reclaim_headroom[$profile]}" \
        "${qemu_pre_cr3_transition_headroom[$profile]}" \
        "${qemu_buddy_run_entry_headroom[$profile]}" \
        "${qemu_buddy_alias_audit_headroom[$profile]}" \
        "${qemu_buddy_nx_transition_headroom[$profile]}" \
        "${qemu_buddy_final_audit_headroom[$profile]}" \
        "${qemu_final_headroom[$profile]}" \
        "${qemu_acceptance[$profile]}"
    else
      printf '| `%s` | — | — | — | — | — | — | — | — | — | — | NOT RUN |\n' "$profile"
    fi
  done
} >> "$SUMMARY_FILE"
