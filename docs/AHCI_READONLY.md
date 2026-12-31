# AHCI read-only data path (STO-11/12, ADR-144/145, candidate)

Discovery and reads only. No write command exists in
`src/drivers/ahci.rs`; the AHCI disk is never mounted.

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
7. Slot 0, one PRDT entry: IDENTIFY DEVICE (`0xec`)
   at session open, then bounded single-sector READ
   DMA EXT (`0x25`) reads. Bounded polls on `PxCI`;
   `PxIS.TFES` classifies `task-file-error`; timeouts
   classify, never hang.
8. IDENTIFY parsed bounded: model (words 27..47),
   LBA48 capacity (words 100..104, required), logical
   sector size must be 512 when reported.
9. Sector 0/1 classified `protective-mbr+gpt`,
   `protective-mbr`, `gpt`, `mbr` or `unknown`.
10. STO-12: a protective-MBR disk runs the shared
    GPT (incl. backup recovery), ESP/FAT, bootloader
    and install-plan discovery over AHCI reads through
    the sector-read source abstraction. Reads are
    capped (`MAX_DISCOVERY_READS`); out-of-capacity
    LBAs refuse without a command; the first failure
    latches (`read-failed`, `read-budget`, timeout
    classes) and a mid-scan failure discards the plan
    fail-closed.
11. Port stopped again on session close in all paths.

Boot record: `[INFO] ahci class=ok slot=.. function=..
port=.. abar=0x.. model=.. capacity_sectors=..
boot=.. reads=.. writes=refused` (plus `read_class=..`
on a latched read failure), or `[INFO] ahci
class=<class> writes=refused` (`absent`, `bad-bar`,
`mmio-unmapped`, `no-port`, `not-ata`, `busy-timeout`,
`command-timeout`, `task-file-error`, `bad-identify`,
`unsupported-sector-size`, `read-failed`, `dma-claim`).
Discovery records mirror the virtio ones with
`source=ahci`: `[INFO] GPT source=ahci partitions=..
store=refused class=ahci-readonly`, `[INFO] ESP
source=ahci ..`, `[INFO] install-plan source=ahci ..
ready=1 confirm=.. execution=refused
class=ahci-readonly store=refused` (or `ready=0
blockers=.. confirm=none`). The plan is marked
`ahci_readonly` and installed as the context plan only
when no virtio plan exists, so the exact consent
command refuses zero-write:
`[INFO] install-format result=refused
class=ahci-readonly writes=0`.

## Limits

- Read-only discovery only: the AHCI disk is not
  mounted, no store writes are possible through AHCI,
  and consent format over AHCI refuses
  `class=ahci-readonly`. Mounting/formatting over AHCI
  is a later increment behind the virtio identity,
  journal and consent rules.
- First ATA port of the first controller only; no
  port-multiplier, NCQ, ATAPI or hotplug handling.
- ABAR accessed through the HHDM mapping proven present
  in the active root; no dedicated UC MMIO window yet.
- Guest proof `scripts/test_ahci_readonly.py` (q35
  ich9-ahci + ide-hd GPT+ESP+bootloader disk, ready
  plan, consent refusal, corrupt twin, byte-identical
  hash) is not CI-wired; STATUS stays candidate until
  the manual workflow package lands.
