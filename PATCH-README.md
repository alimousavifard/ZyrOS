# ZyrOS boot diagnostics patch

This patch adds observability to the first QEMU boot test. It does not change
the linker script, kernel memory layout, or Limine request structures.

## Files included

- `boot/limine.conf`: enables Limine serial and verbose diagnostics.
- `src/main.rs`: emits an early marker to QEMU debugcon port `0xE9`, before COM1 setup.
- `scripts/test-qemu.sh`: captures serial, debugcon, QEMU stdout/stderr, and guest diagnostics.
- `.github/workflows/ci.yml`: prints ELF metadata and uploads diagnostic logs even when boot testing fails.

## Apply in the repository root

Extract this ZIP into the root of the current ZyrOS checkout, preserving the paths.
Then run:

```bash
chmod +x scripts/test-qemu.sh
git add boot/limine.conf src/main.rs scripts/test-qemu.sh .github/workflows/ci.yml
git update-index --chmod=+x scripts/test-qemu.sh
git commit -m "Add early boot diagnostics for QEMU"
git push origin main
```

After the workflow finishes, even a failed boot test should produce a
`zyros-boot-diagnostics` artifact. Download it from the Actions run and inspect
the four log files.

This patch is diagnostic-first: it deliberately does not guess at a linker or
entry-point fix before the logs establish where execution stops.
