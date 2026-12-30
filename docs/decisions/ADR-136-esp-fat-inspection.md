# ADR-136 — Read-only ESP/FAT inspection on the discovered GPT

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, second increment). Acceptance requires exact-commit CI; the
guest proof's CI wiring rides the pending manual workflow package.

## Decision

Inside the STO-02 partitioned mount, when a valid GPT reports an EFI
System Partition, inspect that ESP read-only before the store base
record:

1. Validate the FAT32 BPB against the GPT partition size (sector and
   cluster geometry, reserved/FAT counts, total sectors, media,
   32-bit FAT size, extended flags, root cluster, FSInfo/backup
   references) and derive FAT/data regions with checked arithmetic.
2. Walk the root directory cluster chain through the active FAT,
   bounded at 64 clusters with loop detection and classed chain
   stops, scanning entries sector by sector. Report counts and the
   first four sanitised 8.3 entries in one bounded `[INFO] ESP ...`
   record; LFN entries are counted, never decoded.
3. Any FAT failure is a classed record. The mount stays
   `partitioned` and writes stay refused valid or invalid; the disk
   is left byte-identical. Legacy and fresh disks are untouched.

## Rationale

Discovery (ADR-135) proved where partitions are; the installer path
next needs to know whether the ESP actually carries a readable FAT
volume and what boot entries exist, without yet mounting anything or
reading file contents. A pure bounded model (`src/fat.rs`, host
tested like `src/gpt.rs`) keeps hostile-media parsing out of the
adapter, and streaming sectors through the existing bounce path
claims no new DMA frames. Refusing writes throughout keeps the
STO-02 safety property intact while evidence accumulates.

## Limits and follow-ups

- Inspection only: no mount, no file read API, no subdirectory
  descent, no LFN decoding, FAT12/16 and exFAT refused classed.
- Only the first reported ESP; no AHCI/NVMe data path, no installer,
  no physical-hardware claim.
- Next increments: read-only file access to named ESP paths (boot
  loader verification), then separating boot media from writable
  data with verified target identity before any destructive
  operation.
