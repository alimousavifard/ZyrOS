#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

ISO="build/zyros.iso"
TIMEOUT_SECONDS="${QEMU_TEST_TIMEOUT_SECONDS:-8}"
LOG_FILE="$(mktemp)"
trap 'rm -f "$LOG_FILE"' EXIT

command -v qemu-system-x86_64 >/dev/null 2>&1 || {
  echo "Missing required tool: qemu-system-x86_64" >&2
  exit 1
}
command -v timeout >/dev/null 2>&1 || {
  echo "Missing required tool: timeout" >&2
  exit 1
}
test -f "$ISO" || {
  echo "Missing $ISO. Run ./scripts/make-iso.sh first." >&2
  exit 1
}

set +e
timeout --signal=TERM --kill-after=2s "${TIMEOUT_SECONDS}s" \
  qemu-system-x86_64 \
    -machine q35 \
    -m 256M \
    -cdrom "$ISO" \
    -boot d \
    -display none \
    -serial stdio \
    -monitor none \
    -no-reboot \
    -no-shutdown >"$LOG_FILE" 2>&1
QEMU_STATUS=$?
set -e

cat "$LOG_FILE"

if ! grep -Fq '[ OK ] ZyrOS is alive. CPU halted safely.' "$LOG_FILE"; then
  echo "QEMU did not reach the expected ZyrOS kernel message." >&2
  exit 1
fi

# The current kernel intentionally halts forever, so timeout is the expected
# way to stop QEMU after collecting its serial output.
if [[ "$QEMU_STATUS" -ne 124 && "$QEMU_STATUS" -ne 137 ]]; then
  echo "QEMU exited unexpectedly with status $QEMU_STATUS." >&2
  exit 1
fi

echo "QEMU boot smoke test passed."
