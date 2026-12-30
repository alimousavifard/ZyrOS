# ADR-135 — Read-only GPT partition discovery before store mount

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, first increment). Acceptance requires exact-commit CI; the
guest proof's CI wiring rides the pending manual workflow package.

## Decision

Before the named-object store may append to the virtio-blk disk, the
mount scan classifies the disk:

1. Sector 0 carries the store record magic, or no protective MBR:
   the existing store path is unchanged, with no extra reads.
2. A protective MBR is present: validate the primary GPT read-only
   (header signature/revision/size/CRC, LBA and usable-range bounds,
   bounded entry array streamed sector by sector, entries CRC,
   per-entry range and overlap checks). Report a bounded
   `[INFO] GPT ...` record.
3. Valid or invalid, a protective-MBR disk mounts as
   `mount=partitioned`: no append, no format, no identity minting,
   disk left byte-identical.

## Rationale

The store's append slots are sectors 0..16, exactly where GPT
structures live. Writing first and discovering later would corrupt
partitioned media, including the UEFI disk image from ADR-134 if it
were ever attached as the store disk. Fail-closed on malformed GPT
behind a protective MBR keeps a damaged table from being silently
repurposed as a raw store; the operator format path deliberately
does not apply to partitioned disks in this increment.

Bounds (128 entries, 16 KiB array, four reported partitions) keep
boot reads and stack use fixed; the entry array is streamed through
the existing single-sector bounce path, so no new DMA frames are
claimed.

## Limits and follow-ups

- No partition filesystem mount, no backup-GPT recovery, no
  AHCI/NVMe data path, no installer, no physical-hardware claim.
- Next increments: read-only ESP/FAT inspection, then separating
  boot media from writable data with verified target identity
  before any destructive operation.
