# Early display diagnostics

Candidate for ZYR.02.01. While Limine's mappings are still live, the BSP
draws one centered 480 × 144 panel after memory-map copy and ACPI discovery.
"MEMORY MAP OK" refers to validated descriptors. "ACPI OK" means an ACPI
snapshot is available. Neither reports runtime readiness. The pixels can
remain visible after boot, including after a later failure.

The adapter uses the [Limine framebuffer ABI](https://github.com/limine-bootloader/limine-protocol/blob/c6501141efcf8793c3db404373a3dbea4388b879/PROTOCOL.md#framebuffer-feature).
Only the first display is considered. Each metadata read must fit in one
bootloader-reclaimable region in the four-level higher-half direct map.
The entire pitched surface must fit in a framebuffer region. The supported
modes are aligned 32-bit RGB with eight-bit channels in either byte order
and a spare high byte, at most 8192 × 8192 with pitch up to 65536 bytes.
Unknown revisions, rotated panels, missing displays and failed checks
skip rendering. No PCI probe, mode set or fallback writes are attempted.

No heap, retained frames or additional page tables are needed. At most
five bounded walks of the validated map precede rendering. Pixel stores
are volatile, clipped to the panel and fenced before leaving the handoff.
The request pointer is cleared and checked with the other responses.
The kernel does not retain a display pointer or change its runtime HHDM.
Revert the change and rebuild the previous ISO to remove this feature.

## Reproduce

On Linux with the normal Rust and QEMU build dependencies, run

```bash
mkdir -p build
rustc --edition=2021 --test -D warnings src/boot/limine/panel.rs -o build/test-panel
build/test-panel
ZYROS_SCENARIO=serial bash scripts/build.sh
bash scripts/make-iso.sh
python3 scripts/test_boot_panel.py
```

The host tests cover geometry, overflow, rejected spans, pitch padding,
channel order and the ACPI-unavailable indicator. The guest test uses
q35 and the normal serial ISO with no data disk or NIC. Standard VGA
requires a DRAWN marker and six pixel samples from a QEMU screendump.
With VGA absent the guest must report SKIPPED. Both must answer health
and terminate cleanly. Inspect build/boot-panel.ppm and the panel-std
and panel-none debug and serial files in build. This is an early status
display only. Local input, a runtime console and physical display
validation remain separate work.
