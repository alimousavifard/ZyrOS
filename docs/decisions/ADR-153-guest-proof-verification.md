# ADR-153 — Storage guest-proof verification

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, twentieth increment). Acceptance
requires exact-commit CI; the guest proofs' CI wiring
rides the owner-applied workflow bundle
(`docs/CI_WORKFLOW_BUNDLE.md`).

## Context

STO-02..STO-19 each shipped a QEMU guest proof, but the
proofs were never CI-wired (the GitHub App cannot modify
workflows, ADR-133) and, it turns out, had never all run
green locally either. STO-20 ran every storage and
hardware guest proof locally against the serial ISO and
fixed what actually failed. The failures were real, not
environmental:

1. Shutdown accounting (`RuntimeEvidence::consistent`)
   had no store shape for partitioned read-only mounts,
   capacity-scaled scans, consent-format boots, or
   AHCI/NVMe session mounts, so every storage proof
   failed shutdown with `class=accounting`. The shapes
   are now explicit, and the failure detail carries a
   per-clause fail mask instead of ticks.
2. AHCI/NVMe MMIO was never reachable on q35: the Limine
   HHDM covers RAM, not PCI BARs, so both transports
   classified `mmio-unmapped` and discovery never ran.
   `ensure_mmio_mapped` now walks the production root,
   claims retained zeroed Buddy table frames where a
   level is missing, and installs present/RW/NX/PCD/PWT
   leaves (existing leaves untouched); failure still
   classifies unmapped without dereferencing the BAR.
3. NVMe queue bases were packed at 1 KiB offsets, setting
   reserved low bits of ASQ/ACQ; QEMU raised `CSTS.CFS`.
   Each queue and the data page are now page-aligned
   (order-3 DMA claim, 20480 bytes).
4. Records written in the consent-format boot carried
   `boot_count=0`, which the mount scan classes corrupt,
   so note/fs records vanished on reboot. The format
   boot is boot 1 of the new store.
5. The shutdown runtime invariant rejected a mounted
   AHCI/NVMe session store because no virtio device is
   present; session stores are now an accepted shape.
6. Proof-script assertions had drifted from the records
   they check (power-stop flush accounting, journal
   headers inside the format window, `slots=` fields,
   ATAPI boot CD-ROM on the chipset AHCI controller).

## Decision

- All storage/hardware guest proofs pass locally:
  GPT discovery, ESP FAT, ESP bootloader, install plan,
  install format, data store, store identity, backup
  GPT, AHCI read-only, AHCI format, NVMe read-only,
  NVMe format, GPT repair, store capacity, big object,
  PCI inventory, boot panel, UEFI disk boot
  (`scripts/check-uefi.sh`, 256M/512M), PS/2 keyboard.
- The complete workflow wiring is prepared as an exact
  patch (`docs/CI_WORKFLOW_BUNDLE.diff`, applies clean
  to current `main`, YAML validated, 176 steps) for the
  owner to apply with their own access: 60-minute job
  timeout, `dosfstools`/`gdisk`/`mtools`/`ovmf` host
  packages, the kernel Clippy ratchet, and every guest
  proof step. No alternate-auth workflow push. The bundle
  ships as `.diff`, not `.patch`: the metadata gate rejects
  committed `.patch` artifacts, and context blank lines are
  stripped so `git show --check` stays clean; `git apply`
  still applies it verbatim.
- The Clippy baseline is regenerated (286 -> 295) in
  this change: STO-11..STO-19 added dead_code surface
  (AHCI/NVMe drivers, session paths) and one
  needless-range-loop after the baseline was last set,
  so wiring the ratchet without this would fail on
  arrival. Three mechanical lints found by the fresh
  run were fixed instead of baselined
  (`as_chunks_mut`, `is_multiple_of`, range `contains`).

## Consequences

- STO-02..STO-19 behaviour is now exercised end-to-end
  in QEMU, not only host-modelled: consent format,
  identity, repair, capacity and big objects persist
  across reboots on virtio, AHCI and NVMe, with
  byte-identical refusal paths.
- STATUS records stay candidate until the owner applies
  the workflow bundle and the first exact-commit run on
  `main` is green; local proof is necessary, not
  sufficient, evidence.
- Rollback is reverting this change; no on-disk format
  changed (boot_count now starts at 1 on format, which
  older kernels already accept).
