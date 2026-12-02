#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

ISO="build/zyros.iso"
TIMEOUT_SECONDS="${QEMU_TEST_TIMEOUT_SECONDS:-15}"
SERIAL_LOG="build/qemu-serial.log"
DEBUGCON_LOG="build/qemu-debugcon.log"
QEMU_LOG="build/qemu-debug.log"
QEMU_STDOUT_LOG="build/qemu-stdout.log"

for tool in qemu-system-x86_64 timeout; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "Missing required tool: $tool" >&2
    exit 1
  }
done

test -f "$ISO" || {
  echo "Missing $ISO. Run ./scripts/make-iso.sh first." >&2
  exit 1
}

mkdir -p build
rm -f "$SERIAL_LOG" "$DEBUGCON_LOG" "$QEMU_LOG" "$QEMU_STDOUT_LOG"

set +e
timeout --signal=TERM --kill-after=2s "${TIMEOUT_SECONDS}s" \
  qemu-system-x86_64 \
    -machine q35 \
    -m 256M \
    -cdrom "$ISO" \
    -boot d \
    -display none \
    -serial "file:$SERIAL_LOG" \
    -debugcon "file:$DEBUGCON_LOG" \
    -global isa-debugcon.iobase=0xe9 \
    -d guest_errors,cpu_reset \
    -D "$QEMU_LOG" \
    -monitor none \
    -no-reboot \
    -no-shutdown >"$QEMU_STDOUT_LOG" 2>&1
QEMU_STATUS=$?
set -e

echo "===== Limine + COM1 serial output ====="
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
  echo >&2
  echo "BOOT DIAGNOSIS: the kernel entry marker was not reached." >&2
  echo "Use the Limine serial output and QEMU diagnostics above to locate the handoff failure." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] Limine memory map validated' "$SERIAL_LOG" 2>/dev/null; then
  echo >&2
  echo "BOOT DIAGNOSIS: kernel entry was reached, but Limine memory-map validation did not complete." >&2
  echo "Inspect the serial log for the exact validation error." >&2
  exit 1
fi

if ! grep -Fq '[ OK ] ZyrOS is alive. CPU halted safely.' "$SERIAL_LOG" 2>/dev/null; then
  echo >&2
  echo "BOOT DIAGNOSIS: the kernel entry was reached, but the expected COM1 message was not completed." >&2
  echo "Inspect the debugcon markers to distinguish a COM1 issue from a kernel fault." >&2
  exit 1
fi

# The current kernel intentionally halts forever; timeout is the expected stop.
if [[ "$QEMU_STATUS" -ne 124 && "$QEMU_STATUS" -ne 137 ]]; then
  echo "QEMU exited unexpectedly with status $QEMU_STATUS." >&2
  exit 1
fi

echo
echo "QEMU boot smoke test passed."
