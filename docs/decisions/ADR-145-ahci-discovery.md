# ADR-145 — GPT/ESP/install-plan discovery over AHCI

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, twelfth increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. Generalize discovery behind a sector-read source:
   the existing GPT validation (including STO-10 backup
   recovery), ESP/FAT inspection, bootloader
   verification and install-plan streaming run unchanged
   over virtio-blk or over AHCI single-sector reads.
   The virtio path, its records and demo counters are
   byte-identical.
2. AHCI reads run inside a started `Session`: port
   programmed once, IDENTIFY at open, then bounded
   READ DMA EXT (one PRDT entry, slot 0, polled).
   Reads are capped (`MAX_DISCOVERY_READS`, above the
   model worst case), out-of-capacity LBAs refuse
   without a command, and the first failure latches
   (`read-failed`/`read-budget`/timeout classes) so a
   mid-scan failure discards the accumulated plan
   fail-closed. The port is stopped on close.
3. The AHCI disk is never mounted or written in this
   increment. Boot records mirror the virtio records
   with `source=ahci` and `class=ahci-readonly`; the
   AHCI ok record gains `reads=` (and `read_class=` on
   a latched failure).
4. The discovered plan is marked `ahci_readonly`
   (`Plan` grows 8 bytes; dispatcher context
   11048 -> 11056, registered). It is installed as the
   context plan only when no virtio plan exists, so the
   exact consent command refuses zero-write with
   `class=ahci-readonly` instead of executing or
   silently failing consent. With a virtio plan
   present, execution semantics are unchanged and the
   AHCI plan is record-only.

## Consequences

- A real SATA disk becomes fully observable end to end
  (partitions, ESP, verified bootloader, ready/blocked
  install plan) with zero write risk; mounting or
  formatting over AHCI is a later increment behind the
  same identity/journal/consent rules as virtio-blk.
- Discovery code has one implementation for both
  transports; transport differences stop at the
  sector-read boundary.
- First ATA port of the first controller only, ABAR
  through proven-present HHDM, and the guest proof not
  CI-wired remain recorded limits (ADR-144).
