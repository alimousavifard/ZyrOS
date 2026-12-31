# ADR-147 — GPT/ESP/install-plan discovery over NVMe

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, fourteenth increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. Reuse the ADR-145 sector-read source: the existing
   GPT validation (including STO-10 backup recovery),
   ESP/FAT inspection, bootloader verification and
   install-plan streaming run unchanged over virtio-blk,
   AHCI or NVMe single-sector reads. The virtio and
   AHCI paths, their records and demo counters are
   byte-identical.
2. NVMe reads run inside an enabled `Session`:
   controller brought up once, Identify at open, then
   bounded single-block Read commands (PRP1, polled).
   Reads are capped (`MAX_DISCOVERY_READS`, mirroring
   AHCI), out-of-capacity LBAs refuse without a
   command, and the first failure latches
   (`read-failed`/`read-budget`/timeout classes) so a
   mid-scan failure discards the accumulated plan
   fail-closed. The controller is shut down (CC.EN=0)
   on close and on every open failure after enable.
3. The NVMe disk is never mounted or written in this
   increment. Boot records mirror the virtio records
   with `source=nvme` and `class=nvme-readonly`; the
   NVMe ok record gains `reads=` (and `read_class=` on
   a latched failure).
4. The discovered plan is marked `nvme_readonly`,
   packing into the padding beside `ahci_readonly`
   (dispatcher context and install workspace sizes
   unchanged, ELF-verified). Source priority for the
   context plan is virtio, then AHCI, then NVMe:
   discovery records print for every present source,
   but only the highest-priority plan is installed, so
   the exact consent command refuses zero-write with
   that source's read-only class instead of executing
   or silently failing consent. With a virtio plan
   present, execution semantics are unchanged and the
   AHCI/NVMe plans are record-only.

## Consequences

- A real NVMe disk becomes fully observable end to end
  (partitions, ESP, verified bootloader, ready/blocked
  install plan) with zero write risk; mounting or
  formatting over NVMe is a later increment behind the
  same identity/journal/consent rules as virtio-blk.
- Discovery code has one implementation for all three
  transports; transport differences stop at the
  sector-read boundary.
- Namespace 1 only, 512-byte sectors only, first
  controller on bus 0, BAR0 through proven-present
  HHDM, and the guest proof not CI-wired remain
  recorded limits (ADR-146).
