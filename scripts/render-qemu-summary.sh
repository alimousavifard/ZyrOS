#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

PROFILE_RESULT_FILE="${QEMU_PROFILE_SUMMARY_FILE:-}"
SUMMARY_FILE="${GITHUB_STEP_SUMMARY:-}"

if [[ -z "$SUMMARY_FILE" ]]; then
  echo "GITHUB_STEP_SUMMARY must point to the summary output file." >&2
  exit 2
fi

profiles=(normal exception ist cr3-rollback hhdm-nx-rollback buddy-capacity-free-blocks buddy-capacity-bitmap buddy-capacity-prepared-descriptors buddy-capacity-committed-descriptors lapic-version lapic-isr lapic-restore lapic-countdown lapic-calibration lapic-prediction lapic-expiry lapic-delivery-prep lapic-delivery kernel-heap kernel-threads lapic-periodic kernel-sched kernel-sched-policy cr3-sustained cr3-scheduler user-mode user-process user-preempt unified-sched ioapic-discovery ioapic-mask irq-entry irq-timer pm-clock)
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
declare -A qemu_nx_commit_entry=()
declare -A qemu_nx_commit_snapshots=()
declare -A qemu_nx_commit_plans=()
declare -A qemu_nx_commit_prewrite=()
declare -A qemu_nx_commit_ptes_published=()
declare -A qemu_nx_commit_tlb_complete=()
declare -A qemu_nx_commit_ptes_verified=()
declare -A qemu_nx_commit_alias_audit=()
declare -A qemu_nx_commit_complete=()
declare -A qemu_nx_probe_entry=()
declare -A qemu_nx_probe_snapshots=()
declare -A qemu_nx_probe_plans=()
declare -A qemu_nx_probe_prewrite=()
declare -A qemu_nx_probe_ptes_published=()
declare -A qemu_nx_probe_fault=()
declare -A qemu_nx_probe_rollback_ptes_validated=()
declare -A qemu_nx_probe_rollback_ptes_restored=()
declare -A qemu_nx_probe_rollback_tlb=()
declare -A qemu_nx_probe_rollback_translations=()
declare -A qemu_nx_probe_rollback_alias_audit=()
declare -A qemu_active_table_nx_commit_min_headroom=()
declare -A qemu_active_table_nx_rollback_min_headroom=()

if [[ -n "$PROFILE_RESULT_FILE" && -f "$PROFILE_RESULT_FILE" ]]; then
  while IFS=$'\t' read -r profile runtime qmp_quit qemu_exit acceptance pre_reclaim_headroom pre_cr3_transition_headroom final_headroom buddy_run_entry_headroom buddy_alias_audit_headroom buddy_nx_transition_headroom buddy_final_audit_headroom nx_commit_entry nx_commit_snapshots nx_commit_plans nx_commit_prewrite nx_commit_ptes_published nx_commit_tlb_complete nx_commit_ptes_verified nx_commit_alias_audit nx_commit_complete nx_probe_entry nx_probe_snapshots nx_probe_plans nx_probe_prewrite nx_probe_ptes_published nx_probe_fault nx_probe_rollback_ptes_validated nx_probe_rollback_ptes_restored nx_probe_rollback_tlb nx_probe_rollback_translations nx_probe_rollback_alias_audit active_table_nx_commit_min active_table_nx_rollback_min; do
    [[ -n "${profile:-}" ]] || continue
    case "$profile" in
      normal|exception|ist|cr3-rollback|hhdm-nx-rollback|buddy-capacity-free-blocks|buddy-capacity-bitmap|buddy-capacity-prepared-descriptors|buddy-capacity-committed-descriptors|lapic-version|lapic-isr|lapic-restore|lapic-countdown|lapic-calibration|lapic-prediction|lapic-expiry|lapic-delivery-prep|lapic-delivery|kernel-heap|kernel-threads|lapic-periodic|kernel-sched|kernel-sched-policy|cr3-sustained|cr3-scheduler|user-mode|user-process|user-preempt|unified-sched|ioapic-discovery|ioapic-mask|irq-entry|irq-timer|pm-clock) ;;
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
    qemu_nx_commit_entry["$profile"]="${nx_commit_entry:-—}"
    qemu_nx_commit_snapshots["$profile"]="${nx_commit_snapshots:-—}"
    qemu_nx_commit_plans["$profile"]="${nx_commit_plans:-—}"
    qemu_nx_commit_prewrite["$profile"]="${nx_commit_prewrite:-—}"
    qemu_nx_commit_ptes_published["$profile"]="${nx_commit_ptes_published:-—}"
    qemu_nx_commit_tlb_complete["$profile"]="${nx_commit_tlb_complete:-—}"
    qemu_nx_commit_ptes_verified["$profile"]="${nx_commit_ptes_verified:-—}"
    qemu_nx_commit_alias_audit["$profile"]="${nx_commit_alias_audit:-—}"
    qemu_nx_commit_complete["$profile"]="${nx_commit_complete:-—}"
    qemu_nx_probe_entry["$profile"]="${nx_probe_entry:-—}"
    qemu_nx_probe_snapshots["$profile"]="${nx_probe_snapshots:-—}"
    qemu_nx_probe_plans["$profile"]="${nx_probe_plans:-—}"
    qemu_nx_probe_prewrite["$profile"]="${nx_probe_prewrite:-—}"
    qemu_nx_probe_ptes_published["$profile"]="${nx_probe_ptes_published:-—}"
    qemu_nx_probe_fault["$profile"]="${nx_probe_fault:-—}"
    qemu_nx_probe_rollback_ptes_validated["$profile"]="${nx_probe_rollback_ptes_validated:-—}"
    qemu_nx_probe_rollback_ptes_restored["$profile"]="${nx_probe_rollback_ptes_restored:-—}"
    qemu_nx_probe_rollback_tlb["$profile"]="${nx_probe_rollback_tlb:-—}"
    qemu_nx_probe_rollback_translations["$profile"]="${nx_probe_rollback_translations:-—}"
    qemu_nx_probe_rollback_alias_audit["$profile"]="${nx_probe_rollback_alias_audit:-—}"
    qemu_active_table_nx_commit_min_headroom["$profile"]="${active_table_nx_commit_min:-—}"
    qemu_active_table_nx_rollback_min_headroom["$profile"]="${active_table_nx_rollback_min:-—}"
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

  echo
  echo "## HHDM NX commit Stack checkpoints"
  echo
  echo "| Profile | Entry | Snapshots | TLB plans | Pre-write validation | PTE publication | TLB invalidation | PTE verification | Alias audit | Complete |"
  echo "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
  for profile in "${profiles[@]}"; do
    if [[ -n "${qemu_acceptance[$profile]:-}" ]]; then
      printf '| `%s` | %s | %s | %s | %s | %s | %s | %s | %s | %s |\n' \
        "$profile" \
        "${qemu_nx_commit_entry[$profile]}" \
        "${qemu_nx_commit_snapshots[$profile]}" \
        "${qemu_nx_commit_plans[$profile]}" \
        "${qemu_nx_commit_prewrite[$profile]}" \
        "${qemu_nx_commit_ptes_published[$profile]}" \
        "${qemu_nx_commit_tlb_complete[$profile]}" \
        "${qemu_nx_commit_ptes_verified[$profile]}" \
        "${qemu_nx_commit_alias_audit[$profile]}" \
        "${qemu_nx_commit_complete[$profile]}"
    else
      printf '| `%s` | — | — | — | — | — | — | — | — | — |\n' "$profile"
    fi
  done

  echo
  echo "## HHDM NX rollback-probe Stack checkpoints"
  echo
  echo "| Profile | Entry | Snapshots | TLB plans | Pre-write validation | PTE publication | Fault injection | Rollback PTE validation | PTE restore | TLB restore | Translation verification | Alias audit verification |"
  echo "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
  for profile in "${profiles[@]}"; do
    if [[ -n "${qemu_acceptance[$profile]:-}" ]]; then
      printf '| `%s` | %s | %s | %s | %s | %s | %s | %s | %s | %s | %s | %s |\n' \
        "$profile" \
        "${qemu_nx_probe_entry[$profile]}" \
        "${qemu_nx_probe_snapshots[$profile]}" \
        "${qemu_nx_probe_plans[$profile]}" \
        "${qemu_nx_probe_prewrite[$profile]}" \
        "${qemu_nx_probe_ptes_published[$profile]}" \
        "${qemu_nx_probe_fault[$profile]}" \
        "${qemu_nx_probe_rollback_ptes_validated[$profile]}" \
        "${qemu_nx_probe_rollback_ptes_restored[$profile]}" \
        "${qemu_nx_probe_rollback_tlb[$profile]}" \
        "${qemu_nx_probe_rollback_translations[$profile]}" \
        "${qemu_nx_probe_rollback_alias_audit[$profile]}"
    else
      printf '| `%s` | — | — | — | — | — | — | — | — | — | — | — |\n' "$profile"
    fi
  done

  echo
  echo "## Active page-table HHDM NX stack headroom"
  echo
  echo "| Profile | Commit minimum headroom (bytes) | Rollback-probe minimum headroom (bytes) |"
  echo "|---|---:|---:|"
  for profile in "${profiles[@]}"; do
    if [[ -n "${qemu_acceptance[$profile]:-}" ]]; then
      printf '| `%s` | %s | %s |\n' \
        "$profile" \
        "${qemu_active_table_nx_commit_min_headroom[$profile]}" \
        "${qemu_active_table_nx_rollback_min_headroom[$profile]}"
    else
      printf '| `%s` | — | — |\n' "$profile"
    fi
  done
} >> "$SUMMARY_FILE"
