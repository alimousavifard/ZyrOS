# ADR-141 — Mount the named-object store on the formatted data partition

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, eighth increment). Acceptance requires exact-commit
CI; the guest proof's CI wiring rides the pending manual
workflow package.

## Decision

1. When the install plan is ready and the STO-07 journal is
   `formatted` with matching identity, mount the existing
   append-slot store at `data.first_lba + 2`, bounded by
   the partition end. All other journal states keep the
   partitioned refusal.
2. `StoreState` owns the region (`base_lba`, `end_lba`);
   every write sink translates slot -> LBA through the
   checked `slot_lba`. No sink writes a raw slot number.
3. Recovery, boot append, note and named objects reuse the
   legacy record format and scan unchanged at the offset.
4. The consent format erases the 16 store slots between
   the durable intent and the first committed header, so
   stale records cannot resurrect; interruption remains
   intent-classifiable. Completion mounts the fresh store
   in the same boot.
5. Large state stays off the bootstrap stack: the mount
   scan reuses the static install-workspace sector; the
   dispatcher context grows 11048 -> 11064 bytes (region
   bounds) and is registered.

## Rationale

STO-07 proved consent, journaling and power-loss classes
without a filesystem. The smallest useful mount is the
store the kernel already trusts, relocated by a checked
offset, rather than a new on-disk format.

## Limits and follow-ups

- 16 slots / 404-byte object region; no directories,
  multi-sector files, upgrade/rollback or rescue yet.
- Pre-STO-08 formatted media may contain stale slot bytes
  (no erase in that sequence); treat as untrusted.
- Single virtio-blk disk; no AHCI/NVMe/physical claim.
- Next: upgrade/rollback and rescue flows on the mounted
  store, then CI wiring of the guest proofs.
