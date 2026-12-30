# ESP/FAT read-only inspection (STO-03)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent storage,
second increment). Inspection only: the ESP is not mounted, no file
contents are read, there is no AHCI/NVMe data path, no installer, and
no physical-hardware compatibility is claimed.

## Contract

When STO-02 discovery finds a valid GPT whose reported partitions
include an EFI System Partition, the mount scan additionally inspects
that ESP read-only, still inside the `mount=partitioned` refusal:

- The FAT32 boot sector (BPB) is validated against the GPT partition
  size: jump opcode, `0x55AA` signature, 512-byte sectors (the device
  sector), power-of-two cluster size up to 64 sectors, reserved
  sectors, 1..=4 FATs, zero root-entry count, total sectors within
  the partition, media descriptor, 32-bit FAT size, extended flags
  (mirroring or a named active FAT), filesystem version 0, root
  cluster in range, and FSInfo/backup sector references inside the
  reserved region. FAT/data region offsets and the cluster count are
  derived with checked arithmetic, and the FAT must be able to
  address every cluster.
- The root directory is listed by walking its FAT cluster chain,
  bounded at 64 clusters with loop detection; free, bad and
  out-of-range chain values are classed stops. Entries are scanned
  sector by sector: volume labels are skipped, LFN entries are
  counted but never decoded, deleted entries are skipped, and the
  first four file/directory entries are reported with sanitised 8.3
  names. An entry whose first cluster is out of range rejects the
  inspection classed.
- Valid ESP: one bounded boot record, for example
  `[INFO] ESP p0 fat32 cluster_sectors=1 root_entries=3 dirs=1 lfn=1 EFI:dir:0 BOOTX64.EFI:file:1234 README.TXT:file:42 store=refused`.
- Invalid FAT: a classed record, for example
  `[INFO] ESP p0 invalid class=sector-size store=refused`.
- Either way nothing is written: the partitioned mount from STO-02
  still refuses appends, format and identity minting, and the disk
  is left byte-identical. Legacy store and fresh disks take the
  unchanged path with no extra reads.

## Limits

- Only the first reported ESP partition is inspected; an ESP beyond
  the four reported GPT entries is not reached in this increment.
- FAT12/FAT16 volumes, exFAT and other filesystems are classed
  refusals, not partial reads. The Microsoft minimum cluster count
  for FAT32 is deliberately not enforced, so small ESP images from
  common formatters still inspect.
- Root listing only: subdirectories are reported, not descended;
  file contents are not read and there is no file API.
- Inspection covers the virtio-blk store disk only.

## Reproduce

```bash
rustc --edition=2021 --test -D warnings src/fat.rs -o build/test-fat
build/test-fat
ZYROS_SCENARIO=serial bash scripts/build.sh
bash scripts/make-iso.sh
python3 scripts/test_esp_fat.py
```

The guest proof builds a GPT disk whose ESP carries a minimal FAT32
image (Python `struct` only) plus a corrupted-BPB twin, asserts the
ESP record, `mount=partitioned`, refused note write, health and
device replies, clean shutdown, and an unchanged disk hash. Its CI
wiring rides the pending manual workflow package, like the other
hardware-readiness guest proofs.
