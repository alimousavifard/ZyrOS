# Consent-gated journaled data-partition format (STO-07)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent
storage, seventh increment). The first destructive installer
step, bounded to two header sectors inside the data partition
of a ready STO-05/06 plan. Boot never writes; execution exists
only behind the exact operator consent line.

## Contract

- At boot, a ready plan additionally reads the two journal
  header sectors at the data partition's first two LBAs and
  logs `[INFO] install-state state=none|intent|formatted|
  corrupt generation=N identity=match|mismatch|unknown
  [class=...] store=refused`. Blocked plans are not inspected.
  The general store stays `mount=partitioned` and refused;
  only this format path may write, and only those two sectors.
- The operator command is exactly
  `install INSTALL ZYROS <suffix>` where `<suffix>` is the
  eight lowercase hex digits from the ready plan's
  `confirm=` field (operator code 44, ABI v0.21
  `STORE_INSTALL_FORMAT`). Wrong suffix or blocked plan:
  `install: refused`, zero writes. Already formatted or
  corrupt journal: `install: busy`, zero writes.
- Header sector (512 bytes, slots A/B): magic `ZYROSDAT`,
  version 1, state intent/committed, slot, generation,
  target identity, data first/last LBA, ESP index,
  bootloader size/digest, zero padding, CRC32 over the
  first 508 bytes. Headers are validated against the exact
  ready plan; a foreign identity is `identity-mismatch`.
- Journal sequence, one bounded request at a time through
  the io engine with per-request deadlines: write intent A,
  flush, write committed B, flush, readback-verify A intent
  and B committed, write committed A, flush, readback-verify
  A. Success logs `install-format result=formatted ...
  readback=ok` and init replies `install: formatted`.
  Every write LBA is bounds-checked at the sink against the
  data partition header sectors; GPT, ESP and reserved
  partitions are never written.
- Power-loss classification: no magic in either slot is
  `none` (old contents may be overwritten by consent);
  intent-only is an interrupted format consent may complete
  at the same generation; any committed slot with a matching
  partner is `formatted` and re-format is refused
  (`already-formatted`, idempotent); bad CRC, bad fields,
  identity or generation mismatch is `corrupt` and blocks
  every write. A contained device failure leaves the journal
  intent-classifiable and consent may retry the same
  generation; a readback mismatch blocks for the boot.

## Limits

- Only the two header sectors are written: no filesystem is
  created, the rest of the data partition keeps stale bytes,
  `write-store-identity` and a general mount remain future
  work, and there is no re-format of a formatted journal.
- Identity/consent binding is non-cryptographic (FNV-1a);
  it proves the operator confirmed the observed layout, not
  disk authenticity. Single virtio-blk disk, partition-level
  separation, no AHCI/NVMe data path, no physical-hardware
  claim.

## Proof

`scripts/test_install_format.py` boots the serial guest on the
ready layout: wrong suffix refused byte-identical, exact
consent formats with only the header sectors changed and a
repeat consent busy, reboot recognises `formatted` unchanged,
a crafted intent-only journal completes by consent, and a
corrupt-CRC journal blocks byte-identical. Guest-proof CI
wiring rides the pending manual workflow package; acceptance
after exact-commit CI.
