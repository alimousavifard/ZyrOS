# ESP bootloader verification (STO-04)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent storage,
third increment). Verification only: the ESP is not mounted, there is
no general file API, no AHCI/NVMe data path, no installer, and no
physical-hardware compatibility is claimed. The FNV-1a digest is
integrity evidence for the boot record, **not** cryptographic
authenticity and not Secure Boot signature verification.

## Contract

After STO-03 validates the ESP FAT32 volume and lists its root, the
mount scan additionally resolves the fixed x64 fallback path
`EFI/BOOT/BOOTX64.EFI`, still read-only inside the
`mount=partitioned` refusal:

- Each path component is looked up by raw 8.3 name with
  case-insensitive ASCII compare, walking that directory's FAT
  chain bounded at 64 clusters with loop detection. LFN, deleted,
  volume-label and dot entries are skipped, never decoded.
  `EFI`/`BOOT` must be directories (`not-dir`), the final entry
  must be a file (`not-file`), and a missing component is
  `not-found`.
- The file is streamed sector by sector under a bounded plan:
  size at most 16 MiB (`too-large`), first cluster in range, and
  the chain must cover exactly `ceil(size / cluster_bytes)`
  clusters ending in EOC. A shorter chain is `truncated`, a longer
  one is `chain-extra`; free, bad and out-of-range chain values are
  classed stops. Exact length plus terminal EOC also excludes
  accepted loops: a revisited cluster repeats its successor
  forever and can never reach the required EOC.
- While streaming, an FNV-1a 64-bit digest is computed over exactly
  the directory size in bytes and the first 1024 bytes are captured
  for PE/COFF validation: `MZ` magic, `e_lfanew` bounds inside the
  capture and the file, `PE\0\0` signature, machine `0x8664`
  (x86-64), 1..=96 sections, PE32+ optional-header magic `0x20B`
  with the standard span, page-aligned `size_of_image` up to
  1 GiB, and subsystem 10 (EFI application). Each failure is a
  classed `bad-pe-*` record.
- Valid loader: one bounded boot record, for example
  `[INFO] ESP boot EFI/BOOT/BOOTX64.EFI size=1500 fnv1a64=0x... pe=ok machine=x86_64 subsystem=efi-app sections=2 store=refused`.
- Missing or invalid loader: a classed record, for example
  `[INFO] ESP boot invalid class=not-found store=refused`.
- Either way nothing is written: the partitioned mount from STO-02
  still refuses appends, format and identity minting, and the disk
  is left byte-identical. Legacy store and fresh disks take the
  unchanged path with no extra reads.

## Limits

- Fixed path only: no arbitrary path resolution, no LFN decoding,
  no file read API or mount, and only the first reported ESP.
- Digest is FNV-1a, not a signature: no Secure Boot, certificate or
  Authenticode claim. `size_of_image` is sanity-checked, sections
  are counted, not mapped or executed.
- FAT12/FAT16 volumes and exFAT remain classed refusals from
  STO-03; inspection covers the virtio-blk store disk only.

## Reproduce

```bash
rustc --edition=2021 --test -D warnings src/fat.rs -o build/test-fat
build/test-fat
ZYROS_SCENARIO=serial bash scripts/build.sh
bash scripts/make-iso.sh
python3 scripts/test_esp_boot_file.py
```

The guest proof builds a GPT disk whose ESP carries
`EFI/BOOT/BOOTX64.EFI` as a synthetic PE32+ EFI application
spanning three clusters (Python `struct` only, digest computed in
Python), plus missing-file and corrupted-MZ twins. It asserts the
boot records, `mount=partitioned`, refused note write, health and
device replies, clean shutdown, and an unchanged disk hash. Its CI
wiring rides the pending manual workflow package, like the other
hardware-readiness guest proofs.
