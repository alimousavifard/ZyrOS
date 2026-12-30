# Local operator input on q35

Candidate for WBS 02.01, extending the operator console in ADR-088 and
the operational build selection in ADR-098. The opt-in keyboard image
accepts commands from the local keyboard. COM1 carries output only.
Use it in a disposable VM where the local keyboard is trusted. Anyone
controlling that keyboard has the same operator access as a serial user,
including power and storage commands. No login or physical hardware
support is implied.

## Build and try

Run from the repository root on a Linux development host.

```bash
mkdir -p build
rustc --edition=2021 --test -D warnings src/drivers/ps2.rs -o build/test-ps2
build/test-ps2
ZYROS_SCENARIO=keyboard bash scripts/build.sh
ISO_OUTPUT=build/zyros-keyboard.iso bash scripts/make-iso.sh
python3 scripts/test_keyboard_guest.py
```

For a manual run with a graphical QEMU window, execute

```bash
qemu-system-x86_64 -machine q35 -smp 1 -m 256M -nic none -no-reboot \
  -cdrom build/zyros-keyboard.iso -boot d -serial stdio -monitor none \
  -device isa-debug-exit,iobase=0x501,iosize=0x04
```

Wait for `Keyboard ready` in the host terminal. Focus the QEMU window
to type `health`, `device` and `shutdown`, pressing Enter after each.
Read the replies in the terminal. The existing early display panel, if
built alongside this change, does not render runtime text. A clean QEMU
debug exit returns 33.

## Contract and fallback

- The keyboard driver is compiled only in this operational scenario.
  The existing serial, scripted and isolated validation paths stay separate.
  Commands use the normal line discipline, console service and init.
- Assumes firmware configured translated scan set 1, US layout. The BSP
  reads status at 0x64 and data at 0x60 only when ready. It issues no
  controller commands and installs no IRQ handler. At most 32 status
  and 32 data reads per dispatcher pass, including initial stale-input
  draining. Auxiliary bytes are consumed and discarded. No mouse or USB
  support. State is fixed size with no heap or new page mappings.
- Shift, Caps Lock, printable US keys, Backspace and Enter are supported.
  Escape cancels the line. A parity error, timeout or unsupported chord
  invalidates the line until Enter or Escape. An all-ones status disarms
  input and cancels any edit. No port writes or automatic source fallback.
  A zero status cannot distinguish idle from an absent controller.
- The guest test checks cancellation of an unsubmitted shutdown, editing,
  exact command order and byte counts, and isolation from a serial reboot.
  It also boots without an i8042, requires service progress, observes
  bounded idle and exits via the monitor. Logs are in build/keyboard.*
  and build/no-keyboard.*. Scripted key presses use QEMU monitor events.
- For recovery use the default serial ISO. To rebuild it, run
  `ZYROS_SCENARIO=serial bash scripts/build.sh` followed by
  `bash scripts/make-iso.sh`. No data conversion is required.
