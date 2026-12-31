# ADR-144 — AHCI read-only data path, first increment

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, eleventh increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. Discover the first AHCI function (class 01:06:01) on
   bus 0, decode BAR5/ABAR bounded, and prove the ABAR
   page present via HHDM in the active root before any
   MMIO access (`mmio-unmapped` otherwise, zero touches).
2. Enable memory space + bus mastering with INTx
   disabled and read back; set GHC.AE; scan PI ports for
   DET=3/IPM=1 and ATA signature 0x101. Other signatures
   and empty controllers classify, never guess.
3. Claim and retain one Buddy DMA frame only when an ATA
   port exists, so diskless boots keep exact accounting.
   Command list/FIS/table/data live in that frame, never
   on the bootstrap stack; the probe is `inline(never)`.
4. IDENTIFY DEVICE then single-sector READ DMA EXT for
   sectors 0/1 through slot 0 with one PRDT entry,
   bounded polling, classified timeouts/task-file
   errors, port stopped before return. No write command
   is constructed anywhere in the driver.
5. Boot record carries model, capacity and sector
   classification (`protective-mbr+gpt` etc.) with
   `writes=refused`.

## Consequences

- AHCI disks become observable end to end (controller,
  port, identify, sector reads) without any write risk;
  mounting/GPT discovery on AHCI is a later increment
  behind the same identity/journal rules as virtio-blk.
- The DMA frame is Buddy-claimed like the virtio queues,
  so no new static workspace is registered; layout is
  fixed inside the frame and documented in
  `docs/AHCI_READONLY.md`.
- ABAR through HHDM is proven-present but not yet a
  dedicated UC window; recorded as a known limit.
