# AHCI read-only data path (STO-11, ADR-144, candidate)

First AHCI increment: discovery and reads only. No write
command exists in `src/drivers/ahci.rs`.

## Sequence

1. Bus-0 PCI scan for the first class `01:06:01`
   function; BAR5 (ABAR) decoded as a memory BAR
   (32- or 64-bit, 4 KiB aligned, non-zero).
2. The ABAR page must be present through the HHDM in the
   active root (`walk_leaf` proof) before any MMIO read;
   otherwise `class=mmio-unmapped` and nothing is touched.
3. PCI command: memory space + bus mastering on, INTx
   disabled (this path polls), read back.
4. `GHC.AE` set if needed; ports from `PI` scanned in
   order, usable only with `PxSSTS` DET=3/IPM=1 and
   `PxSIG=0x101` (ATA). ATAPI/other signatures classify
   `not-ata`; no usable port classifies `no-port`.
5. Only then is one Buddy DMA frame claimed and retained
   (diskless boots keep exact Buddy accounting). Layout:
   command list 1 KiB, received FIS 256 B, command table
   256 B, data sector 512 B.
6. Port stopped (ST/FRE cleared, CR/FR waited bounded),
   `PxCLB/PxFB` programmed, `PxIE=0`, FRE then ST set.
7. Slot 0, one PRDT entry: IDENTIFY DEVICE (`0xec`),
   then READ DMA EXT (`0x25`) sector 0 and sector 1.
   Bounded polls on `PxCI`; `PxIS.TFES` classifies
   `task-file-error`; timeouts classify, never hang.
8. IDENTIFY parsed bounded: model (words 27..47),
   LBA48 capacity (words 100..104, required), logical
   sector size must be 512 when reported.
9. Sector 0/1 classified `protective-mbr+gpt`,
   `protective-mbr`, `gpt`, `mbr` or `unknown`.
10. Port stopped again before returning in all paths.

Boot record: `[INFO] ahci class=ok slot=.. function=..
port=.. abar=0x.. model=.. capacity_sectors=..
boot=.. writes=refused`, or `[INFO] ahci class=<class>
writes=refused` (`absent`, `bad-bar`, `mmio-unmapped`,
`no-port`, `not-ata`, `busy-timeout`, `command-timeout`,
`task-file-error`, `bad-identify`,
`unsupported-sector-size`, `read-failed`, `dma-claim`).

## Limits

- Read-only probe only: the AHCI disk is not mounted,
  GPT discovery still runs on virtio-blk, and no store
  writes are possible through AHCI.
- First ATA port of the first controller only; no
  port-multiplier, NCQ, ATAPI or hotplug handling.
- ABAR accessed through the HHDM mapping proven present
  in the active root; no dedicated UC MMIO window yet.
- Guest proof `scripts/test_ahci_readonly.py` (q35
  ich9-ahci + ide-hd GPT disk, byte-identical hash) is
  not CI-wired; STATUS stays candidate until the manual
  workflow package lands.
