#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail

cd "$(dirname "$0")/.."

ISO="${QEMU_TEST_ISO:-build/zyros.iso}"
TIMEOUT_SECONDS="${QEMU_TEST_TIMEOUT_SECONDS:-30}"
LOG_PREFIX="${QEMU_TEST_LOG_PREFIX:-qemu}"
# Only isolated masked-timer proofs can opt into instruction time.
# Other guests retain their normal clock and interrupt-delivery conditions.
# The isolated calibration and prediction profiles default to
# instruction time: on hosted TCG runners the wall-clock PM/LAPIC
# ratio in the cold isolated image rejected consistently (PR #91)
# while the same probe in the warm normal-boot image passed, even
# after lengthening the measured windows to 16 ms. Instruction
# time makes the virtual-clock ratio deterministic; the rate
# interval and bracket requirements are unchanged.
CLOCK_ARGS=()
case "${QEMU_EXPIRY_CLOCK:-default}" in
  default)
    case "$LOG_PREFIX" in
      qemu-lapic-calibration|qemu-lapic-prediction)
        CLOCK_ARGS=(-icount shift=5,align=off,sleep=off)
        echo "[QEMU] $LOG_PREFIX uses instruction time (32 ns/instruction)"
        ;;
    esac
    ;;
  icount)
    if [[ "$LOG_PREFIX" != qemu-lapic-expiry ]]; then
      echo "Instruction time requires the isolated LAPIC expiry profile" >&2
      exit 2
    fi
    CLOCK_ARGS=(-icount shift=5,align=off,sleep=off)
    echo "[QEMU] LAPIC expiry uses instruction time (32 ns/instruction)"
    ;;
  *) echo "Unsupported QEMU_EXPIRY_CLOCK" >&2; exit 2 ;;
esac
EXPECT_EXCEPTION_TEST="${QEMU_EXPECT_EXCEPTION_TEST:-0}"
EXPECT_CR3_ROLLBACK_TEST="${QEMU_EXPECT_CR3_ROLLBACK_TEST:-0}"
EXPECT_IST_TEST="${QEMU_EXPECT_IST_TEST:-0}"
EXPECT_HHDM_NX_ROLLBACK_TEST="${QEMU_EXPECT_HHDM_NX_ROLLBACK_TEST:-0}"
EXPECT_BUDDY_PAGE_TABLE_TEST="${QEMU_EXPECT_BUDDY_PAGE_TABLE_TEST:-0}"
EXPECT_RUNTIME_ALLOCATOR_TELEMETRY="${QEMU_EXPECT_RUNTIME_ALLOCATOR_TELEMETRY:-0}"
case "$EXPECT_BUDDY_PAGE_TABLE_TEST" in
  0|1) ;;
  *)
    echo "Unsupported Buddy page-table validation expectation: $EXPECT_BUDDY_PAGE_TABLE_TEST" >&2
    exit 2
    ;;
esac
case "$EXPECT_RUNTIME_ALLOCATOR_TELEMETRY" in
  0|1) ;;
  *)
    echo "Unsupported runtime allocator telemetry expectation: $EXPECT_RUNTIME_ALLOCATOR_TELEMETRY" >&2
    exit 2
    ;;
esac
EXPECT_BUDDY_CAPACITY_FALLBACK="${QEMU_EXPECT_BUDDY_CAPACITY_FALLBACK:-}"
EXPECT_ACPI_RSDP="${QEMU_EXPECT_ACPI_RSDP:-0}"
EXPECT_ACPI_ROOT_TABLE="${QEMU_EXPECT_ACPI_ROOT_TABLE:-0}"
EXPECT_ACPI_PLATFORM_TABLES="${QEMU_EXPECT_ACPI_PLATFORM_TABLES:-0}"
SERIAL_LOG="build/${LOG_PREFIX}-serial.log"
DEBUGCON_LOG="build/${LOG_PREFIX}-debugcon.log"
QEMU_LOG="build/${LOG_PREFIX}-debug.log"
QEMU_STDOUT_LOG="build/${LOG_PREFIX}-stdout.log"
QMP_SOCKET="build/${LOG_PREFIX}-qmp.sock"
# Surface the failing profile and serial tail as a GitHub annotation
# so hosted failures are diagnosable without log access. The exit
# status is preserved exactly.
annotate_failure() {
  local status=$?
  if [[ "$status" -ne 0 && "${GITHUB_ACTIONS:-}" == "true" ]]; then
    local tail_lines=""
    if [[ -f "$SERIAL_LOG" ]]; then
      tail_lines="$(tail -n 6 "$SERIAL_LOG" | tr -d '\r' | sed 's/%/%25/g' | paste -sd'|' -)"
    fi
    echo "::error title=QEMU ${LOG_PREFIX} status=${status} tail=${tail_lines:0:180}::status=${status} serial_tail=${tail_lines:0:900}"
  fi
  exit "$status"
}
trap annotate_failure EXIT
QEMU_ELAPSED_SECONDS=0
QMP_QUIT_SENT=0
QEMU_STATUS="not-started"
PROFILE_ACCEPTANCE="INCOMPLETE"
case "$EXPECT_BUDDY_CAPACITY_FALLBACK" in
  ""|free-blocks|bitmap|prepared-descriptors|committed-descriptors) ;;
  *)
    echo "Unsupported QEMU Buddy capacity fallback expectation: $EXPECT_BUDDY_CAPACITY_FALLBACK" >&2
    exit 2
    ;;
esac
if [[ "$EXPECT_HHDM_NX_ROLLBACK_TEST" == "1" && "$EXPECT_BUDDY_PAGE_TABLE_TEST" != "1" ]]; then
  echo "HHDM NX rollback validation requires the Buddy page-table validation feature." >&2
  exit 2
fi
PROFILE_RESULT_FILE="${QEMU_PROFILE_SUMMARY_FILE:-}"
STACK_PRE_RECLAIM_HEADROOM_BYTES="—"
STACK_PRE_CR3_TRANSITION_HEADROOM_BYTES="—"
STACK_FINAL_HEADROOM_BYTES="—"
STACK_BUDDY_RUN_ENTRY_HEADROOM_BYTES="—"
STACK_BUDDY_ALIAS_AUDIT_HEADROOM_BYTES="—"
STACK_BUDDY_NX_TRANSITION_HEADROOM_BYTES="—"
STACK_BUDDY_FINAL_AUDIT_HEADROOM_BYTES="—"
STACK_NX_COMMIT_ENTRY_HEADROOM_BYTES="—"
STACK_NX_COMMIT_SNAPSHOTS_HEADROOM_BYTES="—"
STACK_NX_COMMIT_PLANS_HEADROOM_BYTES="—"
STACK_NX_COMMIT_PREWRITE_HEADROOM_BYTES="—"
STACK_NX_COMMIT_PTES_PUBLISHED_HEADROOM_BYTES="—"
STACK_NX_COMMIT_TLB_COMPLETE_HEADROOM_BYTES="—"
STACK_NX_COMMIT_PTES_VERIFIED_HEADROOM_BYTES="—"
STACK_NX_COMMIT_ALIAS_AUDIT_HEADROOM_BYTES="—"
STACK_NX_COMMIT_COMPLETE_HEADROOM_BYTES="—"
STACK_NX_PROBE_ENTRY_HEADROOM_BYTES="—"
STACK_NX_PROBE_SNAPSHOTS_HEADROOM_BYTES="—"
STACK_NX_PROBE_PLANS_HEADROOM_BYTES="—"
STACK_NX_PROBE_PREWRITE_HEADROOM_BYTES="—"
STACK_NX_PROBE_PTES_PUBLISHED_HEADROOM_BYTES="—"
STACK_NX_PROBE_FAULT_HEADROOM_BYTES="—"
STACK_NX_PROBE_ROLLBACK_PTES_VALIDATED_HEADROOM_BYTES="—"
STACK_NX_PROBE_ROLLBACK_PTES_RESTORED_HEADROOM_BYTES="—"
STACK_NX_PROBE_ROLLBACK_TLB_HEADROOM_BYTES="—"
STACK_NX_PROBE_ROLLBACK_TRANSLATIONS_HEADROOM_BYTES="—"
STACK_NX_PROBE_ROLLBACK_ALIAS_AUDIT_HEADROOM_BYTES="—"
STACK_ACTIVE_TABLE_NX_COMMIT_MIN_HEADROOM_BYTES="—"
STACK_ACTIVE_TABLE_NX_ROLLBACK_MIN_HEADROOM_BYTES="—"
declare -A STACK_HEADROOM_BY_PHASE=()

record_qemu_profile_result() {
  local script_status="$1"
  local acceptance="FAIL (exit ${script_status})"

  if [[ "$script_status" -eq 0 && "$PROFILE_ACCEPTANCE" == "PASS" ]]; then
    acceptance="PASS"
  fi

  if [[ -n "$PROFILE_RESULT_FILE" ]]; then
    local -a summary_fields=(
      "${LOG_PREFIX#qemu-}"
      "$QEMU_ELAPSED_SECONDS"
      "$QMP_QUIT_SENT"
      "$QEMU_STATUS"
      "$acceptance"
      "$STACK_PRE_RECLAIM_HEADROOM_BYTES"
      "$STACK_PRE_CR3_TRANSITION_HEADROOM_BYTES"
      "$STACK_FINAL_HEADROOM_BYTES"
      "$STACK_BUDDY_RUN_ENTRY_HEADROOM_BYTES"
      "$STACK_BUDDY_ALIAS_AUDIT_HEADROOM_BYTES"
      "$STACK_BUDDY_NX_TRANSITION_HEADROOM_BYTES"
      "$STACK_BUDDY_FINAL_AUDIT_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_ENTRY_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_SNAPSHOTS_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_PLANS_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_PREWRITE_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_PTES_PUBLISHED_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_TLB_COMPLETE_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_PTES_VERIFIED_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_ALIAS_AUDIT_HEADROOM_BYTES"
      "$STACK_NX_COMMIT_COMPLETE_HEADROOM_BYTES"
      "$STACK_NX_PROBE_ENTRY_HEADROOM_BYTES"
      "$STACK_NX_PROBE_SNAPSHOTS_HEADROOM_BYTES"
      "$STACK_NX_PROBE_PLANS_HEADROOM_BYTES"
      "$STACK_NX_PROBE_PREWRITE_HEADROOM_BYTES"
      "$STACK_NX_PROBE_PTES_PUBLISHED_HEADROOM_BYTES"
      "$STACK_NX_PROBE_FAULT_HEADROOM_BYTES"
      "$STACK_NX_PROBE_ROLLBACK_PTES_VALIDATED_HEADROOM_BYTES"
      "$STACK_NX_PROBE_ROLLBACK_PTES_RESTORED_HEADROOM_BYTES"
      "$STACK_NX_PROBE_ROLLBACK_TLB_HEADROOM_BYTES"
      "$STACK_NX_PROBE_ROLLBACK_TRANSLATIONS_HEADROOM_BYTES"
      "$STACK_NX_PROBE_ROLLBACK_ALIAS_AUDIT_HEADROOM_BYTES"
      "$STACK_ACTIVE_TABLE_NX_COMMIT_MIN_HEADROOM_BYTES"
      "$STACK_ACTIVE_TABLE_NX_ROLLBACK_MIN_HEADROOM_BYTES"
    )
    local IFS=$'\t'
    printf '%s\n' "${summary_fields[*]}" >> "$PROFILE_RESULT_FILE" || true
  fi
}

# GITHUB_STEP_SUMMARY is isolated per step. Persist one compact result per
# profile in RUNNER_TEMP; the always-run finalizer renders the combined table.
# NW-04: never leave a UDP peer behind on an early exit;
# an orphan could send into a later run's hostfwd port.
# The exit status is captured before the kill so the
# profile summary records the script's real status.
UDP_PEER_PID=""
kill_udp_peer() {
  if [[ -n "$UDP_PEER_PID" ]]; then
    kill "$UDP_PEER_PID" 2>/dev/null || true
    UDP_PEER_PID=""
  fi
}
trap 'status=$?; kill_udp_peer; record_qemu_profile_result "$status"' EXIT

for tool in qemu-system-x86_64 timeout ps python3; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "Missing required tool: $tool" >&2
    exit 1
  }
done

test -f "$ISO" || {
  echo "Missing $ISO. Build the ISO first." >&2
  exit 1
}

mkdir -p build
rm -f "$SERIAL_LOG" "$DEBUGCON_LOG" "$QEMU_LOG" "$QEMU_STDOUT_LOG" "$QMP_SOCKET"

# Select a terminal marker that is emitted only after the profile's final
# acceptance operation. The complete marker audit below remains authoritative.
COMPLETION_LOG="$SERIAL_LOG"
COMPLETION_MARKER='[ OK ] ZyrOS is alive. CPU halted safely.'
if [[ "$EXPECT_CR3_ROLLBACK_TEST" == "1" ]]; then
  COMPLETION_LOG="$DEBUGCON_LOG"
  COMPLETION_MARKER='[DEBUG] ZYROS_CR3_ROLLBACK_RESUMED'
elif [[ "$EXPECT_EXCEPTION_TEST" == "1" ]]; then
  COMPLETION_MARKER='[PANIC] ZyrOS halted after a CPU exception.'
elif [[ "$EXPECT_IST_TEST" == "1" ]]; then
  COMPLETION_MARKER='[ OK ] Dedicated IST1 stack switch verified'
fi

# NV-07: the normal profile carries a legacy virtio-blk disk
# and boots twice on it. Boot 1 runs on a fresh image (note
# empty, boot_count=1, writes the note); the audited main run
# is boot 2 on the same image (note present, boot_count=2),
# which is the scripted-reboot persistence proof the runtime
# checker replays from build/qemu-normal-boot1.log plus the
# normal serial log. No ci.yml change: the disk and both runs
# live here. QEMU_TEST_DISK_IMAGE overrides the image path
# (local controls); the fresh-image boot 1 still runs unless
# QEMU_TEST_SKIP_BOOT1=1 (corruption/reuse controls).
DISK_ARGS=()
# NW-02: the normal profile also carries a legacy
# virtio-net NIC on QEMU user-net (slirp) with a fixed
# guest MAC for record stability. The kernel ARP
# self-test talks to the slirp gateway (10.0.2.2)
# internally; no host network is involved.
# NW-04 adds loopback UDP host forwarding
# (127.0.0.1:17777 -> guest 7777) and the deterministic
# host peer in scripts/udp_echo_peer.py: it waits for
# each `udp: waiting` ready line in the serial log,
# sends malformed + exact datagrams, and requires
# byte-exact echoes. QEMU_TEST_UDP_PORT overrides the
# loopback port. QEMU_TEST_NO_NIC=1 is the absent-NIC
# control: no NIC device at all, no peer, and the
# Node v0 demo must still pass.
NET_ARGS=()
UDP_PORT="${QEMU_TEST_UDP_PORT:-17777}"
case "$UDP_PORT" in
  *[!0-9]*|"") echo "Invalid QEMU_TEST_UDP_PORT: $UDP_PORT" >&2; exit 2 ;;
esac
start_udp_peer() {
  local serial_log="$1" peer_log="$2"
  UDP_PEER_PID=""
  if [[ "$LOG_PREFIX" == "qemu-normal" \
      && "${QEMU_TEST_NO_NIC:-0}" != "1" ]]; then
    python3 scripts/udp_echo_peer.py \
      --serial-log "$serial_log" --port "$UDP_PORT" \
      --sessions 2 --burst --timeout "$TIMEOUT_SECONDS" \
      >"$peer_log" 2>&1 &
    UDP_PEER_PID=$!
    echo "[QEMU] NW-04 UDP peer pid=$UDP_PEER_PID port=$UDP_PORT log=$peer_log"
  fi
}
finish_udp_peer() {
  local peer_log="$1" status=0 waited=0
  if [[ -z "$UDP_PEER_PID" ]]; then
    return 0
  fi
  while kill -0 "$UDP_PEER_PID" 2>/dev/null && (( waited < 50 )); do
    sleep 0.1
    waited=$((waited + 1))
  done
  if kill -0 "$UDP_PEER_PID" 2>/dev/null; then
    echo "UDP peer did not finish; killing it" >&2
    kill "$UDP_PEER_PID" 2>/dev/null || true
    status=1
  fi
  set +e
  wait "$UDP_PEER_PID"
  local wait_status=$?
  set -e
  UDP_PEER_PID=""
  cat "$peer_log" 2>/dev/null || true
  if [[ "$status" -eq 0 && "$wait_status" -ne 0 ]]; then
    status="$wait_status"
  fi
  return "$status"
}
if [[ "$LOG_PREFIX" == "qemu-normal" ]]; then
  if [[ "${QEMU_TEST_NO_NIC:-0}" == "1" ]]; then
    NET_ARGS=(-nic none)
  else
    NET_ARGS=(
      -netdev "user,id=nw02net,hostfwd=udp:127.0.0.1:${UDP_PORT}-:7777"
      -device virtio-net-pci,netdev=nw02net,disable-modern=on,mac=52:54:00:12:34:56
    )
  fi
fi
if [[ "$LOG_PREFIX" == "qemu-normal" ]]; then
  DISK_IMAGE="${QEMU_TEST_DISK_IMAGE:-build/qemu-normal-disk.img}"
  if [[ "${QEMU_TEST_SKIP_BOOT1:-0}" != "1" ]]; then
    rm -f "$DISK_IMAGE" build/qemu-normal-boot1.log \
      build/qemu-normal-boot1-debugcon.log
    truncate -s 16M "$DISK_IMAGE"
    echo "[QEMU] NV-07 boot 1 on fresh disk $DISK_IMAGE"
    start_udp_peer build/qemu-normal-boot1.log \
      build/qemu-normal-udp-peer-boot1.log
    set +e
    timeout --signal=TERM --kill-after=2s "${TIMEOUT_SECONDS}s" \
      qemu-system-x86_64 \
        -machine q35 \
        -smp 1 \
        -m 256M \
        -cdrom "$ISO" \
        -boot d \
        -display none \
        -serial "file:build/qemu-normal-boot1.log" \
        -debugcon "file:build/qemu-normal-boot1-debugcon.log" \
        -global isa-debugcon.iobase=0xe9 \
        -device isa-debug-exit,iobase=0x501,iosize=0x04 \
        -drive "file=$DISK_IMAGE,format=raw,if=none,id=nv07disk,cache=writethrough" \
        -device virtio-blk-pci,drive=nv07disk,disable-modern=on \
        "${NET_ARGS[@]}" \
        -monitor none \
        -no-reboot \
        -no-shutdown >build/qemu-normal-boot1-stdout.log 2>&1
    BOOT1_STATUS=$?
    set -e
    UDP_PEER_STATUS=0
    finish_udp_peer build/qemu-normal-udp-peer-boot1.log \
      || UDP_PEER_STATUS=$?
    if [[ "$BOOT1_STATUS" -ne 33 || "$UDP_PEER_STATUS" -ne 0 ]] \
        || ! grep -Fq '[RT-STORE-BASE]' build/qemu-normal-boot1.log \
        || ! grep -Eq '\[RT-STORE-BASE\] .*boot_count=1 seq=1 .*note_at_boot=0' \
            build/qemu-normal-boot1.log \
        || ! grep -Fq 'note: empty' build/qemu-normal-boot1.log \
        || ! grep -Fq 'note: stored' build/qemu-normal-boot1.log \
        || ! grep -Fq 'note: hello-zyros' build/qemu-normal-boot1.log \
        || ! grep -Eq '\[RT-NODE-ID\] id=0x[0-9a-f]{16} boot_count=1 generated=1 persisted=1' build/qemu-normal-boot1.log \
        || ! grep -Fq '[RT-HEALTH]' build/qemu-normal-boot1.log \
        || ! grep -Fq '[RT-NET-BASE]' build/qemu-normal-boot1.log \
        || ! grep -Fq '[RT-NET-SELFTEST]' build/qemu-normal-boot1.log \
        || { [[ "${QEMU_TEST_NO_NIC:-0}" != "1" ]] \
             && [[ "$(grep -Fc 'udp: echoes=4/4 drops=4' build/qemu-normal-boot1.log)" -ne 2 ]]; } \
        || ! grep -Fq '[RT-RESULT] terminal=clean' build/qemu-normal-boot1.log; then
      echo "BOOT DIAGNOSIS: NV-07 boot 1 on the fresh disk failed (status $BOOT1_STATUS)." >&2
      cat build/qemu-normal-boot1.log 2>/dev/null || true
      exit 1
    fi
    echo "[QEMU] NV-07 boot 1 clean; boot 2 reuses the same disk"
  fi
  DISK_ARGS=(
    -drive "file=$DISK_IMAGE,format=raw,if=none,id=nv07disk,cache=writethrough"
    -device virtio-blk-pci,drive=nv07disk,disable-modern=on
  )
fi

start_udp_peer "$SERIAL_LOG" build/qemu-normal-udp-peer.log
QEMU_START_SECONDS="$SECONDS"
set +e
timeout --signal=TERM --kill-after=2s "${TIMEOUT_SECONDS}s" \
  qemu-system-x86_64 \
    -machine q35 \
    -smp 1 \
    -m 256M \
    -cdrom "$ISO" \
    -boot d \
    -display none \
    -serial "file:$SERIAL_LOG" \
    -debugcon "file:$DEBUGCON_LOG" \
    -global isa-debugcon.iobase=0xe9 \
    -device isa-debug-exit,iobase=0x501,iosize=0x04 \
    "${CLOCK_ARGS[@]}" \
    "${DISK_ARGS[@]}" \
    "${NET_ARGS[@]}" \
    -d guest_errors,cpu_reset \
    -D "$QEMU_LOG" \
    -monitor none \
    -qmp "unix:${QMP_SOCKET},server=on,wait=off" \
    -no-reboot \
    -no-shutdown >"$QEMU_STDOUT_LOG" 2>&1 &
QEMU_PID=$!
set -e

QEMU_DEADLINE=$((SECONDS + TIMEOUT_SECONDS))
while (( SECONDS < QEMU_DEADLINE )); do
  # Both retained and pre-install Buddy failures halt permanently.
  # Quit promptly. The common diagnosis below still rejects either boot.
  if grep -Fq "$COMPLETION_MARKER" "$COMPLETION_LOG" 2>/dev/null \
      || grep -Fq -e '[DEBUG] ZYROS_APIC_RETAINED_TRANSACTION_FAILED' \
                   -e '[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_FAILED' "$DEBUGCON_LOG" 2>/dev/null; then
    QEMU_STATE="$(ps -o stat= -p "$QEMU_PID" 2>/dev/null || true)"
    if [[ "$LOG_PREFIX" == "qemu-normal" && ( -z "$QEMU_STATE" || "$QEMU_STATE" == Z* ) ]]; then
      echo "[QEMU] terminal marker observed; QEMU already self-exited via debug-exit."
    elif python3 scripts/qemu_qmp.py --socket "$QMP_SOCKET" --timeout 5; then
      QMP_QUIT_SENT=1
      echo "[QEMU] terminal kernel marker observed; graceful QMP shutdown requested."
    elif [[ "$LOG_PREFIX" == "qemu-normal" ]]; then
      # NV-06: the shutdown command exits QEMU itself via
      # the isa-debug-exit device (status 33) right after
      # the terminal marker; the status audit below is
      # authoritative for that path.
      echo "[QEMU] terminal marker observed; QEMU may have self-exited via debug-exit."
    else
      echo "QEMU TEST FAILED: terminal marker appeared but QMP shutdown could not be requested." >&2
    fi
    break
  fi

  QEMU_STATE="$(ps -o stat= -p "$QEMU_PID" 2>/dev/null || true)"
  if [[ -z "$QEMU_STATE" || "$QEMU_STATE" == Z* ]]; then
    break
  fi
  sleep 0.1
done

set +e
wait "$QEMU_PID"
QEMU_STATUS=$?
set -e
UDP_PEER_STATUS=0
finish_udp_peer build/qemu-normal-udp-peer.log \
  || UDP_PEER_STATUS=$?
if [[ "$UDP_PEER_STATUS" -ne 0 ]]; then
  echo "QEMU TEST FAILED: NW-04 UDP peer failed (status $UDP_PEER_STATUS)" >&2
  exit 1
fi
QEMU_ELAPSED_SECONDS=$((SECONDS - QEMU_START_SECONDS))
rm -f "$QMP_SOCKET"
echo "[QEMU] profile_runtime_seconds=${QEMU_ELAPSED_SECONDS}"

echo "===== COM1 serial output ====="
if [[ -f "$SERIAL_LOG" ]]; then cat "$SERIAL_LOG"; else echo "(no serial log)"; fi

echo
echo "===== Kernel debugcon output (I/O port 0xE9) ====="
if [[ -f "$DEBUGCON_LOG" ]]; then cat "$DEBUGCON_LOG"; else echo "(no debugcon log)"; fi

echo
echo "===== QEMU stdout/stderr ====="
if [[ -f "$QEMU_STDOUT_LOG" ]]; then cat "$QEMU_STDOUT_LOG"; else echo "(no QEMU stdout log)"; fi

echo
echo "===== QEMU guest diagnostics (last 120 lines) ====="
if [[ -f "$QEMU_LOG" ]]; then tail -n 120 "$QEMU_LOG"; else echo "(no QEMU debug log)"; fi

if ! grep -Fq '[DEBUG] ZYROS_KERNEL_ENTRY' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the kernel entry marker was not reached." >&2
  exit 1
fi

# Report an explicit kernel failure before a missing later-stage success marker
# can obscure the actual failing subsystem.
if grep -Eq '\[DEBUG\] ZYROS_[A-Z0-9_]+_FAILED' "$DEBUGCON_LOG" 2>/dev/null; then
  FAILURE_MARKER="$(grep -E '\[DEBUG\] ZYROS_[A-Z0-9_]+_FAILED' "$DEBUGCON_LOG" | tail -n 1)"
  FAILURE_LINE="$(grep -F '[FAIL]' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
  echo "BOOT DIAGNOSIS: kernel emitted failure marker: $FAILURE_MARKER" >&2
  if [[ -n "$FAILURE_LINE" ]]; then
    echo "$FAILURE_LINE" >&2
  fi
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_ACPI_RSDP_PARSER_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "ACPI RSDP TEST FAILED: synthetic RSDP and ACPI memory-map contract marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_ACPI_ROOT_TABLE_PARSER_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "ACPI ROOT TABLE TEST FAILED: synthetic RSDT/XSDT parser contract marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_ACPI_PLATFORM_TABLE_PARSER_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "ACPI PLATFORM TABLE TEST FAILED: synthetic MADT/FADT parser contract marker was not found." >&2
  exit 1
fi

if [[ "$EXPECT_ACPI_RSDP" == "1" ]]; then
  if ! grep -Fq '[DEBUG] ZYROS_ACPI_RSDP_SNAPSHOT_VALIDATED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "ACPI RSDP TEST FAILED: Limine did not produce a validated pointer-free RSDP snapshot." >&2
    grep -E '^\[(ACPI-RSDP|WARN)\]' "$SERIAL_LOG" >&2 || true
    exit 1
  fi
  if ! grep -Eq '\[ACPI-RSDP\] available=1 revision=[0-9]+ physical=0x[0-9a-f]+ root_kind=(RSDT|XSDT) root_physical=0x[0-9a-f]+' "$SERIAL_LOG" 2>/dev/null; then
    echo "ACPI RSDP TEST FAILED: the validated root-table selection diagnostic is missing." >&2
    exit 1
  fi
fi

if [[ "$EXPECT_ACPI_ROOT_TABLE" == "1" ]]; then
  if ! grep -Fq '[DEBUG] ZYROS_ACPI_ROOT_TABLE_SNAPSHOT_VALIDATED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "ACPI ROOT TABLE TEST FAILED: Limine's selected root table was not validated and snapshotted." >&2
    grep -E '^\[(ACPI-RSDP|ACPI-ROOT|WARN)\]' "$SERIAL_LOG" >&2 || true
    exit 1
  fi
  if ! grep -Eq '^\[ACPI-ROOT\] available=1 kind=(RSDT|XSDT) physical=0x[0-9a-f]+ revision=[0-9]+ length=[0-9]+ entries=[0-9]+ checksum=valid[[:space:]]*$' "$SERIAL_LOG" 2>/dev/null; then
    echo "ACPI ROOT TABLE TEST FAILED: validated root-table diagnostics are missing or malformed." >&2
    exit 1
  fi
fi

if [[ "$EXPECT_ACPI_PLATFORM_TABLES" == "1" ]]; then
  if ! grep -Fq '[DEBUG] ZYROS_ACPI_MADT_SNAPSHOT_VALIDATED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "ACPI MADT TEST FAILED: no validated MADT snapshot was reported." >&2
    grep -E '^\[(ACPI-MADT|WARN)\]' "$SERIAL_LOG" >&2 || true
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_ACPI_FADT_SNAPSHOT_VALIDATED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "ACPI FADT TEST FAILED: no validated FADT snapshot was reported." >&2
    grep -E '^\[(ACPI-FADT|WARN)\]' "$SERIAL_LOG" >&2 || true
    exit 1
  fi
  if ! grep -Eq '^\[ACPI-MADT\] available=1 .* checksum=valid[[:space:]]*$' "$SERIAL_LOG" 2>/dev/null; then
    echo "ACPI MADT TEST FAILED: validated MADT diagnostics are missing or malformed." >&2
    exit 1
  fi
  if ! grep -Eq '^\[ACPI-FADT\] available=1 .* checksum=valid[[:space:]]*$' "$SERIAL_LOG" 2>/dev/null; then
    echo "ACPI FADT TEST FAILED: validated FADT diagnostics are missing or malformed." >&2
    exit 1
  fi
fi

KERNEL_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$KERNEL_VERSION" ]] || ! grep -Fq "ZyrOS Kernel ${KERNEL_VERSION}" "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the kernel banner does not match Cargo package version ${KERNEL_VERSION:-<missing>}." >&2
  exit 1
fi

if ! grep -Eq '\[BOOT\] Limine base revision=[5-9][0-9]*' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: Limine base revision 5+ was not acknowledged." >&2
  exit 1
fi



if ! grep -Fq '[CPU] vendor=' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: CPU vendor and identity discovery output was not found." >&2
  exit 1
fi

if ! grep -Fq '[CPU-FEATURES]' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: CPU architectural feature inventory was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_CPU_DISCOVERY_CAPTURED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: read-only CPU discovery did not complete." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Bootstrap CPU exception IDT installed for descriptor-table handoff' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the bootstrap IST0 exception IDT was not installed before the GDT handoff." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] CPU exception IDT installed (vectors 0-31)' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: CPU exception IDT initialization did not complete." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] ZyrOS-owned GDT installed and TSS loaded' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the kernel-owned GDT/TSS installation did not complete." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Active IDT/GDT/TSS/IST1 backing mappings verified RW/NX' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: active IDT/GDT/TSS/IST1 backing pages were not verified RW/NX." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Dedicated 16 KiB Double Fault IST1 stack configured' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the dedicated Double Fault IST1 stack was not configured." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Double Fault exception gate configured with IST1' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the Double Fault IDT gate does not report IST1." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Limine memory-map response validated and copied' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: Limine memory-map response validation/copy did not complete." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Limine HHDM response validated and copied' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: Limine HHDM response validation/copy did not complete." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Limine response pointers cleared after snapshot capture' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: consumed Limine response pointers were not cleared." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] ZyrOS-owned boot information snapshot captured' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the ZyrOS-owned boot information snapshot was not captured." >&2
  exit 1
fi

if ! grep -Fq 'retained_bootloader_pointers=0' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the boot snapshot still reports retained bootloader pointers." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Boot snapshot copy contract test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: boot snapshot copy/validation contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] ZyrOS-owned boot memory map validated' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the copied ZyrOS-owned memory map was not validated." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOT_INFO_SNAPSHOT_CAPTURED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: boot information snapshot debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOT_SNAPSHOT_COPY_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: boot snapshot copy contract debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Physical frame allocator initialized' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical frame allocator initialization did not complete." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] x86-64 boot direct-map view initialized' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: x86-64 direct-map view was not initialized." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Physical frame zero-fill initialization test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete physical-frame zero-fill test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_FRAME_ZERO_FILL_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical-frame zero-fill debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Physical frame direct-map access test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical-frame direct-map access test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Physical frame allocation smoke test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical frame allocation smoke test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Physical frame release/reuse smoke test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical frame release/reuse smoke test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Bounded frame reuse workspace test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bounded frame reuse workspace test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Physical-frame allocator identity isolation test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical-frame allocator identity isolation test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_FRAME_ALLOCATOR_ID_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical-frame allocator identity debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Shared physical-frame reference management and retryable release test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: shared physical-frame reference management test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_SHARED_PHYSICAL_FRAME_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: shared physical-frame reference management debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Shared physical-frame mapping lifecycle test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: shared physical-frame map/unmap integration test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_SHARED_FRAME_MAPPING_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: shared physical-frame map/unmap integration marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] x86-64 CPU feature and topology discovery contract test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: x86-64 CPU feature/topology contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_CPU_DISCOVERY_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: CPU feature/topology contract marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_PAT_POLICY_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: PAT decoding and UC policy contract marker was not found." >&2
  exit 1
fi

if ! grep -Eq '\[DEBUG\] ZYROS_PAT_MSR_CAPTURED|\[DEBUG\] ZYROS_PAT_UNSUPPORTED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: PAT capability/MSR discovery produced no result marker." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] x86-64 TLB invalidation planning contract test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: x86-64 TLB invalidation planning contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_TLB_INVALIDATION_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: x86-64 TLB invalidation planning debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] local x86-64 TLB invalidation smoke test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: local x86-64 TLB invalidation smoke test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_TLB_LOCAL_INVALIDATION_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: local x86-64 TLB invalidation debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Physical memory reservation and allocator exclusion test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: physical-memory reservation and allocator-exclusion test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Claimed multi-zone Buddy accounting audit test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: claimed multi-zone Buddy accounting audit did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_CLAIMED_MULTI_ZONE_BUDDY_AUDIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: claimed multi-zone Buddy accounting audit marker was not found." >&2
  exit 1
fi
if ! grep -Fq '[ OK ] Kernel image, bootstrap stack, boot snapshot, active page tables, IDT/GDT/TSS, IST stack, and allocator metadata reserved' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: live kernel memory reservations were not registered." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_MEMORY_RESERVATION_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: memory reservation contract debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_MEMORY_RESERVATIONS_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: live memory reservation debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[TSS] active_kernel_tss_base=' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the live kernel-owned TSS was not inspected." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Limine entry-state and TSS descriptor decoding contract test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: Task State Segment descriptor contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_TSS_DESCRIPTOR_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: Task State Segment descriptor test marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Bootloader reclaim map contract test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: selective bootloader-reclaim map contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOTLOADER_RECLAIM_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bootloader-reclaim map contract debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Active bootstrap stack and bootloader memory lifecycle readiness audit passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bootloader memory lifecycle readiness audit did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bootloader reclaim readiness debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Bootloader-reclaimable memory admitted to PMM after reservation exclusions' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bootloader-reclaimable memory was not admitted to PMM safely." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOTLOADER_RECLAIM_PMM_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bootloader reclaim PMM debug marker was not found." >&2
  exit 1
fi

if ! grep -Eq 'reclaimed_bootloader_frames=[1-9][0-9]*' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: no unreserved bootloader-reclaimable frames reached the PMM." >&2
  exit 1
fi

if ! grep -Eq 'bootloader_reserved_frames=[1-9][0-9]*' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: live bootloader dependencies were not retained by reservations." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Portable virtual-memory contract test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: portable virtual-memory contract validation did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Portable address-space mapping/guard lifecycle test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: portable address-space mapping/guard lifecycle test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_ADDRESS_SPACE_LIFECYCLE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: address-space lifecycle debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Address-space intermediate page-table branch accounting test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: intermediate page-table branch accounting did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_ADDRESS_SPACE_TABLE_BRANCH_ACCOUNTING_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: address-space table-branch accounting marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Detached page-table frame ownership, reclamation, and PMM reuse test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached page-table frame ownership/reclamation test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: page-table frame reclamation debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Registered detached address-space destruction and resource audit test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: registered detached address-space destruction test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: registered address-space destruction debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Kernel image layout contract test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: linker-defined kernel image layout contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_KERNEL_IMAGE_LAYOUT_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: kernel image layout contract debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_INTERMEDIATE_PAGING_ACCESSED_POLICY_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: intermediate page-table Accessed-bit policy contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Active x86-64 page-table inspection test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: active x86-64 page-table inspection did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: active page-table inspection debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Active page-table frames, allocator metadata, and required HHDM ranges inventoried' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: runtime memory dependency inventory did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: runtime memory inventory debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Kernel ELF image layout and active mappings audited' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete linker-defined kernel image mapping audit did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_KERNEL_IMAGE_AUDIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: kernel image mapping audit debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Complete linker-defined kernel image pages planned' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete kernel image page plan was not produced." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_PLAN_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete kernel image page-plan marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Complete independent kernel address-space dependency audit passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete kernel-image detached mapping set did not pass preflight." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete kernel-image mapping marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_HHDM_ALIAS_POLICY_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: HHDM physical-alias policy audit did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_COMPLETE_HHDM_POPULATION_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete allocatable HHDM population marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_2M_PAGE_LIFECYCLE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached 2 MiB mapping unmap/remap lifecycle test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_COMPLETE_HHDM_AUDIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete allocatable HHDM audit marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BUDDY_HHDM_ADMISSION_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: source-derived Buddy inventory was not admitted by the active/candidate HHDM audit." >&2
  exit 1
fi

if ! grep -Eq '\[BUDDY-HHDM\] zones=[1-9][0-9]* planned_frames=[1-9][0-9]* frame_size=4096 mapped_pages=[1-9][0-9]*' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: Buddy HHDM admission report is missing or has an empty inventory." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BUDDY_METADATA_PREFLIGHT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: full-capacity Buddy metadata preflight did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: reversible PMM-to-Buddy handoff rehearsal did not pass." >&2
  exit 1
fi

if ! grep -Eq '\[PMM-BUDDY-HANDOFF\] zones=[1-9][0-9]* frames=[1-9][0-9]* claim_words=[1-9][0-9]* duplicate_rejected=1 restored=1' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: PMM-to-Buddy handoff rehearsal report is missing or inconsistent." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BUDDY_BATCH_PREFLIGHT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: simultaneous Buddy batch preparation and manager preflight did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_PMM_TEST_FIXTURE_FRAMES_RECLAIMED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the 21 PMM-backed native paging test fixtures were not all reclaimed." >&2
  exit 1
fi
if ! grep -Fq '[PMM-TEST-FIXTURES-RECLAIMED] reused=3 native_tables=12 native_backing=6 total=21 allocated_after=0' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: native paging fixture reclamation report is missing or inconsistent." >&2
  exit 1
fi

if [[ "$EXPECT_CR3_ROLLBACK_TEST" == "1" ]]; then
  if ! grep -Fq '[DEBUG] ZYROS_PMM_QUIESCENCE_SKIPPED_CR3_TEST' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: CR3 rollback profile did not explicitly defer the normal PMM quiescence gate." >&2
    exit 1
  fi
  if ! grep -Eq '\[PMM-CR3-ROLLBACK-RETENTION\] candidate_frames=[1-9][0-9]* retained=1 quiescence=deferred' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: CR3 rollback profile did not report its intentionally retained candidate frames." >&2
    exit 1
  fi
  if ! grep -Eq '\[PMM-LATE-CHECK\] mode=cr3-rollback-test consistent=1 allocated=[1-9][0-9]* candidate_frames=[1-9][0-9]* candidate_used=[1-9][0-9]* candidate_available=[0-9]+ claims_clear=1 interrupts_disabled=1 quiescence=deferred' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: CR3 rollback profile's explicit PMM retention accounting is missing or inconsistent." >&2
    exit 1
  fi
else
  # GATE-01: production rollback probe, GO, permanent commit, and the
  # live candidate table frames are retained, never reclaimed.
  for GATE_RECORD in '[GATE-PENDING]' '[GATE-BASE]' '[GATE-ROLLBACK]' '[GATE-GO]' '[GATE-ACTIVE]'; do
    if [[ "$(grep -Fc "$GATE_RECORD" "$SERIAL_LOG" 2>/dev/null || true)" -ne 1 ]]; then
      echo "BOOT DIAGNOSIS: GATE-01 record $GATE_RECORD is missing or duplicated." >&2
      exit 1
    fi
  done
  if grep -Fq -e '[GATE-FAIL]' -e '[GATE-NO-GO]' -e '[NO-GO]' -e '[PMM-CRITICAL-TABLES-RECLAIMED]' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: GATE-01 failure, NO-GO, or reclamation record present in a gate boot." >&2
    exit 1
  fi
  if ! grep -Eq '\[GATE-BASE\] old_root=0x[0-9a-f]+ candidate_root=0x[0-9a-f]+ blocker_mask=524288 mappings=[1-9][0-9]* capacity=[1-9][0-9]* used=[1-9][0-9]*' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: GATE-BASE pre-gate NO-GO evidence is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Eq '\[GATE-ROLLBACK\] candidate_active=1 restored=1 old_cr3=0x[0-9a-f]+ candidate_cr3=0x[0-9a-f]+ rollback_verified=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: GATE-ROLLBACK production probe evidence is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Fq '[GATE-GO] decision=GO blockers=0 passed_checks=21 blocker_mask=0' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: GATE-GO decision evidence is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Eq '\[GATE-ACTIVE\] active_root=0x[0-9a-f]+ active_cr3=0x[0-9a-f]+ old_root_retained=1 interrupts_disabled=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: GATE-ACTIVE commit evidence is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_CR3_GATE_ACTIVE' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: GATE-01 active debug marker was not found." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_CRITICAL_TABLE_FRAMES_RETAINED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: live critical page-table frames were not retained after GATE-01 activation." >&2
    exit 1
  fi
  if ! grep -Eq '\[PMM-CRITICAL-TABLES-RETAINED\] capacity=[1-9][0-9]* used=[1-9][0-9]* retained=[1-9][0-9]* returned=[0-9]+ root_active_production=1( root_was_active_sustained=1 returned_after_switch_back=1| root_was_active_sched=1 returned_after_switch_back=1 additions_removed=1| root_was_active_user=1 returned_after_switch_back=1 additions_removed=1| root_was_active_process=1 returned_after_switch_back=1 additions_removed=1| root_was_active_preempt=1 returned_after_switch_back=1 additions_removed=1| root_was_active_unified=1 returned_after_switch_back=1 additions_removed=1)?[[:space:]]*$' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: critical page-table frame retention report is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_LATE_BOOT_PMM_QUIESCENCE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: final late-boot PMM token-quiescence checkpoint did not pass." >&2
    exit 1
  fi
  if ! grep -Eq '\[PMM-LATE-CHECK\] consistent=1 quiescent=1 allocated=0 total=[1-9][0-9]* expected=[1-9][0-9]* issued=[0-9]+ reusable=[0-9]+ claims_clear=1 interrupts_disabled=1 candidate_table_capacity=[1-9][0-9]* candidate_table_used=[1-9][0-9]* candidate_table_available=[0-9]+ failed_mask=0' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: final PMM per-condition diagnostic is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Eq '\[PMM-LATE-QUIESCENCE\] consistent=1 quiescent=1 allocated=0 frames=[1-9][0-9]* issued=[0-9]+ reusable=[0-9]+ claims_clear=1 interrupts_disabled=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: final PMM accounting, claim cleanup, or interrupt-state report is missing or inconsistent." >&2
    exit 1
  fi
  if [[ -n "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]; then
    if ! grep -Fq '[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
      echo "BOOT DIAGNOSIS: Buddy capacity fallback did not reconstruct and probe PMM." >&2
      exit 1
    fi
    if ! grep -Fq "[BUDDY-CAPACITY-FAULT-INJECTION] workspace=$EXPECT_BUDDY_CAPACITY_FALLBACK" "$SERIAL_LOG" 2>/dev/null; then
      echo "BOOT DIAGNOSIS: the requested Buddy workspace fault was not injected." >&2
      exit 1
    fi
    if ! grep -Eq "\[BUDDY-CAPACITY-FALLBACK\] workspace=$EXPECT_BUDDY_CAPACITY_FALLBACK frames=[1-9][0-9]* reservations=[1-9][0-9]* pmm_probe=1 committed=0 restored=1" "$SERIAL_LOG" 2>/dev/null; then
      echo "BOOT DIAGNOSIS: PMM fallback accounting or allocation/release probe is missing." >&2
      exit 1
    fi
  else
  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMITTED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: final PMM-to-Buddy ownership commit did not complete." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: committed Buddy runtime allocation/free self-test did not pass." >&2
    exit 1
  fi
  if ! grep -Eq '\[BUDDY-OWNERSHIP-COMMIT\] zones=[1-9][0-9]* frames=[1-9][0-9]* claims=[1-9][0-9]* committed=1 pmm_restoration=forbidden' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: final Buddy ownership-commit accounting is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Eq '\[BUDDY-RETAINED-TABLES\] retained=[1-9][0-9]* reserve_exact=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: Buddy retained live table-frame reserve is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Eq '\[BUDDY-RUNTIME-SELFTEST\] allocated=1 freed=1 frame=0x[0-9a-fA-F]+ free_frames=[1-9][0-9]* committed=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: committed Buddy allocation/free self-test report is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: multi-order Buddy runtime stress test did not complete." >&2
    exit 1
  fi
  if ! grep -Eq '\[BUDDY-RUNTIME-STRESS\] orders=0,1,2,3 allocations=4 allocated_frames=15 aligned=1 disjoint=1 freed=4 free_frames=[1-9][0-9]* coalesced=1 committed=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: multi-order Buddy allocation, release, or coalescing report is missing or inconsistent." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_COMMITTED_ZONE_INVENTORY_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: post-stress committed-zone inventory audit did not pass." >&2
    exit 1
  fi
  fi
fi

BUDDY_BATCH_LINE="$(grep -E '^\[BUDDY-BATCH-PREFLIGHT\] ' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
BUDDY_BATCH_ZONES="$(sed -nE 's/^\[BUDDY-BATCH-PREFLIGHT\] zones=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_FRAMES="$(sed -nE 's/.* frames=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_PREPARED="$(sed -nE 's/.* prepared=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_AUDITED="$(sed -nE 's/.* audited=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_SLOTS="$(sed -nE 's/.* free_block_slots=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_BITMAP="$(sed -nE 's/.* bitmap_words=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_PREPARED_SLOT_BYTES="$(sed -nE 's/.* prepared_slot_bytes=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_PREPARED_REQUIRED="$(sed -nE 's/.* prepared_required_bytes=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_PREPARED_CAPACITY="$(sed -nE 's/.* prepared_capacity_bytes=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_COMMITTED_SLOT_BYTES="$(sed -nE 's/.* committed_slot_bytes=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_COMMITTED_REQUIRED="$(sed -nE 's/.* committed_required_bytes=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
BUDDY_BATCH_COMMITTED_CAPACITY="$(sed -nE 's/.* committed_capacity_bytes=([0-9]+) .*/\1/p' <<<"$BUDDY_BATCH_LINE")"
if [[ -z "$BUDDY_BATCH_ZONES" || -z "$BUDDY_BATCH_FRAMES" \
  || -z "$BUDDY_BATCH_PREPARED" || -z "$BUDDY_BATCH_AUDITED" \
  || -z "$BUDDY_BATCH_SLOTS" || -z "$BUDDY_BATCH_BITMAP" \
  || -z "$BUDDY_BATCH_PREPARED_SLOT_BYTES" || -z "$BUDDY_BATCH_PREPARED_REQUIRED" \
  || -z "$BUDDY_BATCH_PREPARED_CAPACITY" || -z "$BUDDY_BATCH_COMMITTED_SLOT_BYTES" \
  || -z "$BUDDY_BATCH_COMMITTED_REQUIRED" || -z "$BUDDY_BATCH_COMMITTED_CAPACITY" \
  || "$BUDDY_BATCH_ZONES" -eq 0 \
  || "$BUDDY_BATCH_ZONES" -ne "$BUDDY_BATCH_PREPARED" \
  || "$BUDDY_BATCH_ZONES" -ne "$BUDDY_BATCH_AUDITED" \
  || "$BUDDY_BATCH_FRAMES" -ne "$BUDDY_BATCH_SLOTS" \
  || "$BUDDY_BATCH_SLOTS" -gt 65536 \
  || "$BUDDY_BATCH_BITMAP" -gt 2048 \
  || "$BUDDY_BATCH_PREPARED_SLOT_BYTES" -eq 0 \
  || "$BUDDY_BATCH_PREPARED_REQUIRED" -ne $((BUDDY_BATCH_PREPARED_SLOT_BYTES * BUDDY_BATCH_ZONES)) \
  || "$BUDDY_BATCH_PREPARED_REQUIRED" -gt "$BUDDY_BATCH_PREPARED_CAPACITY" \
  || "$BUDDY_BATCH_COMMITTED_SLOT_BYTES" -eq 0 \
  || "$BUDDY_BATCH_COMMITTED_REQUIRED" -ne $((BUDDY_BATCH_COMMITTED_SLOT_BYTES * BUDDY_BATCH_ZONES)) \
  || "$BUDDY_BATCH_COMMITTED_REQUIRED" -gt "$BUDDY_BATCH_COMMITTED_CAPACITY" \
  || "$BUDDY_BATCH_LINE" != *"manager_preflight=1 committed=0 restored=1"* ]]; then
  echo "BOOT DIAGNOSIS: Buddy batch-preflight report is missing or its inventory, descriptor sizing, audit, or rollback fields are inconsistent." >&2
  exit 1
fi
if [[ "$EXPECT_CR3_ROLLBACK_TEST" != "1" && -z "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]; then
  BUDDY_COMMIT_LINE="$(grep -E '^\[BUDDY-OWNERSHIP-COMMIT\] ' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
  BUDDY_COMMIT_ZONES="$(sed -nE 's/^\[BUDDY-OWNERSHIP-COMMIT\] zones=([0-9]+) .*/\1/p' <<<"$BUDDY_COMMIT_LINE")"
  BUDDY_COMMIT_FRAMES="$(sed -nE 's/.* frames=([0-9]+) .*/\1/p' <<<"$BUDDY_COMMIT_LINE")"
  BUDDY_COMMIT_CLAIMS="$(sed -nE 's/.* claims=([0-9]+) .*/\1/p' <<<"$BUDDY_COMMIT_LINE")"
  if [[ -z "$BUDDY_COMMIT_ZONES" || -z "$BUDDY_COMMIT_FRAMES" || -z "$BUDDY_COMMIT_CLAIMS" \
    || "$BUDDY_COMMIT_ZONES" -ne "$BUDDY_BATCH_ZONES" \
    || "$BUDDY_COMMIT_FRAMES" -ne "$BUDDY_BATCH_FRAMES" \
    || "$BUDDY_COMMIT_CLAIMS" -ne "$BUDDY_COMMIT_ZONES" \
    || "$BUDDY_COMMIT_LINE" != *"committed=1 pmm_restoration=forbidden"* ]]; then
    echo "BOOT DIAGNOSIS: committed Buddy manager does not match the preflighted zone/frame/claim inventory." >&2
    exit 1
  fi
  COMMITTED_ZONE_STATS="$(grep -E '^\[BUDDY-COMMITTED-ZONE\] ' "$SERIAL_LOG" 2>/dev/null | awk '{ count++; for (i = 1; i <= NF; i++) { if ($i ~ /^free=/) { split($i, part, "="); free_total += part[2] } if ($i ~ /^allocated=/) { split($i, part, "="); allocated_total += part[2] } } } END { printf "%d %d %d", count, free_total, allocated_total }')"
  COMMITTED_ZONE_COUNT="$(awk '{print $1}' <<<"$COMMITTED_ZONE_STATS")"
  COMMITTED_ZONE_FRAMES="$(awk '{print $2}' <<<"$COMMITTED_ZONE_STATS")"
  COMMITTED_ZONE_ALLOCATED="$(awk '{print $3}' <<<"$COMMITTED_ZONE_STATS")"
  BUDDY_RETAINED_LINE="$(grep -E '^\[BUDDY-RETAINED-TABLES\] ' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
  BUDDY_RETAINED_FRAMES="$(sed -nE 's/^\[BUDDY-RETAINED-TABLES\] retained=([0-9]+) .*/\1/p' <<<"$BUDDY_RETAINED_LINE")"
  if [[ -z "$BUDDY_RETAINED_FRAMES" \
    || "$COMMITTED_ZONE_COUNT" -ne "$BUDDY_COMMIT_ZONES" \
    || "$COMMITTED_ZONE_FRAMES" -ne $((BUDDY_COMMIT_FRAMES - BUDDY_RETAINED_FRAMES)) \
    || "$COMMITTED_ZONE_ALLOCATED" -ne "$BUDDY_RETAINED_FRAMES" ]]; then
    echo "BOOT DIAGNOSIS: committed per-zone inventory does not sum to the manager total minus retained live tables." >&2
    exit 1
  fi
elif [[ -n "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]; then
  # A capacity-fallback profile must preserve PMM ownership; accepting a
  # simultaneous final Buddy commit would hide a split/duplicate ownership bug.
  if grep -Eq '^\[BUDDY-OWNERSHIP-COMMIT\] |^\[BUDDY-COMMITTED-ZONE\] ' "$SERIAL_LOG" 2>/dev/null \
      || grep -Fq '[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMITTED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: capacity-fallback profile unexpectedly committed Buddy ownership." >&2
    exit 1
  fi
fi
BUDDY_METADATA_LINE="$(grep -E '^\[BUDDY-METADATA\] ' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
BUDDY_METADATA_ZONES="$(sed -nE 's/^\[BUDDY-METADATA\] zones=([0-9]+) .*/\1/p' <<<"$BUDDY_METADATA_LINE")"
BUDDY_METADATA_FRAMES="$(sed -nE 's/.* frames=([0-9]+) .*/\1/p' <<<"$BUDDY_METADATA_LINE")"
BUDDY_METADATA_BITMAP_WORDS="$(sed -nE 's/.* bitmap_words=([0-9]+) .*/\1/p' <<<"$BUDDY_METADATA_LINE")"
BUDDY_METADATA_FREE_SLOTS="$(sed -nE 's/.* free_block_slots=([0-9]+) .*/\1/p' <<<"$BUDDY_METADATA_LINE")"
BUDDY_METADATA_CLAIM_WORDS="$(sed -nE 's/.* claim_words=([0-9]+) .*/\1/p' <<<"$BUDDY_METADATA_LINE")"
BUDDY_METADATA_BYTES="$(sed -nE 's/.* raw_bytes=([0-9]+)[[:space:]]*$/\1/p' <<<"$BUDDY_METADATA_LINE")"
if [[ -z "$BUDDY_METADATA_ZONES" || -z "$BUDDY_METADATA_FRAMES" \
  || -z "$BUDDY_METADATA_BITMAP_WORDS" || -z "$BUDDY_METADATA_FREE_SLOTS" \
  || -z "$BUDDY_METADATA_CLAIM_WORDS" || -z "$BUDDY_METADATA_BYTES" \
  || "$BUDDY_METADATA_ZONES" -eq 0 || "$BUDDY_METADATA_FRAMES" != "$BUDDY_METADATA_FREE_SLOTS" \
  || "$BUDDY_METADATA_BITMAP_WORDS" -eq 0 || "$BUDDY_METADATA_CLAIM_WORDS" -eq 0 \
  || "$BUDDY_METADATA_FREE_SLOTS" -gt 65536 || "$BUDDY_METADATA_BITMAP_WORDS" -gt 2048 \
  || "$BUDDY_METADATA_BYTES" -eq 0 ]]; then
  echo "BOOT DIAGNOSIS: Buddy metadata requirements are missing, incomplete, or inconsistent." >&2
  exit 1
fi

if [[ "$BUDDY_BATCH_ZONES" -ne "$BUDDY_METADATA_ZONES" \
  || "$BUDDY_BATCH_FRAMES" -ne "$BUDDY_METADATA_FRAMES" \
  || "$BUDDY_BATCH_BITMAP" -ne "$BUDDY_METADATA_BITMAP_WORDS" ]]; then
  echo "BOOT DIAGNOSIS: Buddy batch preflight does not match the metadata preflight inventory." >&2
  exit 1
fi

EXPECTED_BUDDY_CLAIM_WORDS=$(((BUDDY_METADATA_ZONES + 63) / 64))
if [[ "$BUDDY_METADATA_CLAIM_WORDS" -ne "$EXPECTED_BUDDY_CLAIM_WORDS" ]]; then
  echo "BOOT DIAGNOSIS: Buddy claim-workspace word count does not match the zone inventory." >&2
  exit 1
fi

ZONE_INVENTORY_LINE="$(grep -E '^\[BUDDY-ZONE-INVENTORY\] ' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
ZONE_INVENTORY_ZONES="$(sed -nE 's/^\[BUDDY-ZONE-INVENTORY\] zones=([0-9]+) .*/\1/p' <<<"$ZONE_INVENTORY_LINE")"
ZONE_INVENTORY_FRAMES="$(sed -nE 's/^\[BUDDY-ZONE-INVENTORY\] zones=[0-9]+ frames=([0-9]+) .*/\1/p' <<<"$ZONE_INVENTORY_LINE")"
ZONE_PLAN_STATS="$(grep -E '^\[BUDDY-ZONE-PLAN\] ' "$SERIAL_LOG" 2>/dev/null | awk '{ count++; for (i = 1; i <= NF; i++) if ($i ~ /^frames=/) { split($i, part, "="); total += part[2] } } END { printf "%d %d", count, total }')"
ZONE_PLAN_COUNT="${ZONE_PLAN_STATS%% *}"
ZONE_PLAN_FRAMES="${ZONE_PLAN_STATS##* }"
if [[ -z "$ZONE_INVENTORY_ZONES" || -z "$ZONE_INVENTORY_FRAMES" \
  || "$ZONE_PLAN_COUNT" -ne "$ZONE_INVENTORY_ZONES" \
  || "$ZONE_PLAN_FRAMES" -ne "$ZONE_INVENTORY_FRAMES" \
  || "$ZONE_INVENTORY_ZONES" -ne "$BUDDY_BATCH_ZONES" \
  || "$ZONE_INVENTORY_FRAMES" -ne "$BUDDY_BATCH_FRAMES" ]]; then
  echo "BOOT DIAGNOSIS: exact per-zone inventory does not match the Buddy batch preflight." >&2
  exit 1
fi
if ! grep -Fq '[DEBUG] ZYROS_BUDDY_ZONE_INVENTORY_REPORTED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: source-derived per-zone inventory marker was not found." >&2
  exit 1
fi

if [[ "$EXPECT_BUDDY_PAGE_TABLE_TEST" == "1" ]]; then
  python3 scripts/check_apic_publication.py --cycle-log "$SERIAL_LOG" --profile "$LOG_PREFIX"
  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: real Buddy-backed detached page-table experiment did not complete." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_APIC_DISCOVERY_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: APIC register-decoder/GSI contract marker is missing." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_APIC_ACTIVE_WINDOW_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: APIC active-window geometry contract marker is missing." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_APIC_MMIO_DETACHED_MAPPING_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: detached UC MMIO PAT mapping round-trip did not complete." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_APIC_ACTIVE_WINDOW_PREFLIGHT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: read-only active-root APIC window preflight marker is missing." >&2
    exit 1
  fi

  if ! grep -Eq '\[APIC-ACTIVE-WINDOW-PREFLIGHT\] base=0xfffffe0000000000 pages=[1-9] leading_guard=0xfffffdfffffff000 trailing_guard=0xfffffe000000[0-9a-f]+ reserved_end=0xfffffe000000[0-9a-f]+ active_root_unchanged=1 interrupts_disabled=1 tlb_invalidations=0 software_pte_writes=0 status=passed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active-root APIC window, guard, or no-mutation evidence is missing." >&2
    exit 1
  fi

  if ! grep -Eq '\[APIC-MMIO-DETACHED\] pages=[1-9][0-9]* mapped_unmapped=[1-9][0-9]* rollback=1 detached_root=1 active_table_frames=[1-9][0-9]* alias_records=[0-9]+ alias_storage_bytes=1792 pat_uc_index=[0-7] fresh_alias_audit=1 tlb_invalidations=0 status=passed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: live APIC detached mapping, rollback, or no-TLB evidence is missing." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_APIC_ACTIVE_TRANSACTION_PLAN_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active-root APIC transaction planning marker is missing." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_APIC_OFFLINE_SUBTREE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: offline APIC page-table subtree construction/audit marker is missing." >&2
    exit 1
  fi

  if ! grep -Eq '\[APIC-ACTIVE-SUBTREE\] frames=[1-4] frames_zeroed=[1-4] frames_cleared=[1-4] frames_released=[1-4] parent_level=[2-5] parent_index=[0-9]+ intermediate_links=[0-3] leaf_mappings=[1-9] guard_pages=2 guard_slots_zero=1 active_parent_unchanged=1 pat_uc_index=[0-7] paging_state_verified=1 apic_base_verified=1 active_root_pte_writes=0 tlb_invalidations=0 mmio_dereferences=0 status=passed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: offline APIC subtree, guard, PAT, cleanup, or no-active-root-mutation evidence is missing." >&2
    exit 1
  fi

  if ! grep -Eq '\[APIC-ACTIVE-TXN-PLAN\] pages=[1-9] guard_pages=2 active_tables=[1-9][0-9]* missing_tables=[0-4] frames_zeroed=[0-4] frames_released=[0-4] aliases=0 alias_storage_bytes=1792 tlb_plans=([3-9]|1[01]) pat_uc_index=[0-7] paging_levels=[45] target_path_entries=[1-4] target_first_missing_level=[0-5] target_missing_level_mask=[0-9]+ target_missing_parent_table=0x[0-9a-f]+ target_missing_parent_index=[0-9]+ target_leaf_table_present=[01] target_leaf_index_first=[0-9]+ target_leaf_index_last=[0-9]+ trailing_guard_leaf_index=[0-9]+ leading_guard_path_entries=[1-4] leading_guard_first_missing_level=[0-5] leading_guard_missing_level_mask=[0-9]+ leading_guard_missing_parent_table=0x[0-9a-f]+ leading_guard_missing_parent_index=[0-9]+ leading_guard_leaf_table_present=[01] leading_guard_leaf_index=[0-9]+ paging_state_verified=1 nxe_enabled=1 apic_base_verified=1 active_root_unchanged=1 interrupts_disabled=1 software_pte_writes=0 tlb_invalidations=0 status=passed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active-root APIC transaction plan, alias, table-frame, or INVLPG evidence is missing." >&2
    exit 1
  fi

  ACTIVE_TXN_COUNTS="$(sed -nE 's/.*\[APIC-ACTIVE-TXN-PLAN\] pages=([0-9]+) guard_pages=([0-9]+).* tlb_plans=([0-9]+) pat_uc_index=.*/\1 \2 \3/p' "$SERIAL_LOG" | tail -n 1)"
  if [[ -z "$ACTIVE_TXN_COUNTS" ]]; then
    echo "BOOT DIAGNOSIS: active-root APIC target/guard/TLB counts could not be parsed." >&2
    exit 1
  fi
  read -r ACTIVE_PAGE_COUNT ACTIVE_GUARD_PAGE_COUNT ACTIVE_TLB_PLAN_COUNT <<< "$ACTIVE_TXN_COUNTS"
  if (( ACTIVE_GUARD_PAGE_COUNT != 2 || ACTIVE_TLB_PLAN_COUNT != ACTIVE_PAGE_COUNT + ACTIVE_GUARD_PAGE_COUNT )); then
    echo "BOOT DIAGNOSIS: active-root APIC TLB plan count does not equal target pages plus both guards." >&2
    exit 1
  fi

  ACTIVE_PATH_LINE="$(grep -E '^\[APIC-ACTIVE-TXN-PLAN\] ' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
  ACTIVE_PATH_FIELDS="$(awk '{
    for (i = 1; i <= NF; i++) {
      split($i, pair, "=");
      values[pair[1]] = pair[2];
    }
    printf "%s %s %s %s %s %s %s %s %s %s %s %s %s %s %s %s %s %s",
      values["missing_tables"], values["paging_levels"], values["target_path_entries"],
      values["target_first_missing_level"], values["target_missing_level_mask"],
      values["target_missing_parent_table"], values["target_missing_parent_index"],
      values["target_leaf_table_present"], values["target_leaf_index_first"],
      values["target_leaf_index_last"], values["trailing_guard_leaf_index"],
      values["leading_guard_path_entries"], values["leading_guard_first_missing_level"],
      values["leading_guard_missing_level_mask"], values["leading_guard_missing_parent_table"],
      values["leading_guard_missing_parent_index"],
      values["leading_guard_leaf_table_present"], values["leading_guard_leaf_index"];
  }' <<<"$ACTIVE_PATH_LINE")"
  if [[ -z "$ACTIVE_PATH_FIELDS" ]]; then
    echo "BOOT DIAGNOSIS: exact active-root target/guard parent-path evidence could not be parsed." >&2
    exit 1
  fi
  read -r ACTIVE_MISSING_TABLES ACTIVE_PAGING_LEVELS TARGET_PATH_ENTRIES TARGET_FIRST_MISSING_LEVEL TARGET_MISSING_LEVEL_MASK TARGET_MISSING_PARENT_TABLE TARGET_MISSING_PARENT_INDEX TARGET_LEAF_TABLE_PRESENT TARGET_LEAF_INDEX_FIRST TARGET_LEAF_INDEX_LAST TRAILING_GUARD_LEAF_INDEX LEADING_GUARD_PATH_ENTRIES LEADING_GUARD_FIRST_MISSING_LEVEL LEADING_GUARD_MISSING_LEVEL_MASK LEADING_GUARD_MISSING_PARENT_TABLE LEADING_GUARD_MISSING_PARENT_INDEX LEADING_GUARD_LEAF_TABLE_PRESENT LEADING_GUARD_LEAF_INDEX <<< "$ACTIVE_PATH_FIELDS"

  # Reconcile the prefix probes against the independent Buddy event counters.
  # The detached experiment also acquires one frame per paging level plus one backing frame.
  if ! awk -v required="$ACTIVE_MISSING_TABLES" -v levels="$ACTIVE_PAGING_LEVELS" -v plans="$ACTIVE_TLB_PLAN_COUNT" \
      -v parent_level="$TARGET_FIRST_MISSING_LEVEL" -v parent_index="$TARGET_MISSING_PARENT_INDEX" '
    function fields(out, i, pair) {
      sub(/\r$/, "")
      for (i = 2; i <= NF; i++) {
        if (split($i, pair, "=") != 2 || pair[1] in out) exit 1
        out[pair[1]] = pair[2]
      }
    }
    $1 == "[APIC-RETAINED-PREFLIGHT]" {
      if (++preflights != 1 || NF != 10) exit 1
      fields(preflight)
    }
    $1 == "[APIC-PARENT-CAS-PROBE]" {
      if (preflights != 1 || ++probes != 1 || NF != 26) exit 1
      fields(cas)
    }
    $1 == "[APIC-RETAINED-ABORT]" {
      if (probes != 1 || ++aborts != 1 || NF != 11) exit 1
      fields(reclaim)
    }
    $1 == "[APIC-RETAINED-OWNERSHIP]" {
      if (summaries != 1 || ++proofs != 1 || NF != 10) exit 1
      fields(proof)
    }
    $1 == "[ALLOCATOR-TELEMETRY]" && $2 == "backend=buddy" &&
        $3 == "scope=page_table_validation" && $4 ~ /^zones=/ {
      if (aborts != 1 || ++summaries != 1) exit 1
      fields(buddy)
    }
    END {
      if (proofs != 1 || summaries != 1 || required !~ /^[1-4]$/ || levels !~ /^[45]$/) exit 1
      if (required >= levels || preflights != 1) exit 1
      if (preflight["frames"] !~ /^[1-4]$/ || preflight["frames"] != required ||
          preflight["entries_checked"] !~ /^[1-9][0-9]*$/ ||
          preflight["entries_checked"] != required * 512 ||
          preflight["tlb_plans"] !~ /^([3-9]|1[01])$/ || preflight["tlb_plans"] != plans ||
          preflight["post_tlb_plans"] !~ /^([3-9]|1[01])$/ || preflight["post_tlb_plans"] != plans ||
          preflight["gap_rejected"] !~ /^1$/ || preflight["swap_rejected"] !~ /^1$/ ||
          preflight["active_root_pte_writes"] !~ /^0$/ || preflight["tlb_invalidations"] !~ /^0$/ ||
          preflight["status"] != "passed") exit 1
      if (probes != 1 || cas["parent_level"] !~ /^[2-5]$/ ||
          cas["parent_aliases"] !~ /^1$/ || cas["parent_edges"] !~ /^[0-3]$/ ||
          cas["parent_edges"] != levels - parent_level ||
          cas["parent_level"] != parent_level || cas["parent_level"] != required + 1 ||
          cas["parent_index"] !~ /^(0|[1-9][0-9]*)$/ || cas["parent_index"] > 511 ||
          cas["parent_index"] != parent_index || cas["local_installs"] !~ /^1$/ ||
          cas["held_tokens"] !~ /^[1-4]$/ || cas["held_tokens"] != required ||
          cas["linked_allocated"] !~ /^[1-4]$/ || cas["linked_allocated"] != cas["held_tokens"] ||
          cas["linked_free"] !~ /^1[2-5]$/ || cas["linked_free"] != 16 - required ||
          cas["linked_entries"] !~ /^[1-9][0-9]*$/ ||
          cas["linked_entries"] != preflight["entries_checked"] ||
          cas["atomic_leaves"] !~ /^[1-9]$/ || cas["atomic_leaves"] != plans - 2 ||
          cas["simulated_accessed_retries"] !~ /^1$/ || cas["detach_conflicts"] !~ /^8$/ ||
          cas["blocked_returns"] !~ /^3$/ || cas["recovery_blocks"] !~ /^3$/ ||
          cas["local_unlinks"] !~ /^1$/ ||
          cas["conflicts_rejected"] !~ /^7$/ || cas["live_zero_cas"] !~ /^1$/ ||
          cas["active_root_pte_writes"] !~ /^1$/ || cas["active_publications"] !~ /^0$/ ||
          cas["pre_invlpg"] !~ /^([3-9]|1[01])$/ || cas["pre_invlpg"] != plans ||
          cas["linked_invlpg"] !~ /^([3-9]|1[01])$/ || cas["linked_invlpg"] != plans ||
          cas["detached_invlpg"] !~ /^([3-9]|1[01])$/ || cas["detached_invlpg"] != plans ||
          cas["window_unmapped"] !~ /^1$/ || cas["tlb_invalidations"] !~ /^[1-9][0-9]*$/ ||
          cas["tlb_invalidations"] != 3 * plans || cas["status"] != "passed") exit 1
      if (aborts != 1 ||
          reclaim["frames_cleared"] !~ /^[1-4]$/ || reclaim["frames_cleared"] != required ||
          reclaim["zero_entries"] !~ /^[1-9][0-9]*$/ ||
          reclaim["zero_entries"] != preflight["entries_checked"] ||
          reclaim["frames_released"] !~ /^[1-4]$/ || reclaim["frames_released"] != required ||
          reclaim["free_frames"] !~ /^16$/ || reclaim["conflict_rejected"] !~ /^1$/ ||
          reclaim["atomic_parent_zero"] !~ /^1$/ || reclaim["bad_slots_rejected"] !~ /^2$/ ||
          reclaim["active_root_pte_writes"] !~ /^0$/ || reclaim["tlb_invalidations"] !~ /^0$/ ||
          reclaim["status"] != "passed") exit 1
      releases = required * (required - 1) / 2
      events = levels + 1 + required + releases
      if (proof["frames"] !~ /^[1-4]$/ || proof["frames"] != required ||
          proof["token_slots_verified"] !~ /^1$/ ||
          proof["buddy_allocated_frames"] !~ /^[1-4]$/ || proof["buddy_allocated_frames"] != required ||
          proof["buddy_free_frames"] !~ /^1[2-5]$/ || proof["buddy_free_frames"] != 16 - required ||
          proof["abort_probes"] !~ /^[1-4]$/ || proof["abort_probes"] != required ||
          proof["abort_releases"] !~ /^[0136]$/ || proof["abort_releases"] != releases ||
          proof["active_root_pte_writes"] !~ /^0$/ || proof["tlb_invalidations"] !~ /^0$/ ||
          proof["status"] != "passed") exit 1
      if (buddy["valid"] !~ /^1$/ || buddy["zones"] !~ /^1$/ || buddy["total_frames"] !~ /^16$/ ||
          buddy["current_allocated_frames"] !~ /^0$/ || buddy["current_allocated_blocks"] !~ /^0$/ ||
          buddy["current_free_block_slots"] !~ /^1$/ ||
          buddy["peak_allocated_frames"] !~ /^[56]$/ || buddy["peak_allocated_frames"] != levels + 1 ||
          buddy["peak_allocated_blocks"] !~ /^[56]$/ || buddy["peak_allocated_blocks"] != levels + 1 ||
          buddy["allocations"] !~ /^[1-9][0-9]*$/ || buddy["allocations"] != events ||
          buddy["releases"] !~ /^[1-9][0-9]*$/ || buddy["releases"] != events) exit 1
    }
  ' "$SERIAL_LOG"; then
    echo "BOOT DIAGNOSIS: APIC preflight, parent CAS probe, abort, Buddy accounting or ownership did not reconcile." >&2
    exit 1
  fi

  ACTIVE_SUBTREE_LINE="$(grep -E '^\[APIC-ACTIVE-SUBTREE\] ' "$SERIAL_LOG" 2>/dev/null | tail -n 1 || true)"
  ACTIVE_SUBTREE_FIELDS="$(awk '{
    for (i = 1; i <= NF; i++) {
      split($i, pair, "=");
      values[pair[1]] = pair[2];
    }
    printf "%s %s %s %s %s %s %s %s %s %s %s %s %s %s %s %s %s",
      values["frames"], values["frames_zeroed"], values["frames_cleared"],
      values["frames_released"], values["parent_level"], values["parent_index"],
      values["intermediate_links"], values["leaf_mappings"], values["guard_pages"],
      values["guard_slots_zero"], values["active_parent_unchanged"],
      values["pat_uc_index"], values["paging_state_verified"], values["apic_base_verified"],
      values["active_root_pte_writes"], values["tlb_invalidations"], values["mmio_dereferences"];
  }' <<<"$ACTIVE_SUBTREE_LINE")"
  if [[ -z "$ACTIVE_SUBTREE_FIELDS" ]]; then
    echo "BOOT DIAGNOSIS: offline APIC subtree evidence could not be parsed." >&2
    exit 1
  fi
  read -r SUBTREE_FRAMES SUBTREE_FRAMES_ZEROED SUBTREE_FRAMES_CLEARED SUBTREE_FRAMES_RELEASED SUBTREE_PARENT_LEVEL SUBTREE_PARENT_INDEX SUBTREE_LINKS SUBTREE_LEAVES SUBTREE_GUARD_PAGES SUBTREE_GUARD_ZERO SUBTREE_PARENT_UNCHANGED SUBTREE_PAT_INDEX SUBTREE_PAGING_VERIFIED SUBTREE_APIC_BASE_VERIFIED SUBTREE_ACTIVE_WRITES SUBTREE_TLB_INVALIDATIONS SUBTREE_MMIO_DEREFERENCES <<< "$ACTIVE_SUBTREE_FIELDS"
  ACTIVE_PLAN_PAT_INDEX="$(sed -nE 's/.*\[APIC-ACTIVE-TXN-PLAN\].* pat_uc_index=([0-7]).*/\1/p' "$SERIAL_LOG" | tail -n 1)"
  if (( SUBTREE_FRAMES != ACTIVE_MISSING_TABLES \
      || SUBTREE_FRAMES_ZEROED != SUBTREE_FRAMES \
      || SUBTREE_FRAMES_CLEARED != SUBTREE_FRAMES \
      || SUBTREE_FRAMES_RELEASED != SUBTREE_FRAMES \
      || SUBTREE_PARENT_LEVEL != TARGET_FIRST_MISSING_LEVEL \
      || SUBTREE_PARENT_INDEX != TARGET_MISSING_PARENT_INDEX \
      || SUBTREE_LINKS != SUBTREE_FRAMES - 1 \
      || SUBTREE_LEAVES != ACTIVE_PAGE_COUNT \
      || SUBTREE_GUARD_PAGES != 2 \
      || SUBTREE_GUARD_ZERO != 1 \
      || SUBTREE_PARENT_UNCHANGED != 1 \
      || SUBTREE_PAT_INDEX != ACTIVE_PLAN_PAT_INDEX \
      || SUBTREE_PAGING_VERIFIED != 1 \
      || SUBTREE_APIC_BASE_VERIFIED != 1 \
      || SUBTREE_ACTIVE_WRITES != 0 \
      || SUBTREE_TLB_INVALIDATIONS != 0 \
      || SUBTREE_MMIO_DEREFERENCES != 0 )); then
    echo "BOOT DIAGNOSIS: offline APIC subtree does not reconcile with the exact active path plan." >&2
    exit 1
  fi
  if (( TARGET_LEAF_INDEX_FIRST != 0 \
      || TARGET_LEAF_INDEX_LAST != ACTIVE_PAGE_COUNT - 1 \
      || TRAILING_GUARD_LEAF_INDEX != ACTIVE_PAGE_COUNT \
      || LEADING_GUARD_LEAF_INDEX != 511 )); then
    echo "BOOT DIAGNOSIS: active-root APIC path leaf indices do not match the 2 MiB-aligned reserved window." >&2
    exit 1
  fi
  if (( ACTIVE_PAGING_LEVELS != 4 && ACTIVE_PAGING_LEVELS != 5 )); then
    echo "BOOT DIAGNOSIS: unsupported paging-level count in APIC path plan." >&2
    exit 1
  fi
  EXPECTED_TARGET_PATH_ENTRIES=$((ACTIVE_PAGING_LEVELS - TARGET_FIRST_MISSING_LEVEL + 1))
  EXPECTED_LEADING_PATH_ENTRIES=$((ACTIVE_PAGING_LEVELS - LEADING_GUARD_FIRST_MISSING_LEVEL + 1))
  if (( TARGET_FIRST_MISSING_LEVEL == 0 )); then
    EXPECTED_TARGET_PATH_ENTRIES=$((ACTIVE_PAGING_LEVELS - 1))
  fi
  if (( ACTIVE_MISSING_TABLES == 0 )); then
    if (( TARGET_MISSING_PARENT_INDEX != 65535 )); then
      echo "BOOT DIAGNOSIS: complete target path unexpectedly reports a missing parent index." >&2
      exit 1
    fi
  elif (( TARGET_MISSING_PARENT_INDEX > 511 )); then
    echo "BOOT DIAGNOSIS: target missing-parent index is outside the 512-entry table." >&2
    exit 1
  fi
  if (( LEADING_GUARD_FIRST_MISSING_LEVEL == 0 )); then
    EXPECTED_LEADING_PATH_ENTRIES=$((ACTIVE_PAGING_LEVELS - 1))
  fi
  if (( TARGET_PATH_ENTRIES != EXPECTED_TARGET_PATH_ENTRIES \
      || LEADING_GUARD_PATH_ENTRIES != EXPECTED_LEADING_PATH_ENTRIES )); then
    echo "BOOT DIAGNOSIS: active APIC path depth does not match the captured paging level and first-missing level." >&2
    exit 1
  fi

  if (( ACTIVE_MISSING_TABLES == 0 )); then
    if (( TARGET_FIRST_MISSING_LEVEL != 0 \
        || TARGET_MISSING_LEVEL_MASK != 0 \
        || TARGET_MISSING_PARENT_TABLE != 0 \
        || TARGET_LEAF_TABLE_PRESENT != 1 )); then
      echo "BOOT DIAGNOSIS: fully present target path reports inconsistent missing-table evidence." >&2
      exit 1
    fi
  else
    EXPECTED_TARGET_MISSING_LEVEL_MASK=0
    for ((level = TARGET_FIRST_MISSING_LEVEL - 1; level >= 1; level--)); do
      EXPECTED_TARGET_MISSING_LEVEL_MASK=$((EXPECTED_TARGET_MISSING_LEVEL_MASK | (1 << level)))
    done
    if (( TARGET_FIRST_MISSING_LEVEL == 0 \
        || ACTIVE_MISSING_TABLES != TARGET_FIRST_MISSING_LEVEL - 1 \
        || TARGET_MISSING_LEVEL_MASK != EXPECTED_TARGET_MISSING_LEVEL_MASK \
        || TARGET_MISSING_PARENT_TABLE == 0 \
        || TARGET_LEAF_TABLE_PRESENT != 0 )); then
      echo "BOOT DIAGNOSIS: missing target path does not identify its first absent parent and suffix." >&2
      exit 1
    fi
  fi
  if (( LEADING_GUARD_FIRST_MISSING_LEVEL == 0 )); then
    if (( LEADING_GUARD_MISSING_LEVEL_MASK != 0 )); then
      echo "BOOT DIAGNOSIS: complete leading-guard path reports missing child levels." >&2
      exit 1
    fi
  else
    EXPECTED_LEADING_MISSING_LEVEL_MASK=0
    for ((level = LEADING_GUARD_FIRST_MISSING_LEVEL - 1; level >= 1; level--)); do
      EXPECTED_LEADING_MISSING_LEVEL_MASK=$((EXPECTED_LEADING_MISSING_LEVEL_MASK | (1 << level)))
    done
    if (( LEADING_GUARD_MISSING_LEVEL_MASK != EXPECTED_LEADING_MISSING_LEVEL_MASK )); then
      echo "BOOT DIAGNOSIS: leading-guard missing-level mask does not match its first absent parent." >&2
      exit 1
    fi
  fi
  if (( LEADING_GUARD_FIRST_MISSING_LEVEL == 0 )); then
    if (( LEADING_GUARD_MISSING_PARENT_TABLE != 0 || LEADING_GUARD_MISSING_PARENT_INDEX != 65535 )); then
      echo "BOOT DIAGNOSIS: complete leading-guard path unexpectedly reports a missing parent." >&2
      exit 1
    fi
  elif (( LEADING_GUARD_MISSING_PARENT_TABLE == 0 || LEADING_GUARD_MISSING_PARENT_INDEX > 511 )); then
    echo "BOOT DIAGNOSIS: leading-guard missing-parent slot is not a valid table entry." >&2
    exit 1
  fi
  if (( LEADING_GUARD_LEAF_TABLE_PRESENT == 1 && LEADING_GUARD_FIRST_MISSING_LEVEL != 0 )); then
    echo "BOOT DIAGNOSIS: leading guard leaf table and missing-parent evidence conflict." >&2
    exit 1
  fi
  if (( LEADING_GUARD_LEAF_TABLE_PRESENT == 0 && LEADING_GUARD_FIRST_MISSING_LEVEL == 0 )); then
    echo "BOOT DIAGNOSIS: leading guard path is incomplete without identifying a missing level." >&2
    exit 1
  fi

  if ! grep -Eq '\[BUDDY-PGTABLE\] zone_base=0x[0-9a-f]+ zone_frames=16 table_frames=[45] backing_frame=0x[0-9a-f]+ mapped_va=0x[0-9a-f]+ released_table_frames=[45] final_free_frames=16' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: Buddy-backed page-table accounting report is missing or inconsistent." >&2
    exit 1
  fi

  if ! grep -Eq '\[BUDDY-HHDM-ACTIVE\] pages=16 writable=16 user=0 executable=16 wx=16 source=limine-inherited scope=reserved-test-zone phase=pre-transition remediation=committed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active Buddy test-zone HHDM permission/provenance report is missing or inconsistent." >&2
    exit 1
  fi

  if ! grep -Eq '\[BUDDY-HHDM-NX-PREFLIGHT\] pages=16 tlb_plans=16 nxe=1 interrupts_disabled=1 status=passed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: NXE, interrupt and per-page TLB preflight evidence is missing." >&2
    exit 1
  fi

  if ! grep -Eq '\[BUDDY-PHYSICAL-ALIASES\] entries=32 hhdm_pages=16 kernel_image_pages=16 executable_entries=16 wx_entries_before=16 writable_table_pages=1 mutation=committed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: complete physical-alias inventory or writable leaf-table preflight is missing or inconsistent." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_PHYSICAL_ALIAS_INVENTORY_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: complete active physical-alias inventory marker was not found." >&2
    exit 1
  fi

  if ! grep -Eq '\[BUDDY-HHDM-NX-COMMIT\] pages=16 ptes_updated=16 tlb_invalidations=16 post_executable_aliases=0 post_wx_aliases=0 rollback=not-needed status=committed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active HHDM NX transaction did not commit and verify all 16 pages." >&2
    exit 1
  fi

  if ! grep -Eq '\[BUDDY-PHYSICAL-ALIASES-POST\] entries=32 hhdm_pages=16 kernel_image_pages=16 executable_entries=0 wx_entries=0 writable_table_pages=0 status=verified' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: post-transition physical-alias audit did not prove complete W^X remediation." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_HHDM_NX_COMMIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: reserved-zone HHDM NX commit marker was not found." >&2
    exit 1
  fi

  if ! grep -Eq '\[APIC-TABLE-ALIAS-SUMMARY\] frames=([1-9][0-9]*) aliases=\1 hhdm=\1 executable=\1 non_hhdm_executable=0 large_executable=0 user=0 duplicate_pte_slots_within_frame=0 mutation=0 tlb_invalidations=0 status=complete' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: complete read-only active-table alias topology was not reported." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_ACTIVE_TABLE_ALIAS_TOPOLOGY_COMPLETE' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active-table alias topology completion marker was not found." >&2
    exit 1
  fi

  if ! grep -Eq '\[ACTIVE-PTE-ATOMIC-TEST\] publish_retries=2 restore_retries=2 preserved_ad=1 unexpected_state_rejected=1 status=verified' "$SERIAL_LOG" 2>/dev/null; then
    echo "ACTIVE PTE ATOMIC TEST FAILED: deterministic A/D race retry and rollback preservation were not proven." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_ACTIVE_TABLE_PTE_ATOMIC_UPDATE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "ACTIVE PTE ATOMIC TEST FAILED: atomic update contract marker was not found." >&2
    exit 1
  fi

  if ! grep -Eq '\[APIC-ACTIVE-TABLE-HHDM-NX\] frames=([1-9][0-9]*) ptes_updated=\1 tlb_invalidations=\1 pte_cas_retries=[0-9]+ executable_aliases_before=\1 executable_aliases_after=0 cross_frame_duplicate_pte_slots=0 mutation=NX-only status=committed' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active page-table HHDM NX transaction did not harden and verify every exact leaf." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_ACTIVE_TABLE_HHDM_NX_COMMIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active page-table HHDM NX commit marker was not found." >&2
    exit 1
  fi

  if [[ "$EXPECT_HHDM_NX_ROLLBACK_TEST" == "1" ]]; then
    if ! grep -Eq '\[BUDDY-HHDM-NX-ROLLBACK-TEST\] published_ptes=16 injected_after_tlb_invalidations=5 restored_ptes=16 rollback_tlb_invalidations=16 alias_audit_restored=1 status=verified' "$SERIAL_LOG" 2>/dev/null; then
      echo "HHDM NX ROLLBACK TEST FAILED: partial-commit fault injection did not restore all original PTEs, all TLB entries, and the alias audit." >&2
      exit 1
    fi
    if ! grep -Fq '[DEBUG] ZYROS_BUDDY_HHDM_NX_ROLLBACK_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
      echo "HHDM NX ROLLBACK TEST FAILED: reserved-zone rollback verification marker was not found." >&2
      exit 1
    fi
    if ! grep -Eq '\[APIC-ACTIVE-TABLE-NX-ROLLBACK-TEST\] frames=([1-9][0-9]*) published_ptes=\1 injected_after_tlb_invalidations=5 restored_ptes=\1 rollback_tlb_invalidations=\1 alias_audit_restored=1 cross_frame_duplicate_pte_slots=0 status=verified' "$SERIAL_LOG" 2>/dev/null; then
      echo "ACTIVE TABLE NX ROLLBACK TEST FAILED: the partial active-table transaction was not fully restored." >&2
      exit 1
    fi
    if ! grep -Fq '[DEBUG] ZYROS_ACTIVE_TABLE_HHDM_NX_ROLLBACK_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
      echo "ACTIVE TABLE NX ROLLBACK TEST FAILED: active-table rollback marker was not found." >&2
      exit 1
    fi
  fi

  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_PHYSICAL_ALIAS_POST_AUDIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: post-transition physical-alias audit marker was not found." >&2
    exit 1
  fi

  if ! grep -Fq '[DEBUG] ZYROS_BUDDY_ACTIVE_HHDM_PERMISSION_INVENTORY_REPORTED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: active Buddy HHDM permission audit marker was not found." >&2
    exit 1
  fi

else
  if grep -Fq '[BUDDY-PGTABLE]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_APIC_DISCOVERY_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_APIC_ACTIVE_WINDOW_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_APIC_ACTIVE_WINDOW_PREFLIGHT_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_APIC_ACTIVE_TRANSACTION_PLAN_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_APIC_OFFLINE_SUBTREE_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_ACTIVE_TABLE_HHDM_NX_COMMIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_ACTIVE_TABLE_PTE_ATOMIC_UPDATE_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[ACTIVE-PTE-ATOMIC-TEST]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_ACTIVE_TABLE_HHDM_NX_ROLLBACK_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null \
    || grep -Fq '[APIC-ACTIVE-TABLE-HHDM-NX]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-ACTIVE-TABLE-NX-ROLLBACK-TEST]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-ACTIVE-TXN-PLAN]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-ACTIVE-SUBTREE]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-LIVE-' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq 'phase=buddy_apic_published ' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-RETAINED-PREFLIGHT]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-PARENT-CAS-PROBE]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-RETAINED-ABORT]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[APIC-RETAINED-OWNERSHIP]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[BUDDY-HHDM-ACTIVE]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[BUDDY-HHDM-NX-PREFLIGHT]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[BUDDY-PHYSICAL-ALIASES]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[BUDDY-PHYSICAL-ALIASES-POST]' "$SERIAL_LOG" 2>/dev/null \
    || grep -Fq '[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "Production QEMU profile unexpectedly included the Buddy page-table validation experiment." >&2
    exit 1
  fi
fi

if ! grep -Fq '[DEBUG] ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: candidate page-table HHDM reachability audit marker was not found." >&2
  exit 1
fi

if ! grep -Eq '\[TABLE-HHDM\] workspace_frames=512 active_frames=[0-9]+' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the full 512-frame candidate page-table workspace was not audited." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: complete detached kernel address-space marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_ACTIVATION_READINESS_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: activation-readiness contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Read-only activation rehearsal passed; CR3 and CPU paging state unchanged' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: read-only activation rehearsal did not complete." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_ACTIVATION_REHEARSAL_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: read-only activation rehearsal marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[READINESS-CHECKS] cpu_stable=1 interrupts_disabled=1 stack_in_range=1 stack_headroom=1 stack_mapped=1 descriptors=1 code_segment=1 exception_path=1 tss_ist=1 ldt_inactive=1 hhdm=1 candidate_tables=1 candidate_root=1 rollback_root=1 allocator=1 single_bsp=1' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: one or more active-to-candidate transition dependency checks failed." >&2
  exit 1
fi

if ! grep -Fq '[ACTIVATION-READINESS] decision=NO-GO blockers=1 ' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: readiness report did not produce the expected single rollback blocker." >&2
  exit 1
fi

if ! grep -Fq '[BLOCKER] this normal boot did not execute the test-only rollback probe; production activation remains disabled' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the expected rollback blocker was not reported." >&2
  exit 1
fi

if ! grep -Fq '[TLB-PLAN] non_global=' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the PCID/non-global/global TLB strategy was not reported." >&2
  exit 1
fi

if [[ "$EXPECT_CR3_ROLLBACK_TEST" == "1" ]]; then
  if ! grep -Fq '[NO-GO] Normal boot keeps address-space activation disabled; the rollback probe is test-only and does not prove production switching safety.' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: the rollback profile final NO-GO decision was not documented." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_ACTIVATION_READINESS_NO_GO_EXPECTED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: expected activation-readiness NO-GO marker was not found." >&2
    exit 1
  fi
  if grep -Fq '[GATE-' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: GATE records present in the NO-GO rollback profile." >&2
    exit 1
  fi
else
  if ! grep -Fq '[GATE-PENDING] Pre-gate readiness is NO-GO with blocker 19 only; production rollback probe and activation run at the gate point.' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: the GATE-PENDING pre-gate NO-GO decision was not documented." >&2
    exit 1
  fi
fi

# NV-01b: the unified live production runtime runs in the normal
# profile only. Capacity-fallback profiles carry exactly one
# [RT-SKIP]; every other isolated profile carries zero [RT-.
if [[ "$LOG_PREFIX" == "qemu-normal" ]]; then
  for RT_RECORD in '[RT-BASE]' '[RT-APIC]' '[RT-INIT-BASE]' '[RT-STORE-BASE]' '[RT-LIVE]' '[RT-INIT-EXIT]' '[RT-RESULT]' '[RT-POWER]' '[RT-NODE-ID]' '[RT-HEALTH]' '[RT-STORE-WRITE]' '[RT-STORE-FLUSH]' '[RT-NET-BASE]' '[RT-NET-SELFTEST]' '[RT-NET-PROBE]'; do
    if [[ "$(grep -Fc "$RT_RECORD" "$SERIAL_LOG" 2>/dev/null || true)" -ne 1 ]]; then
      echo "BOOT DIAGNOSIS: NV-01b record $RT_RECORD is missing or duplicated in normal boot." >&2
      exit 1
    fi
  done
  if [[ "$(grep -Fc '[RT-LOAD]' "$SERIAL_LOG" 2>/dev/null || true)" -ne 5 ]]; then
    echo "BOOT DIAGNOSIS: NV-01b load evidence is not exactly five records." >&2
    exit 1
  fi
  if [[ "$(grep -Fc '[RT-WAKE]' "$SERIAL_LOG" 2>/dev/null || true)" -ne 8 ]]; then
    echo "BOOT DIAGNOSIS: NV-01b wake evidence is not exactly eight records." >&2
    exit 1
  fi
  # NV-03..NV-07/AD-07: IPC + console + ELF + supervision +
  # operator command + storage counts.
  for RT_COUNT in '[RT-INIT-WRITE] 19' '[RT-IPC-SEND] 133' '[RT-IPC-RECV] 133' '[RT-CONSOLE-OUT] 39' '[RT-CONSOLE-LINE] 17' '[RT-SPAWN] 31' '[RT-REAP] 31' '[RT-ELF-LOAD] 6' '[RT-ELF-REJECT] 2' '[RT-SVC-START] 9' '[RT-SVC-EXIT] 9' '[RT-SVC-HEARTBEAT] 1' '[RT-SVC-FAILED] 2' '[RT-SVC-REJECT] 2' '[RT-SVC-STATUS] 8' '[RT-OP-CMD] 16' '[RT-POWER-STOP] 6' '[RT-STORE-READ] 2' '[RT-KILL] 4' '[RT-SVC-CONTROL] 2' '[RT-SVC-STOP-TIMEOUT] 1'; do
    RT_RECORD="${RT_COUNT% *}"
    RT_EXPECTED="${RT_COUNT##* }"
    if [[ "$(grep -Fc "$RT_RECORD" "$SERIAL_LOG" 2>/dev/null || true)" -ne "$RT_EXPECTED" ]]; then
      echo "BOOT DIAGNOSIS: NV-07 record $RT_RECORD count is not exactly $RT_EXPECTED in normal boot." >&2
      exit 1
    fi
  done
  if ! grep -Fq 'ZYROS-CONSOLE-OK' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: NV-03 console service raw output is missing." >&2
    exit 1
  fi
  if ! grep -Fq 'elf-ok' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: NV-04 ELF workload console output is missing." >&2
    exit 1
  fi
  if ! grep -Fq 'rust-ok' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: AD-07 Rust hello console output is missing." >&2
    exit 1
  fi
  if ! grep -Fq '[RT-ELF-REJECT] image=12 class=quota errno=12 frames=0' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: AD-07 quota rejection record is missing." >&2
    exit 1
  fi
  for OP_TEXT in 'unknown command' 'commands: help health status device agent fabric spawn kill svc net ping udp tcp dhcp dns read write fs format reboot shutdown' 'status: fault=failed/2/killed ok=running/0/none once=stopped/0/nonzero-exit net=running/0/none kill=idle/0/none' 'kill net: status=265 restarted=1' 'spawn: exit=42' 'kill: status=265 restarted=1' 'health: id=' 'node: id=' 'note: stored' 'note: hello-zyros' '[RT-POWER] request=shutdown mechanism=debug-exit port=0x501 deferred=finalize'; do
    if ! grep -Fq "$OP_TEXT" "$SERIAL_LOG" 2>/dev/null; then
      echo "BOOT DIAGNOSIS: NV-07 operator output missing: $OP_TEXT" >&2
      exit 1
    fi
  done
  # NW-03/NW-04: present NIC proves 46 frame records,
  # two 4/4 pings and two 4/4 UDP echo sessions (the
  # host peer already verified byte-exact echoes); the
  # no-NIC control proves zero frames, two classed
  # 0/4 pings and two 0/4 udp results with the demo
  # intact.
  if [[ "${QEMU_TEST_NO_NIC:-0}" == "1" ]]; then
    if [[ "$(grep -Fc '[RT-NET-FRAME]' "$SERIAL_LOG" 2>/dev/null || true)" -ne 0 ]] \
        || [[ "$(grep -Fc 'ping: replies=0/4 arp=no drops=0' "$SERIAL_LOG" 2>/dev/null || true)" -ne 2 ]] \
        || [[ "$(grep -Fc 'udp: echoes=0/4 drops=0' "$SERIAL_LOG" 2>/dev/null || true)" -ne 2 ]] \
        || ! grep -Fq 'net: mac=00:00:00:00:00:00 ip=10.0.2.15 gw=10.0.2.2 present=0' "$SERIAL_LOG" 2>/dev/null; then
      echo "BOOT DIAGNOSIS: NW-04 absent-NIC net evidence is missing or inconsistent." >&2
      exit 1
    fi
  else
    if [[ "$(grep -Fc '[RT-NET-FRAME]' "$SERIAL_LOG" 2>/dev/null || true)" -ne 46 ]] \
        || [[ "$(grep -Fc 'ping: replies=4/4 arp=ok drops=0' "$SERIAL_LOG" 2>/dev/null || true)" -ne 2 ]] \
        || [[ "$(grep -Fc 'udp: echoes=4/4 drops=4' "$SERIAL_LOG" 2>/dev/null || true)" -ne 2 ]] \
        || ! grep -Fq 'net: mac=52:54:00:12:34:56 ip=10.0.2.15 gw=10.0.2.2 present=1' "$SERIAL_LOG" 2>/dev/null; then
      echo "BOOT DIAGNOSIS: NW-04 present-NIC net evidence is missing or inconsistent." >&2
      exit 1
    fi
  fi
  if grep -Fq -e '[RT-FAIL]' -e '[RT-SKIP]' -e '[RT-INIT-KILL]' -e '[RT-INIT-LIVE]' -e 'terminal=watchdog' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: NV-01b failure, skip, init-kill, watchdog or stale init-live record present in normal boot." >&2
    exit 1
  fi
  # ADR-098: the normal two-boot profile is the validation
  # (demo) scenario; production isolation is proven by the
  # serial and diagnostic controls, not here.
  if ! grep -Fq 'workers=4 users=1 entities=5 quantum=4 tick_cap=1024' "$SERIAL_LOG" 2>/dev/null \
      || ! grep -Fq 'mode=validation watchdog=bounded' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: validation scenario geometry is missing in normal boot." >&2
    exit 1
  fi
  if ! grep -Eq '\[RT-RESULT\] terminal=clean ticks=[1-9][0-9]* .*spurious=0 .*dispatcher_ticks=0 irq_ticks=0 .*buddy_delta=(105|121) .*mode=validation watchdog=bounded .*retained=1 if=0' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: NV-01b clean terminal evidence is missing or inconsistent." >&2
    exit 1
  fi
  # NV-07 boot 2 must see the note boot 1 stored, with the
  # boot counter incremented (unless a local control skipped
  # boot 1 on a reused/corrupted image).
  if [[ "${QEMU_TEST_SKIP_BOOT1:-0}" != "1" ]]; then
    if ! grep -Eq '\[RT-STORE-BASE\] .*boot_count=2 seq=3 .*note_at_boot=1' "$SERIAL_LOG" 2>/dev/null \
        || ! grep -Eq '\[RT-NODE-ID\] id=0x[0-9a-f]{16} boot_count=2 generated=0 persisted=1' "$SERIAL_LOG" 2>/dev/null \
        || grep -Fq 'note: empty' "$SERIAL_LOG" 2>/dev/null; then
      echo "BOOT DIAGNOSIS: NV-07 persistence across the scripted reboot is missing." >&2
      exit 1
    fi
  fi
  if ! grep -Fq '[DEBUG] ZYROS_RUNTIME_LIVE' "$DEBUGCON_LOG" 2>/dev/null \
      || ! grep -Fq '[DEBUG] ZYROS_RUNTIME_LOAD' "$DEBUGCON_LOG" 2>/dev/null \
      || ! grep -Fq '[DEBUG] ZYROS_RUNTIME_DONE' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: NV-01b runtime debug markers were not found." >&2
    exit 1
  fi
elif [[ -n "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]; then
  if [[ "$(grep -Fc '[RT-' "$SERIAL_LOG" 2>/dev/null || true)" -ne 1 ]] \
      || ! grep -Fq '[RT-SKIP] class=buddy-capacity retained=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: capacity-fallback profile must carry exactly one [RT-SKIP] class=buddy-capacity." >&2
    exit 1
  fi
else
  if grep -Fq '[RT-' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: NV-01b runtime records contaminate an isolated profile." >&2
    exit 1
  fi
fi

if ! grep -Eq '2m_mappings=[1-9][0-9]*' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the detached HHDM did not exercise any 2 MiB mappings." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Native detached x86-64 multi-mapping page-table test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached native multi-mapping page-table test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_NATIVE_PAGING_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: native page-table mapping debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_MULTI_MAPPING_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: native multi-mapping page-table debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Detached page-table unmap and empty-table reclamation test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached page-table unmap/reclamation test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_UNMAP_RECLAIM_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached page-table unmap/reclamation debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Detached page-table translation test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached page-table translation test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_DETACHED_TRANSLATION_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached page-table translation debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Detached 4 KiB page permission-protection lifecycle test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached 4 KiB page permission-protection test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_PAGE_PROTECTION_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached page-protection debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Detached guard-page reservation and release test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached guard-page reservation/release test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_GUARD_PAGE_TEST_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: detached guard-page debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Guard-only page-table branch reclamation test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: guard-only page-table branch reclamation test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_GUARD_PAGE_RECLAIM_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: guard-page reclamation debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Registered native address-space lifecycle test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: registered native address-space lifecycle test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: registered native address-space debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Registered address-space guard lifecycle test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: registered address-space guard lifecycle test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_REGISTERED_GUARD_PAGE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: registered guard-page debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Concurrent isolated address-space test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: concurrent isolated address-space test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Borrowed active physical-page mapping test passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: borrowed active physical-page mapping test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BORROWED_FRAME_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: borrowed physical-page mapping test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: concurrent address-space isolation debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Critical mapping builder rejected undersized workspace without writes' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: critical mapping builder did not fail closed on a short workspace." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_CRITICAL_MAPPING_WORKSPACE_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: critical mapping workspace marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Shared supervisor kernel mapping and rollback tests passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: shared supervisor kernel mapping tests did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: shared kernel mapping debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Kernel mapping region reservation and batch transaction tests passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: kernel mapping region transaction tests did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_KERNEL_MAPPING_REGION_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: kernel mapping region debug marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Guarded shared kernel-region transaction tests passed' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: guarded shared kernel-region transaction tests did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_GUARDED_KERNEL_REGION_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: guarded kernel-region debug marker was not found." >&2
  exit 1
fi


if ! grep -Fq '[ OK ] Dedicated 80 KiB bootstrap stack bounds validated' "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the dedicated kernel bootstrap stack was not validated." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOTSTRAP_STACK_VALIDATED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: the dedicated bootstrap stack validation marker was not found." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bootstrap stack watermark/canary-zone audit did not complete." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_CONTRACT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: bootstrap stack watermark contract test did not pass." >&2
  exit 1
fi

if ! grep -Fq '[DEBUG] ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: final runtime-ready stack watermark audit did not pass." >&2
  exit 1
fi

STACK_TELEMETRY="$(
  python3 scripts/check-stack-telemetry.py --serial-log "$SERIAL_LOG"
)" || exit 1
while IFS=$'\t' read -r phase stack_bytes high_water headroom canary; do
  STACK_HEADROOM_BY_PHASE["$phase"]="$headroom"
  case "$phase" in
    pre_reclaim)
      STACK_PRE_RECLAIM_HEADROOM_BYTES="$headroom"
      ;;
    pre_cr3_transition)
      STACK_PRE_CR3_TRANSITION_HEADROOM_BYTES="$headroom"
      ;;
    final_runtime_ready)
      STACK_FINAL_HEADROOM_BYTES="$headroom"
      ;;
    buddy_run_entry)
      STACK_BUDDY_RUN_ENTRY_HEADROOM_BYTES="$headroom"
      ;;
    buddy_alias_audit_complete)
      STACK_BUDDY_ALIAS_AUDIT_HEADROOM_BYTES="$headroom"
      ;;
    buddy_nx_transition_complete)
      STACK_BUDDY_NX_TRANSITION_HEADROOM_BYTES="$headroom"
      ;;
    buddy_final_audit_complete)
      STACK_BUDDY_FINAL_AUDIT_HEADROOM_BYTES="$headroom"
      ;;
  esac
done <<< "$STACK_TELEMETRY"
if [[ "$EXPECT_BUDDY_PAGE_TABLE_TEST" == "1" ]]; then
  for phase in \
    buddy_active_table_nx_commit_entry \
    buddy_active_table_nx_commit_snapshots_collected \
    buddy_active_table_nx_commit_plans_built \
    buddy_active_table_nx_commit_prewrite_revalidated \
    buddy_active_table_nx_commit_ptes_published \
    buddy_active_table_nx_commit_tlb_invalidations_complete \
    buddy_active_table_nx_commit_ptes_verified \
    buddy_active_table_nx_commit_alias_audit_complete \
    buddy_active_table_nx_commit_complete; do
    headroom="${STACK_HEADROOM_BY_PHASE[$phase]:-}"
    if [[ -z "$headroom" || "$headroom" -lt 32768 ]]; then
      echo "BOOT DIAGNOSIS: active-table NX checkpoint $phase has less than 32 KiB bootstrap-stack headroom." >&2
      exit 1
    fi
  done
  if [[ "$EXPECT_HHDM_NX_ROLLBACK_TEST" == "1" ]]; then
    for phase in \
      buddy_active_table_nx_probe_entry \
      buddy_active_table_nx_probe_snapshots_collected \
      buddy_active_table_nx_probe_plans_built \
      buddy_active_table_nx_probe_prewrite_revalidated \
      buddy_active_table_nx_probe_ptes_published \
      buddy_active_table_nx_probe_fault_injected \
      buddy_active_table_nx_probe_rollback_ptes_validated \
      buddy_active_table_nx_probe_rollback_ptes_restored \
      buddy_active_table_nx_probe_rollback_tlb_invalidated \
      buddy_active_table_nx_probe_rollback_translations_verified \
      buddy_active_table_nx_probe_rollback_alias_audit_verified; do
      headroom="${STACK_HEADROOM_BY_PHASE[$phase]:-}"
      if [[ -z "$headroom" || "$headroom" -lt 32768 ]]; then
        echo "BOOT DIAGNOSIS: active-table NX rollback checkpoint $phase has less than 32 KiB bootstrap-stack headroom." >&2
        exit 1
      fi
    done
  fi
fi
if [[ "$EXPECT_BUDDY_PAGE_TABLE_TEST" == "1" ]]; then
  active_table_commit_min=81920
  for phase in \
    buddy_active_table_nx_commit_entry \
    buddy_active_table_nx_commit_snapshots_collected \
    buddy_active_table_nx_commit_plans_built \
    buddy_active_table_nx_commit_prewrite_revalidated \
    buddy_active_table_nx_commit_ptes_published \
    buddy_active_table_nx_commit_tlb_invalidations_complete \
    buddy_active_table_nx_commit_ptes_verified \
    buddy_active_table_nx_commit_alias_audit_complete \
    buddy_active_table_nx_commit_complete; do
    headroom="${STACK_HEADROOM_BY_PHASE[$phase]}"
    if [[ "$headroom" -lt "$active_table_commit_min" ]]; then
      active_table_commit_min="$headroom"
    fi
  done
  STACK_ACTIVE_TABLE_NX_COMMIT_MIN_HEADROOM_BYTES="$active_table_commit_min"
  for phase in \
    buddy_apic_active_plan_prepared \
    buddy_apic_active_plan_frames_allocated \
    buddy_apic_active_plan_frames_zeroed \
    buddy_apic_offline_subtree_build_attempted \
    buddy_apic_published \
    buddy_apic_offline_subtree_frames_cleared \
    buddy_apic_active_plan_frames_released; do
    headroom="${STACK_HEADROOM_BY_PHASE[$phase]:-}"
    if [[ -z "$headroom" || "$headroom" -lt 32768 ]]; then
      echo "BOOT DIAGNOSIS: APIC active-plan checkpoint $phase has less than 32 KiB bootstrap-stack headroom." >&2
      exit 1
    fi
  done
  if [[ "$EXPECT_HHDM_NX_ROLLBACK_TEST" == "1" ]]; then
    active_table_rollback_min=81920
    for phase in \
      buddy_active_table_nx_probe_entry \
      buddy_active_table_nx_probe_snapshots_collected \
      buddy_active_table_nx_probe_plans_built \
      buddy_active_table_nx_probe_prewrite_revalidated \
      buddy_active_table_nx_probe_ptes_published \
      buddy_active_table_nx_probe_fault_injected \
      buddy_active_table_nx_probe_rollback_ptes_validated \
      buddy_active_table_nx_probe_rollback_ptes_restored \
      buddy_active_table_nx_probe_rollback_tlb_invalidated \
      buddy_active_table_nx_probe_rollback_translations_verified \
      buddy_active_table_nx_probe_rollback_alias_audit_verified; do
      headroom="${STACK_HEADROOM_BY_PHASE[$phase]}"
      if [[ "$headroom" -lt "$active_table_rollback_min" ]]; then
        active_table_rollback_min="$headroom"
      fi
    done
    STACK_ACTIVE_TABLE_NX_ROLLBACK_MIN_HEADROOM_BYTES="$active_table_rollback_min"
  fi
fi
STACK_NX_COMMIT_ENTRY_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_entry]:-—}"
STACK_NX_COMMIT_SNAPSHOTS_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_snapshots_collected]:-—}"
STACK_NX_COMMIT_PLANS_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_plans_built]:-—}"
STACK_NX_COMMIT_PREWRITE_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_prewrite_revalidated]:-—}"
STACK_NX_COMMIT_PTES_PUBLISHED_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_ptes_published]:-—}"
STACK_NX_COMMIT_TLB_COMPLETE_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_tlb_invalidations_complete]:-—}"
STACK_NX_COMMIT_PTES_VERIFIED_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_ptes_verified]:-—}"
STACK_NX_COMMIT_ALIAS_AUDIT_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_alias_audit_complete]:-—}"
STACK_NX_COMMIT_COMPLETE_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_commit_complete]:-—}"
STACK_NX_PROBE_ENTRY_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_entry]:-—}"
STACK_NX_PROBE_SNAPSHOTS_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_snapshots_collected]:-—}"
STACK_NX_PROBE_PLANS_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_plans_built]:-—}"
STACK_NX_PROBE_PREWRITE_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_prewrite_revalidated]:-—}"
STACK_NX_PROBE_PTES_PUBLISHED_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_ptes_published]:-—}"
STACK_NX_PROBE_FAULT_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_fault_injected]:-—}"
STACK_NX_PROBE_ROLLBACK_PTES_VALIDATED_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_rollback_ptes_validated]:-—}"
STACK_NX_PROBE_ROLLBACK_PTES_RESTORED_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_rollback_ptes_restored]:-—}"
STACK_NX_PROBE_ROLLBACK_TLB_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_rollback_tlb_invalidated]:-—}"
STACK_NX_PROBE_ROLLBACK_TRANSLATIONS_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_rollback_translations_verified]:-—}"
STACK_NX_PROBE_ROLLBACK_ALIAS_AUDIT_HEADROOM_BYTES="${STACK_HEADROOM_BY_PHASE[buddy_nx_probe_rollback_alias_audit_verified]:-—}"
if [[ "$EXPECT_CR3_ROLLBACK_TEST" == "1" ]]; then
  EXPECTED_STACK_PROFILE_CHECKPOINT="post_cr3_rollback"
elif [[ -n "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]; then
  EXPECTED_STACK_PROFILE_CHECKPOINT="post_pmm_capacity_fallback"
else
  EXPECTED_STACK_PROFILE_CHECKPOINT="post_buddy_runtime"
fi
if ! grep -Fq "[STACK-CHECKPOINT] phase=$EXPECTED_STACK_PROFILE_CHECKPOINT " "$SERIAL_LOG" 2>/dev/null; then
  echo "BOOT DIAGNOSIS: expected profile-specific stack checkpoint $EXPECTED_STACK_PROFILE_CHECKPOINT is missing." >&2
  exit 1
fi
if [[ "$STACK_PRE_RECLAIM_HEADROOM_BYTES" == "—" \
      || "$STACK_PRE_CR3_TRANSITION_HEADROOM_BYTES" == "—" \
      || "$STACK_FINAL_HEADROOM_BYTES" == "—" ]]; then
  echo "BOOT DIAGNOSIS: phase-specific bootstrap stack telemetry is incomplete." >&2
  exit 1
fi
if [[ "$EXPECT_BUDDY_PAGE_TABLE_TEST" == "1" ]]; then
  if [[ "$STACK_BUDDY_RUN_ENTRY_HEADROOM_BYTES" == "—" \
        || "$STACK_BUDDY_ALIAS_AUDIT_HEADROOM_BYTES" == "—" \
        || "$STACK_BUDDY_NX_TRANSITION_HEADROOM_BYTES" == "—" \
        || "$STACK_BUDDY_FINAL_AUDIT_HEADROOM_BYTES" == "—" ]]; then
    echo "BOOT DIAGNOSIS: internal Buddy experiment stack telemetry is incomplete." >&2
    exit 1
  fi
  if [[ "$STACK_NX_COMMIT_ENTRY_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_SNAPSHOTS_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_PLANS_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_PREWRITE_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_PTES_PUBLISHED_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_TLB_COMPLETE_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_PTES_VERIFIED_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_ALIAS_AUDIT_HEADROOM_BYTES" == "—" \
      || "$STACK_NX_COMMIT_COMPLETE_HEADROOM_BYTES" == "—" ]]; then
    echo "BOOT DIAGNOSIS: internal HHDM NX commit stack telemetry is incomplete." >&2
    exit 1
  fi
else
  if [[ "$STACK_BUDDY_RUN_ENTRY_HEADROOM_BYTES" != "—" \
        || "$STACK_BUDDY_ALIAS_AUDIT_HEADROOM_BYTES" != "—" \
        || "$STACK_BUDDY_NX_TRANSITION_HEADROOM_BYTES" != "—" \
        || "$STACK_BUDDY_FINAL_AUDIT_HEADROOM_BYTES" != "—" \
        || "$STACK_NX_COMMIT_ENTRY_HEADROOM_BYTES" != "—" ]]; then
    echo "Production QEMU profile unexpectedly emitted Buddy page-table experiment telemetry." >&2
    exit 1
  fi
fi
if [[ "$EXPECT_HHDM_NX_ROLLBACK_TEST" == "1" \
      && ( "$STACK_NX_PROBE_ENTRY_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_SNAPSHOTS_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_PLANS_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_PREWRITE_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_PTES_PUBLISHED_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_FAULT_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_ROLLBACK_PTES_VALIDATED_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_ROLLBACK_PTES_RESTORED_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_ROLLBACK_TLB_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_ROLLBACK_TRANSLATIONS_HEADROOM_BYTES" == "—" \
        || "$STACK_NX_PROBE_ROLLBACK_ALIAS_AUDIT_HEADROOM_BYTES" == "—" ) ]]; then
  echo "BOOT DIAGNOSIS: HHDM NX rollback-probe stack telemetry is incomplete." >&2
  exit 1
fi
echo "[QEMU] bootstrap_stack_pre_reclaim_headroom_bytes=$STACK_PRE_RECLAIM_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_pre_cr3_transition_headroom_bytes=$STACK_PRE_CR3_TRANSITION_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_final_headroom_bytes=$STACK_FINAL_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_buddy_run_entry_headroom_bytes=$STACK_BUDDY_RUN_ENTRY_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_buddy_alias_audit_headroom_bytes=$STACK_BUDDY_ALIAS_AUDIT_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_buddy_nx_transition_headroom_bytes=$STACK_BUDDY_NX_TRANSITION_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_buddy_final_audit_headroom_bytes=$STACK_BUDDY_FINAL_AUDIT_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_entry_headroom_bytes=$STACK_NX_COMMIT_ENTRY_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_snapshots_headroom_bytes=$STACK_NX_COMMIT_SNAPSHOTS_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_plans_headroom_bytes=$STACK_NX_COMMIT_PLANS_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_prewrite_headroom_bytes=$STACK_NX_COMMIT_PREWRITE_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_ptes_published_headroom_bytes=$STACK_NX_COMMIT_PTES_PUBLISHED_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_tlb_complete_headroom_bytes=$STACK_NX_COMMIT_TLB_COMPLETE_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_ptes_verified_headroom_bytes=$STACK_NX_COMMIT_PTES_VERIFIED_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_alias_audit_headroom_bytes=$STACK_NX_COMMIT_ALIAS_AUDIT_HEADROOM_BYTES"
echo "[QEMU] bootstrap_stack_nx_commit_complete_headroom_bytes=$STACK_NX_COMMIT_COMPLETE_HEADROOM_BYTES"



if [[ "$EXPECT_IST_TEST" == "1" ]]; then
  if ! grep -Fq '[IST-TEST] vector=3 frame_on_ist1=1' "$SERIAL_LOG" 2>/dev/null; then
    echo "IST TEST FAILED: the INT3 exception frame was not placed on the dedicated IST1 stack." >&2
    exit 1
  fi
  if ! grep -Fq '[ OK ] Dedicated IST1 stack switch verified' "$SERIAL_LOG" 2>/dev/null; then
    echo "IST TEST FAILED: the exception dispatcher did not verify the IST1 frame range." >&2
    exit 1
  fi
elif [[ "$EXPECT_CR3_ROLLBACK_TEST" == "1" ]]; then
  if ! grep -Fq '[TRANSITION-ROLLBACK] status=restored candidate_active=1 ' "$SERIAL_LOG" 2>/dev/null; then
    echo "CR3 ROLLBACK TEST FAILED: the exception path did not verify restoration of the old CR3." >&2
    exit 1
  fi
  if ! grep -Fq '[TRANSITION-ROLLBACK-IRETQ] opcode=ud2 rip_advanced=2 rollback_verified=1 status=resume' "$SERIAL_LOG" 2>/dev/null; then
    echo "CR3 ROLLBACK TEST FAILED: the verified #UD path did not return through IRETQ." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_DIAGNOSTICS_EMITTED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "CR3 ROLLBACK TEST FAILED: post-resume per-condition diagnostics were not emitted." >&2
    grep -E '^\[(CR3-POST-RESUME|PMM-CR3-POST-RESUME|TRANSITION-ROLLBACK)' "$SERIAL_LOG" >&2 || true
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "CR3 ROLLBACK TEST FAILED: the post-resume retention audit did not pass. Per-condition diagnostics follow:" >&2
    grep -E '^\[(CR3-POST-RESUME|PMM-CR3-POST-RESUME|TRANSITION-ROLLBACK)' "$SERIAL_LOG" >&2 || true
    exit 1
  fi
  if ! grep -Fq '[TRANSITION-ROLLBACK-RESUME] exception_returned=1 old_root_active=1 interrupts_disabled=1 candidate_frames_retained=1 status=verified' "$SERIAL_LOG" 2>/dev/null; then
    echo "CR3 ROLLBACK TEST FAILED: execution did not resume safely on the original CR3." >&2
    exit 1
  fi
  if ! grep -Fq '[DEBUG] ZYROS_CR3_ROLLBACK_RESUMED' "$DEBUGCON_LOG" 2>/dev/null; then
    echo "CR3 ROLLBACK TEST FAILED: the resumed continuation marker is missing." >&2
    exit 1
  fi

  for diagnostic in \
    '[CR3-POST-RESUME-ROOT]' \
    '[CR3-POST-RESUME-WORKSPACE]' \
    '[CR3-POST-RESUME-KERNEL]' \
    '[CR3-POST-RESUME-STACK]' \
    '[CR3-POST-RESUME-PMM]' \
    '[CR3-POST-RESUME-CHECKS]'; do
    if ! grep -Fq "$diagnostic" "$SERIAL_LOG" 2>/dev/null; then
      echo "CR3 ROLLBACK TEST FAILED: missing diagnostic record $diagnostic." >&2
      grep -E '^\[(CR3-POST-RESUME|PMM-CR3-POST-RESUME|TRANSITION-ROLLBACK)' "$SERIAL_LOG" >&2 || true
      exit 1
    fi
  done

  POST_RESUME_CHECKS_LINE="$(grep -F '[CR3-POST-RESUME-CHECKS]' "$SERIAL_LOG" | tail -n 1 || true)"
  if [[ "$POST_RESUME_CHECKS_LINE" != *"root=1"* \
      || "$POST_RESUME_CHECKS_LINE" != *"workspace=1"* \
      || "$POST_RESUME_CHECKS_LINE" != *"kernel_translation=1"* \
      || "$POST_RESUME_CHECKS_LINE" != *"stack_in_range=1"* \
      || "$POST_RESUME_CHECKS_LINE" != *"stack_translation=1"* \
      || "$POST_RESUME_CHECKS_LINE" != *"pmm=1"* \
      || "$POST_RESUME_CHECKS_LINE" != *"failure_mask=0x0000000000000000"* ]]; then
    echo "CR3 ROLLBACK TEST FAILED: one or more post-resume retention predicates failed." >&2
    echo "Observed: $POST_RESUME_CHECKS_LINE" >&2
    exit 1
  fi

  POST_RESUME_LINE="$(grep -F '[PMM-CR3-POST-RESUME]' "$SERIAL_LOG" | tail -n 1 || true)"
  if [[ -z "$POST_RESUME_LINE" ]]; then
    echo "CR3 ROLLBACK TEST FAILED: the post-IRETQ candidate retention audit is missing." >&2
    exit 1
  fi
  for required in \
    "consistent=1" \
    "root_verified=1" \
    "kernel_translation_verified=1" \
    "stack_translation_verified=1" \
    "unique_frames=1" \
    "root_slot_verified=1" \
    "claims_clear=1" \
    "interrupts_disabled=1" \
    "quiescence=deferred" \
    "status=verified"; do
    if [[ "$POST_RESUME_LINE" != *"$required"* ]]; then
      echo "CR3 ROLLBACK TEST FAILED: post-resume audit lacks $required." >&2
      echo "Observed: $POST_RESUME_LINE" >&2
      exit 1
    fi
  done

  POST_ALLOCATED="$(sed -n 's/.* allocated=\([0-9][0-9]*\).*/\1/p' <<<"$POST_RESUME_LINE")"
  POST_CANDIDATE_FRAMES="$(sed -n 's/.* candidate_frames=\([0-9][0-9]*\).*/\1/p' <<<"$POST_RESUME_LINE")"
  POST_CANDIDATE_USED="$(sed -n 's/.* candidate_used=\([0-9][0-9]*\).*/\1/p' <<<"$POST_RESUME_LINE")"
  POST_CANDIDATE_AVAILABLE="$(sed -n 's/.* candidate_available=\([0-9][0-9]*\).*/\1/p' <<<"$POST_RESUME_LINE")"
  POST_WORKSPACE_SLOTS="$(sed -n 's/.* workspace_slots=\([0-9][0-9]*\).*/\1/p' <<<"$POST_RESUME_LINE")"
  POST_ACTIVE_SLOTS="$(sed -n 's/.* active_slots=\([0-9][0-9]*\).*/\1/p' <<<"$POST_RESUME_LINE")"
  if [[ -z "$POST_ALLOCATED" || -z "$POST_CANDIDATE_FRAMES" \
      || -z "$POST_CANDIDATE_USED" || -z "$POST_CANDIDATE_AVAILABLE" \
      || -z "$POST_WORKSPACE_SLOTS" || -z "$POST_ACTIVE_SLOTS" \
      || "$POST_ALLOCATED" -ne "$POST_CANDIDATE_FRAMES" \
      || "$POST_CANDIDATE_FRAMES" -ne "$POST_WORKSPACE_SLOTS" \
      || "$POST_CANDIDATE_USED" -ne "$POST_ACTIVE_SLOTS" \
      || "$POST_CANDIDATE_USED" -le 0 \
      || $((POST_CANDIDATE_USED + POST_CANDIDATE_AVAILABLE)) -ne "$POST_WORKSPACE_SLOTS" ]]; then
    echo "CR3 ROLLBACK TEST FAILED: post-resume candidate-frame accounting is inconsistent." >&2
    echo "Observed: $POST_RESUME_LINE" >&2
    exit 1
  fi

  TRANSITION_LINE="$(grep -F '[TRANSITION] old_cr3=' "$SERIAL_LOG" | tail -n 1)"
  ROLLBACK_LINE="$(grep -F '[TRANSITION-ROLLBACK]' "$SERIAL_LOG" | tail -n 1)"
  OLD_CR3="$(sed -E 's/.* old_cr3=(0x[0-9a-f]{16}).*/\1/' <<<"$TRANSITION_LINE")"
  CANDIDATE_CR3="$(sed -E 's/.* candidate_cr3=(0x[0-9a-f]{16}).*/\1/' <<<"$TRANSITION_LINE")"
  EXPECTED_CR3="$(sed -E 's/.* expected_cr3=(0x[0-9a-f]{16}).*/\1/' <<<"$ROLLBACK_LINE")"
  ACTIVE_BEFORE_CR3="$(sed -E 's/.* active_before=(0x[0-9a-f]{16}).*/\1/' <<<"$ROLLBACK_LINE")"
  OBSERVED_CR3="$(sed -E 's/.* observed_cr3=(0x[0-9a-f]{16}).*/\1/' <<<"$ROLLBACK_LINE")"
  if [[ -z "$OLD_CR3" || -z "$CANDIDATE_CR3" || -z "$EXPECTED_CR3" \
     || -z "$ACTIVE_BEFORE_CR3" || -z "$OBSERVED_CR3" \
     || "$CANDIDATE_CR3" != "$ACTIVE_BEFORE_CR3" \
     || "$OLD_CR3" != "$EXPECTED_CR3" \
     || "$EXPECTED_CR3" != "$OBSERVED_CR3" ]]; then
    echo "CR3 ROLLBACK TEST FAILED: the active candidate and restored old CR3 values do not match the requested transition." >&2
    exit 1
  fi
elif [[ "$EXPECT_EXCEPTION_TEST" == "1" ]]; then
  if ! grep -Fq '[EXCEPTION] vector=3 error=0x0000000000000000' "$SERIAL_LOG" 2>/dev/null; then
    echo "EXCEPTION TEST FAILED: the expected INT3 exception was not reported." >&2
    exit 1
  fi
  if ! grep -Fq '[ OK ] CPU exception handler captured exception' "$SERIAL_LOG" 2>/dev/null; then
    echo "EXCEPTION TEST FAILED: the common exception handler did not complete its report." >&2
    exit 1
  fi
else
  if ! grep -Fq '[ OK ] ZyrOS is alive. CPU halted safely.' "$SERIAL_LOG" 2>/dev/null; then
    echo "BOOT DIAGNOSIS: the normal boot-complete marker was not found." >&2
    exit 1
  fi
fi

# A terminal marker alone is not sufficient: the complete serial/debugcon
# acceptance audit below must still pass. Timeout remains a fail-closed watchdog.
# NV-06: normal boot shuts QEMU down itself via the
# isa-debug-exit device after the terminal marker (status
# (0x10 << 1) | 1 = 33); every other profile still ends via
# QMP quit with status 0. A marker-observed race where QMP
# quit lands first (status 0) is also accepted for normal.
DEBUG_EXIT_OK=0
if [[ "$LOG_PREFIX" == "qemu-normal" && "$QEMU_STATUS" -eq 33 ]] \
    && grep -Fq '[RT-POWER] request=shutdown mechanism=debug-exit' "$SERIAL_LOG" 2>/dev/null; then
  DEBUG_EXIT_OK=1
fi
if [[ "$QMP_QUIT_SENT" -ne 1 && "$DEBUG_EXIT_OK" -ne 1 ]]; then
  if [[ "$QEMU_STATUS" -eq 124 || "$QEMU_STATUS" -eq 137 ]]; then
    echo "QEMU TEST FAILED: completion marker was not observed before the watchdog timeout." >&2
  else
    echo "QEMU TEST FAILED: QEMU exited before the expected completion marker (status $QEMU_STATUS)." >&2
  fi
  exit 1
fi

if [[ "$QEMU_STATUS" -ne 0 ]]; then
  if [[ "$DEBUG_EXIT_OK" -ne 1 ]]; then
    echo "QEMU TEST FAILED: QMP shutdown returned unexpected status $QEMU_STATUS." >&2
    exit 1
  fi
fi

if [[ "$EXPECT_RUNTIME_ALLOCATOR_TELEMETRY" == "1" ]]; then
  if ! grep -Fq '[ALLOCATOR-TELEMETRY] backend=pmm scope=boot_domain ' "$SERIAL_LOG" 2>/dev/null; then
    echo "QEMU TEST FAILED: PMM runtime allocator telemetry is missing." >&2
    exit 1
  fi
  if ! grep -Fq '[ALLOCATOR-TELEMETRY] backend=buddy scope=' "$SERIAL_LOG" 2>/dev/null; then
    echo "QEMU TEST FAILED: Buddy runtime allocator telemetry is missing." >&2
    exit 1
  fi
  if [[ "$EXPECT_CR3_ROLLBACK_TEST" == "1" || -n "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]; then
    if ! grep -Eq '\[ALLOCATOR-TELEMETRY\] backend=buddy scope=page_table_validation .* current_allocated_frames=0 current_allocated_blocks=0 .*valid=1' "$SERIAL_LOG"; then
      echo "QEMU TEST FAILED: no quiescent, valid Buddy validation telemetry summary was found." >&2
      exit 1
    fi
  else
    TELEMETRY_RETAINED="$(sed -nE 's/^\[BUDDY-RETAINED-TABLES\] retained=([0-9]+) .*/\1/p' "$SERIAL_LOG" | tail -n 1)"
    if [[ -z "$TELEMETRY_RETAINED" ]] \
      || ! grep -Eq "\[ALLOCATOR-TELEMETRY\] backend=buddy scope=boot_manager .* current_allocated_frames=${TELEMETRY_RETAINED} current_allocated_blocks=${TELEMETRY_RETAINED} .*valid=1" "$SERIAL_LOG"; then
      echo "QEMU TEST FAILED: Buddy boot-manager telemetry current allocation is not exactly the retained live tables." >&2
      exit 1
    fi
  fi
fi

PROFILE_ACCEPTANCE="PASS"
echo
if [[ "$EXPECT_HHDM_NX_ROLLBACK_TEST" == "1" ]]; then
  echo "QEMU HHDM NX partial-commit rollback test passed."
elif [[ "$EXPECT_IST_TEST" == "1" ]]; then
  echo "QEMU IST1 stack-switch test passed."
elif [[ "$EXPECT_CR3_ROLLBACK_TEST" == "1" ]]; then
  echo "QEMU post-switch CR3 rollback test passed."
elif [[ "$EXPECT_EXCEPTION_TEST" == "1" ]]; then
  echo "QEMU exception smoke test passed."
else
  echo "QEMU normal boot smoke test passed."
fi
