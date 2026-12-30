# GPT partition discovery (STO-02)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent storage,
first increment). Read-only discovery only: no partition filesystem is
mounted, no AHCI/NVMe data path exists, there is no installer, and no
physical-hardware compatibility is claimed.

## Why

The named-object store appends records to sectors 0..16 of the
virtio-blk disk. On a GPT-partitioned disk those sectors hold the
protective MBR, GPT header and partition entries, so the first boot
append would destroy the partition table. Discovery therefore runs
during the mount scan, before any store write, and a partitioned disk
is never used as the raw store.

## Contract

- Sectors 0 and 1 come from the existing mount scan; a legacy store
  disk (record magic `ZYROSFS1` in sector 0) and a fresh disk take the
  unchanged store path with no extra reads, so demo request counters
  are unaffected.
- Any other disk with a protective MBR (boot signature plus a 0xEE
  partition entry, hybrid MBRs included) is treated as partitioned:
  - The GPT header is validated: `EFI PART` signature, revision
    1.0, header size 92..=512, header CRC32, header/alternate LBA
    inside the disk, usable range inside capacity.
  - The entry array is bounded (at most 128 entries, entry size
    128..=512, at most 16 KiB) and streamed sector by sector:
    entries CRC32, non-zero unique GUIDs, partition ranges inside
    the usable range and disk capacity, and no overlaps.
  - Valid GPT: one bounded boot record, for example
    `[INFO] GPT partitions=2 p0=esp:2048-18431 p1=data:18432-30719 store=refused`
    (first four partitions, class
    `esp`/`data`/`reserved`/`other`; `reserved` is
    Microsoft Reserved / BIOS boot, recognised since
    STO-06). The first ESP is tracked wherever it sits,
    and every validated entry can stream to a bounded
    accumulator (STO-06 install-plan builder).
  - Invalid GPT behind a protective MBR: fail closed with a classed
    record, for example `[INFO] GPT invalid class=header-crc store=refused`.
- Either way the store mounts as `mount=partitioned`: boot append,
  note/object writes and `format confirm` all refuse classed, no
  identity is minted, and the disk is left byte-identical. The node
  otherwise boots normally (console, services, health/device report
  storage as degraded and not writable).

## Limits

- Discovery covers the virtio-blk store disk only; AHCI/NVMe/xHCI
  remain inventory-only.
- Tables above the bounds (more than 128 entries or a 16 KiB array)
  are classed refusals, not partial reads.
- Only the primary GPT is read; the backup header is not consulted
  for recovery in this increment.
- Partition contents are not interpreted. Mounting an ESP/FAT or
  data filesystem, and separating boot media from writable data,
  are the next increments.

## Reproduce

```bash
rustc --edition=2021 --test -D warnings src/gpt.rs -o build/test-gpt
build/test-gpt
ZYROS_SCENARIO=serial bash scripts/build.sh
bash scripts/make-iso.sh
python3 scripts/test_gpt_discovery.py
```

The guest proof builds GPT disks with Python `struct`/`zlib` only
(valid ESP+data table and a header-CRC-corrupt twin), asserts the
discovery record, `mount=partitioned`, refused note write, health and
device replies, clean shutdown, and an unchanged disk hash. Its CI
wiring rides the pending manual workflow package, like the other
hardware-readiness guest proofs.
