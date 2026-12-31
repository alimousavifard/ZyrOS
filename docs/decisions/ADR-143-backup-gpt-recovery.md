# ADR-143 — Recover discovery from the backup GPT, read-only

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, tenth increment). Acceptance requires exact-commit
CI; the guest proof's CI wiring rides the pending manual
workflow package.

## Decision

1. When the primary GPT header or entry array fails
   validation on a protective-MBR disk, validate the
   backup GPT at the last LBA with the same bounded
   parser, mirrored (my/alternate LBA, entry array after
   the usable range ending at the backup header).
2. Cross-check the backup against readable primary
   fields: a signed primary whose alternate LBA or disk
   GUID disagrees refuses as `backup-mismatch`. Both
   copies invalid keeps the primary error class and the
   byte-identical partitioned refusal.
3. A fully valid backup drives ESP inspection, the
   install plan and journal classification as a valid
   primary would, including mounting an existing
   formatted store under the STO-08/09 identity rules.
   The boot record carries
   `gpt=backup-recovered class=<primary class>`.
4. Format execution is refused zero-write on a recovered
   layout (`class=gpt-recovered`) until the primary GPT
   is repaired: consent was given against a layout, and
   a destructive step must not run when only the backup
   copy vouches for it. The recovered flag packs into
   existing `Plan` padding; dispatcher context and the
   bootstrap-stack headroom gate are unchanged (entry
   streaming moved to an `inline(never)` helper).

## Rationale

STO-02..09 made a corrupt primary GPT a dead end even
though GPT keeps a second copy precisely for this case.
Read-only recovery restores discovery and access to an
existing store without trusting the backup enough to
format against it, and without writing repair data whose
correctness the kernel cannot yet prove.

## Limits and follow-ups

- No primary repair/write-back yet; that needs its own
  consent and power-loss design.
- Single virtio-blk disk; no AHCI/NVMe/physical claim.
- Next: AHCI/NVMe data path, then CI wiring of the
  guest proofs.
