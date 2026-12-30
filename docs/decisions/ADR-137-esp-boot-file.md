# ADR-137 — Read-only ESP bootloader verification

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, third increment). Acceptance requires exact-commit CI; the
guest proof's CI wiring rides the pending manual workflow package.

## Decision

Inside the STO-02 partitioned mount, after STO-03 ESP/FAT
inspection succeeds, verify the fixed x64 fallback loader
`EFI/BOOT/BOOTX64.EFI` read-only before the store base record:

1. Resolve each 8.3 component case-insensitively through bounded,
   loop-checked directory chains (64 clusters); LFN, deleted,
   volume-label and dot entries are skipped. Type mismatches and
   missing components are classed (`not-dir`, `not-file`,
   `not-found`).
2. Stream the file under a bounded plan (at most 16 MiB, exact
   `ceil(size / cluster_bytes)` chain length, terminal EOC;
   `truncated`/`chain-extra` otherwise), computing an FNV-1a
   64-bit digest over exactly the directory size and capturing the
   first 1024 bytes. Exact length plus terminal EOC excludes
   accepted chain loops without a visited set for large files.
3. Validate the PE/COFF header from the capture: `MZ`, bounded
   `e_lfanew`, `PE\0\0`, machine `0x8664`, bounded section count,
   PE32+ optional header, sane `size_of_image`, subsystem 10 (EFI
   application); failures are classed `bad-pe-*`.
4. Report one bounded `[INFO] ESP boot ...` record. The mount
   stays `partitioned` and writes stay refused valid or invalid;
   the disk is left byte-identical. Legacy and fresh disks are
   untouched.

## Rationale

STO-03 proved the ESP carries a readable FAT32 volume and root
entries; the installer path next needs evidence that the fallback
bootloader itself is present, structurally an x64 EFI application,
and byte-stable across boots, without mounting anything or
executing foreign code. A pure bounded model (`src/fat.rs`, host
tested like `src/gpt.rs`) keeps hostile-media parsing out of the
adapter, and streaming sectors through the existing bounce path
claims no new DMA frames. FNV-1a is deliberately only integrity
evidence: claiming authenticity would require signature
verification this increment does not attempt.

## Limits and follow-ups

- Fixed path only; no mount, no general file API, no LFN decoding,
  no Secure Boot/Authenticode claim, sections counted not mapped.
- Only the first reported ESP; no AHCI/NVMe data path, no
  installer, no physical-hardware claim.
- Next increments: separating boot media from writable data with
  verified target identity before any destructive operation, then
  installer planning on the verified ESP.
