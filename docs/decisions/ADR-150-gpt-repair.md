# ADR-150 — Consent-gated primary-GPT repair from backup

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, seventeenth increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. A ready backup-recovered plan (STO-10: primary
   invalid, backup fully validated and cross-checked,
   never `backup-mismatch`) may repair the primary GPT
   behind the exact operator line
   `repair-gpt REPAIR GPT <suffix>` (command code 45;
   ABI v0.22 appends `STORE_GPT_REPAIR` store op 8,
   init-only, typed SDK wrapper). The repair consent
   phrase is distinct from the install phrase and the
   model checks each against its own phrase, so neither
   consent replays as the other. Wrong suffix or
   blocked plan refuses `-EPERM` zero-write; an already
   valid primary refuses `-EBUSY` `not-recovered`.
2. The validated backup header is staged at discovery
   in the registered install workspace, one slot per
   source (virtio/AHCI/NVMe), bound to the installed
   plan by identity and source flags (4176 -> 4528
   bytes, ELF-verified; dispatcher context unchanged at
   11056 bytes, no large temporary on the bootstrap
   stack). AHCI/NVMe sessions for a ready recovered
   plan are retained even when no store mounted, so
   repair works on all three transports under the
   existing virtio > AHCI > NVMe priority.
3. The io sequence copies backup entry sectors to
   LBA 2.., flushes, writes the reconstructed primary
   header (92 bytes, `my_lba=1`, `alternate_lba=last`,
   `entries_lba=2`, same GUID/usable range/entry facts,
   CRCs recomputed/carried) at LBA 1 last, flushes, and
   reads back header byte-exact plus entries CRC before
   reporting success. Writes are bounds-proven at the
   sink to LBA `1..2+entry-array-sectors` and, on
   sessions, enforced by the armed write window; the
   protective MBR, ESP, data, reserved and backup are
   never written. Reconstruction refuses when the
   usable range starts inside the rebuilt array.
4. Power loss before the header lands stays
   backup-recoverable and repair is idempotent;
   contained failure or readback mismatch wakes `-EIO`
   with the plan still recovered for a consent retry.
   Success clears the recovered flag in the same boot,
   so format consent is allowed without rebooting, and
   the session window re-arms to the mounted store
   slots or empties.

## Consequences

- A recovered disk is no longer stuck read-only for
  installation: repair, then format, in one boot, each
  step separately consent-gated against the same
  identity suffix.
- Repair still requires a ready plan; a recovered
  layout with blockers issues no suffix and cannot be
  repaired until the blockers clear.
- Guest proof `scripts/test_gpt_repair.py` covers wrong
  suffix, the repair window, same-boot format, reboot
  primary-valid, the torn-repair twin and both-corrupt
  refusal; it is not CI-wired yet, so STATUS stays
  candidate. No physical-hardware claim.
