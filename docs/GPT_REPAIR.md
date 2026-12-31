# Primary GPT repair (STO-17)

Candidate for WBS 02.01 / delivery-plan phase 3
(persistent storage, seventeenth increment). Builds on
STO-10 backup recovery (ADR-143) and the STO-07/15/16
consent format paths: a backup-recovered layout can now
repair its primary GPT, consent-gated, on virtio, AHCI
and NVMe alike.

## Contract

- Repair is possible only when discovery recovered a
  fully validated, cross-checked backup GPT (never the
  `backup-mismatch` class) and the install plan is
  ready, so the identity confirmation suffix exists.
  The only execution surface is the exact operator line
  `repair-gpt REPAIR GPT <8 lowercase hex suffix>`
  (command code 45, ABI v0.22 `STORE_GPT_REPAIR` store
  op, init-only). The repair phrase is distinct from
  the install phrase; neither consent replays as the
  other.
- Wrong suffix or blocked/absent plan: `-EPERM`, zero
  writes (`class=consent`). Primary already valid:
  `-EBUSY` (`class=not-recovered`), zero writes, so a
  repeat repair in the same boot is a classed refusal.
  Missing repair facts or a usable range that would put
  the reconstructed entry array over a claimed
  partition: `-EBUSY` (`class=no-repair-facts`), zero
  writes.
- Sequence, one bounded sector request at a time
  through the io state machine: copy each backup entry
  sector to LBA 2.., flush, write the reconstructed
  primary header at LBA 1 **last**, flush, then read
  back — header byte-exact against the reconstruction
  and entry sectors CRC-streamed against the backup
  entries CRC. The reconstructed header is 92 bytes
  (`my_lba=1`, `alternate_lba=last`, `entries_lba=2`,
  same disk GUID, usable range, entry count/size and
  entries CRC), rest of the sector zeroed, header CRC
  recomputed.
- Writes stay inside LBA `1..2+entry-array-sectors`,
  proven at the io sink and, on AHCI/NVMe, enforced by
  the armed session write window. The protective MBR
  (verified at discovery; a non-protective MBR never
  reaches a recovered plan), ESP, data, reserved and
  the backup GPT are never written.
- Power loss: before the header lands the primary is
  still invalid and the layout stays backup-recoverable
  (a torn repair is just another recovered boot);
  entries are flushed before the header is written, so
  a landed header always points at a complete array.
  Re-running repair is idempotent. A contained device
  failure or readback mismatch wakes init `-EIO`, the
  plan stays recovered, and consent may retry.
- After a successful repair the plan is primary-valid
  in the same boot: format consent is allowed without
  rebooting, and the session write window is re-armed
  to the mounted store slots or emptied. A formatted
  store mounted from the recovered layout keeps serving
  throughout.

## Limits

- Repair requires a ready plan (verified ESP bootloader
  and exactly one eligible data partition); a recovered
  layout that blocks the plan cannot be repaired yet,
  because no identity suffix is issued for it.
- Identity remains non-cryptographic FNV-1a; consent
  binds the operator to the observed layout, not to
  authenticity.
- Guest proof `scripts/test_gpt_repair.py` (wrong suffix
  byte-identical, repair window, same-boot format,
  reboot primary-valid, torn-repair twin, both-corrupt
  refusal) is not CI-wired yet (manual workflow
  package); STATUS stays candidate until exact-commit
  CI. No physical-hardware claim.
