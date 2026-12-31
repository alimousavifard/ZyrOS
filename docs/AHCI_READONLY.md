# AHCI data path (STO-11/12/15, ADR-144/145/148, candidate)

Discovery and reads, plus — only behind the exact
operator consent and a sink-enforced write window —
the journaled install format and mounted store.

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
12. STO-15: when no virtio plan exists the AHCI plan is
    installed and the journal is classified read-only.
    A formatted journal mounts the store (STO-08/09
    identity rules, boot append in the armed slot
    window); a none/intent journal keeps the session
    for the exact consent command, which runs the
    STO-07 journal sequence over WRITE DMA EXT (`0x35`)
    + FLUSH CACHE EXT (`0xea`). Every write is checked
    at the sink against the armed window (headers +
    store slots during format, store slots only once
    mounted); outside it, `write-refused` and no
    command is issued. GPT/ESP/reserved are never in
    the window. Wrong suffix, blocked, recovered,
    formatted and corrupt states refuse zero-write.

Boot record: `[INFO] ahci class=ok slot=.. function=..
port=.. abar=0x.. model=.. capacity_sectors=..
boot=.. reads=.. writes=refused|consent-gated|mounted-data`
(plus `read_class=..`
on a latched read failure), or `[INFO] ahci
class=<class> writes=refused` (`absent`, `bad-bar`,
`mmio-unmapped`, `no-port`, `not-ata`, `busy-timeout`,
`command-timeout`, `task-file-error`, `bad-identify`,
`unsupported-sector-size`, `read-failed`, `dma-claim`).
Discovery records mirror the virtio ones with
`source=ahci`: `[INFO] GPT source=ahci partitions=..
store=refused class=ahci`, `[INFO] ESP source=ahci ..`,
`[INFO] install-plan source=ahci .. ready=1 confirm=..
execution=consent-gated class=ahci store=refused` (or
`ready=0 blockers=.. confirm=none`), then
`[INFO] install-state source=ahci state=..` and, when
formatted, `[INFO] store-identity source=ahci ..`. The
plan is marked `ahci_source` and installed as the
context plan only when no virtio plan exists.

## Limits

- Writes exist only inside the armed data-partition
  window behind exact consent or a formatted mount;
  with a virtio plan present the AHCI disk stays
  discovery-only. NVMe remains read-only.
- First ATA port of the first controller only; no
  port-multiplier, NCQ, ATAPI or hotplug handling.
- ABAR accessed through the HHDM mapping proven present
  in the active root; no dedicated UC MMIO window yet.
- Guest proofs `scripts/test_ahci_readonly.py` (ready
  plan, wrong-suffix refusal, corrupt twin,
  byte-identical hash) and `scripts/test_ahci_format.py`
  (consent format window, same-boot mount, reboot
  identity reuse and note persistence) are not
  CI-wired; STATUS stays candidate until the manual
  workflow package lands.
