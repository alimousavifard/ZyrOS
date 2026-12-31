# ADR-142 — Provision the store identity from the install-plan identity

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, ninth increment). Acceptance requires exact-commit
CI; the guest proof's CI wiring rides the pending manual
workflow package.

## Decision

1. On a ready plan with a formatted, identity-matching
   journal, classify the mounted store's identity against
   the plan identity in the mount scan: provision, reuse,
   mismatch, duplicate or unsupported.
2. The provisioned store identity is the plan identity
   itself, persisted as the record node identity by the
   first boot append (or the first append after a same-boot
   consent format). No new on-disk format and no random
   identity on installed media.
3. Reuse is verbatim and idempotent. Mismatch and duplicate
   identities fail closed read-only; an intact
   unknown-version record keeps the FIX-02 rule. A torn
   provision append (corrupt-only scan) re-provisions the
   same identity, which is safe only because the format
   erased the slots and the journal identity matched.
4. The scan tracks the first nonzero identity and a conflict
   flag in the registered static install workspace; no large
   temporary touches the bootstrap stack and the dispatcher
   context does not grow.

## Rationale

STO-08 left installed media minting a random NV-08 identity
on first boot, unrelated to the consented target. Reusing
the plan identity binds the store to the exact layout,
GUIDs and bootloader the operator approved, with the
smallest possible change: one classification in the existing
scan and one bounded boot record.

## Limits and follow-ups

- FNV-1a identity is not authenticity; a cloned disk carries
  the same identity by construction.
- Pre-STO-08 formatted media with stale slots classify as
  mismatch/duplicate and refuse rather than being adopted;
  rescue/upgrade flows are future work.
- Single virtio-blk disk; no AHCI/NVMe/physical claim.
- Next: upgrade/rollback and rescue on the mounted store,
  then CI wiring of the guest proofs.
