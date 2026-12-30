# Named-object store on the formatted data partition (STO-08)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent
storage, eighth increment). Builds on STO-07 (ADR-140): the
formatted data partition now mounts the existing append-slot
named-object store instead of staying refused.

## Contract

- Mount condition, all required: ready install plan,
  journal state `formatted`, identity match. The store
  region is `data.first_lba + 2 ..= data.last_lba`; slot 0
  is the first sector after the two journal headers and
  the 16 legacy slots must fit inside the partition.
- The static install workspace carries the region bounds
  (`store_base_lba`/`store_end_lba`); every write
  sink (boot append, note, fs put/delete, store format
  erase) translates through the checked `slot_lba`, so
  writes stay inside the store region. GPT, ESP, reserved
  partitions and the journal headers are never written by
  the store. Legacy/fresh disks keep region `0..16`.
- Recovery is the legacy slot scan at the offset: highest
  valid sequence wins, torn/corrupt slots are counted and
  ignored, unsupported versions stay read-only, and the
  boot append increments `boot_count` across reboots.
- Unformatted, intent, corrupt or identity-mismatch
  journals keep `mount=partitioned` and every store write
  refused, exactly as STO-02..07.
- The install format sequence now erases the 16 store
  slots after the intent header is durable and before any
  committed header, so stale records from previous contents
  can never resurrect at mount; power loss during the
  erase stays intent-classifiable and consent retries.
  On completion the store mounts in the same boot (fresh,
  node identity = plan identity); the next boot appends
  the boot record at the offset as usual.
- Boot logs `install-state ... store=mounted-data` for a
  formatted journal, `store=refused` otherwise; the store
  base record shows the real mount class
  (fresh/healthy/degraded/corrupt/...).

## Proof

`scripts/test_data_store.py`: consent-format a ready disk,
write note + fs object in the same boot, reboot and read
both back with an incremented boot count, verify GPT/ESP/
header bytes unchanged and only store-region sectors
changed; an unformatted twin refuses note/fs writes
byte-identically. Not CI-wired yet (manual workflow
package); STATUS stays candidate until exact-commit CI.

## Limits

Single virtio-blk disk, partition-level separation, 16
append slots (404-byte packed object region), non-
cryptographic identity, no AHCI/NVMe or physical claim.
Media formatted by STO-07 before the slot erase existed
may carry stale slot bytes; such a journal still mounts
by scan, so pre-STO-08 formatted media should be treated
as untrusted contents.
