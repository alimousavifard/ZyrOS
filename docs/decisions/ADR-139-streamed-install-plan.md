# ADR-139 — Streamed install-plan inputs and reserved partitions

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, sixth increment). Acceptance requires exact-commit
CI; the guest proof's CI wiring rides the pending manual
workflow package.

## Decision

Remove the STO-05 four-partition ceiling without storing
partition records or weakening any blocker:

1. The GPT entry validator hands every validated used entry
   to an observer in entry order while sectors stream
   (`feed_observed`); a later entries-CRC failure still
   invalidates the whole table and the accumulated plan is
   discarded.
2. `install::PlanBuilder` accumulates bounded state only:
   class counts, first ESP, first eligible data candidate,
   a fixed 128-entry range array for overlap checks, and
   the running identity digest. `partition-list-truncated`
   now means only an incomplete scan (streamed count
   differs from the GPT used count, or beyond the bound).
3. Identity canonical form becomes v2: the partition count
   moves after the tuples so the digest can stream before
   the used count is known. Identity values differ from
   STO-05 for the same layout; the Python proof mirrors v2.
4. Microsoft Reserved and BIOS boot GUIDs classify as
   `reserved`: counted in identity, never blockers, never
   format candidates. Unknown types still block. This
   makes realistic >4-partition layouts able to be ready.
5. The first ESP is tracked wherever it sits in the entry
   array, so STO-03/04 inspection no longer depends on the
   bounded four-partition boot report.
6. Still dry-run only: no format/write/execution, no
   consent command, writes refused, media byte-identical.

## Rationale

Real disks routinely carry MSR/BIOS-boot partitions beside
ESP and data; blocking every >4 layout made the plan
useless on exactly the disks an installer would meet.
Streaming keeps the no-allocation, bounded-state discipline
of STO-02 while proving exact counts over the whole table.

## Limits and follow-ups

- Unknown partition types still block; recognising more
  classes is a deliberate future decision, not a default.
- Boot GPT record still reports the first four partitions.
- Next: consent-gated format of the data partition on
  disposable media with power-loss/readback proof.
