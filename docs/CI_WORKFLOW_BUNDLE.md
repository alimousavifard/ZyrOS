# CI workflow bundle (STO-20)

The GitHub App integration cannot modify
`.github/workflows/*` (403, ADR-133), so the wiring for
the storage/hardware guest proofs and the kernel Clippy
ratchet is prepared as an exact patch the repository
owner applies with their own access:

- Patch: `docs/CI_WORKFLOW_BUNDLE.diff`
- Target: `.github/workflows/ci.yml` on current `main`
- Verified locally: `git apply --check` passes and the
  resulting YAML parses (177 steps in `build-and-boot`).

## Apply

```sh
git checkout main && git pull
git apply docs/CI_WORKFLOW_BUNDLE.diff
git add .github/workflows/ci.yml
git commit -s -m "ci: wire storage guest proofs and clippy ratchet (STO-20)"
git push
```

Or paste the same changes through the GitHub web editor.

## What it changes

- Job timeout 30 -> 60 minutes (guest proofs boot QEMU
  sequentially).
- Host packages: `dosfstools`, `gdisk`, `mtools`, `ovmf`
  (UEFI proof firmware + image tools).
- Kernel Clippy warning ratchet step
  (`scripts/check_kernel_clippy.py`, QUAL-01) after the
  Rust toolchain install.
- Guest-proof steps after the memory-capacity proof,
  booting the serial ISO already built by the job:
  PCI inventory, boot panel, UEFI, PS/2 keyboard, and
  every storage proof STO-02..STO-19, VFS-01, USR-02, SHL-01, USR-03, USR-04 and SVC-02 (GPT discovery,
  ESP/FAT, ESP bootloader, install plan, install
  format, data store, store identity, backup GPT, AHCI
  read-only, AHCI format, NVMe read-only, NVMe format,
  GPT repair, store capacity, big object, VFS directories, users/owner/mode,
  interactive shell, process uid, password login,
  service units).

Until this patch is applied by the owner, those proofs
are local-only evidence and their STATUS records remain
candidate. After the first green run on `main`, the
records can be promoted from candidate.
