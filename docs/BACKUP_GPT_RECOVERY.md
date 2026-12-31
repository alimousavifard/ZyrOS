# Backup GPT recovery (STO-10)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent
storage, tenth increment). Builds on STO-02..09
(ADR-135..142): a disk whose primary GPT no longer
validates can still be discovered through its backup GPT,
read-only.

## Contract

- Recovery is attempted only when the primary header or
  its entry array fails validation on a protective-MBR
  disk. A valid primary takes no extra reads and behaves
  exactly as before.
- The backup header is read at the last LBA and validated
  by the same bounded parser, mirrored: signature,
  revision, header size and CRC, `my_lba` = last sector,
  `alternate_lba` = 1, usable range, nonzero disk GUID,
  entry count/size/array bounds, with the backup entry
  array required to sit after the last usable LBA and end
  at or before the backup header. Entries stream through
  the same validator (range, overlap, entries CRC) into
  the install-plan builder.
- Cross-check: a signed primary whose readable
  alternate-LBA or disk GUID disagrees with the backup
  refuses as `backup-mismatch` — the two copies describe
  different disks or layouts and recovery will not guess
  which is current. An unsigned primary carries no claim
  and is skipped.
- Boot record: the GPT line gains
  `gpt=backup-recovered class=<primary error class>`.
  ESP inspection, install plan and journal classification
  then proceed from the recovered layout exactly as from
  a valid primary, including mounting an existing
  formatted store when plan identity and journal match
  (STO-08/09 rules unchanged).
- Format execution is refused on a recovered layout
  (`class=gpt-recovered`, `-EBUSY`, zero writes), even
  with exact consent: the primary GPT must be repaired
  first, so a destructive step never runs against a
  layout only the backup copy vouches for.
- Both copies invalid: the existing invalid path with the
  primary error class, partitioned mount, writes refused,
  media byte-identical. Recovery itself never writes;
  repairing the primary from the backup is future work.

## Limits

- Single virtio-blk disk; no AHCI/NVMe data path and no
  physical-hardware claim.
- Identity remains non-cryptographic FNV-1a; recovery
  proves layout consistency, not authenticity.
- Guest proof `scripts/test_backup_gpt.py` is not
  CI-wired yet (manual workflow package); STATUS stays
  candidate until exact-commit CI.
