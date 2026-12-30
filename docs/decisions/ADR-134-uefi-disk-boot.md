# ADR-134 — Boot a GPT disk image through x64 UEFI

Candidate for ZYR.02.01 and ZYR.03.02. The separate quality work in PR #78
uses ADR-133. Acceptance requires the exact revision's CI and firmware logs.

## Why this changes kernel behavior

A disk-only q35 boot under OVMF reached Limine and the kernel, then exposed
three differences from the existing BIOS test profile.

1. A direct Limine RSDP byte pointer can point four bytes past a 16-byte
   boundary. Legacy scanning granularity does not apply to this pointer.
   Preserve the aligned response structure, checked HHDM subtraction, ACPI
   region checks before each byte slice, length, signature and checksums.
2. The fragmented 512 MiB map needed 139 zone plans. Raise the static
   limit from 128 to 256 and derive claim words as before. On x86-64 this
   adds 4,096 plan bytes and 16 bitmap bytes before section alignment.
   Descriptor workspaces and rejection on exhaustion remain bounded.
3. Firmware left a masked periodic LAPIC timer running. After permanent
   APIC mapping, on the single BSP with IF clear, recognize only the
   measured register set in firmware_timer.rs. Refuse pending or in-service
   interrupts, an unknown delivery state or drift. Stop the initial count,
   verify zero initial/current counts and the mask, select masked one-shot,
   re-read the timer, ISR and delivery state and run the original strict
   calibration. Keep the idle BIOS path unchanged. On failure retain the
   mapping and halt. Never acknowledge or unmask a vector in this helper.

## Build, verify and recover

On the normal Linux development host add gdisk, dosfstools, mtools, ovmf
and qemu-system-x86. Use the non-Secure-Boot OVMF 4M pair. Override
OVMF_CODE and OVMF_VARS together if the distribution uses other paths.

```bash
bash scripts/check-uefi.sh
```

The gate tests every timer readback failure, unexpected register inputs,
output conflicts and media readback. It builds the normal serial kernel,
checks ELF permissions and boots without ISO, NIC or virtio data disk.
Expect a live health reply, an absent data disk and a clean debug exit
at 256 and 512 MiB. Inspect build/uefi-256M.log and build/uefi-512M.log.
The test uses fresh firmware variables and a disposable disk overlay.

For a persistent **image file** use the following commands from the root.

```bash
python3 scripts/make_uefi_image.py --output build/zyros-uefi.img
python3 scripts/test_uefi_guest.py build/zyros-uefi.img
```

The builder requires a fresh filename on a filesystem supporting hard
links. Allow about 200 MiB temporary space plus build outputs. It checks
the 98 MiB GPT image, a 96 MiB FAT32 ESP and the three boot payloads
before publication. Use a new filename on subsequent builds. Discard
the candidate and rebuild the previous revision's ISO for rollback.

This is unsigned experimental boot media. There is no installation,
partition editor, general SATA data driver or physical PC validation.
The guest uses COM1 and QEMU debug exit. Keep the ISO regression suite
and require separate review for other firmware timer configurations.
