# NVMe read-only data path (STO-13, ADR-146)

First NVMe increment: bounded controller discovery,
admin/I/O queue bring-up, Identify and single-sector
reads. The NVMe disk is observed, never mounted or
written.

## Behavior

- The first NVMe function (PCI class 01/08) on bus 0
  is discovered from config space; BAR0 is decoded
  bounded (memory BAR, optional 64-bit half, 4 KiB
  aligned) and the BAR0 page is proven present via
  HHDM before any MMIO access (`mmio-unmapped`
  otherwise, no access). Memory space and bus
  mastering are enabled with INTx disabled and read
  back; this path polls.
- CAP is validated before enable: NVM command set,
  4 KiB minimum page size, queue depth at least 2
  (capped at 16); anything else is `unsupported`.
  A controller left enabled is disabled first and
  not-ready is awaited with a bounded spin
  (`controller-timeout`).
- Two Buddy DMA frames are claimed and retained only
  when a controller exists, so diskless boots keep
  exact accounting. Layout: admin SQ/CQ, I/O SQ/CQ
  (1 KiB each) and one 4 KiB data page. No large
  state sits on the bootstrap stack.
- Admin queue (AQA/ASQ/ACQ) is programmed, then
  CC enables with IOSQES=6/IOCQES=4/MPS=0; ready is
  awaited bounded and CSTS.CFS classifies
  `controller-fatal`. Identify Controller and
  Identify Namespace 1 run over the admin queue;
  model/serial are sanitized, NSZE must be nonzero
  and the active LBA format must be 512-byte sectors
  with no metadata (`unsupported-sector-size`
  otherwise).
- Set Features requests one I/O CQ + one I/O SQ;
  both are created physically contiguous with
  interrupts disabled. LBAs 0 and 1 are read with
  single-block Read commands (PRP1 only), polled on
  the completion phase bit with classified status
  (`admin-failed`/`io-failed`/`read-failed`).
- Boot record: `[INFO] nvme class=ok slot=..
  function=.. bar0=.. model=.. serial=..
  capacity_sectors=.. boot=protective-mbr+gpt
  writes=refused`, or a classified failure record.
  Absence is `class=absent`.
- The controller is shut down (CC.EN=0, bounded
  not-ready wait) on every path after enable. No
  Write, Flush, Format or Dataset Management command
  exists in the driver.

## Limits

- Namespace 1 only, 512-byte sectors only, one I/O
  queue pair, PRP1 single-block reads only, polling
  only, first controller on bus 0 only.
- BAR0 is reached through proven-present HHDM; there
  is no dedicated UC window yet (same limit as AHCI,
  ADR-144).
- GPT/ESP/install-plan discovery does not run over
  NVMe yet; that is the next increment behind the
  same sector-read source as AHCI (ADR-145).
- Guest proof `scripts/test_nvme_readonly.py` (q35
  NVMe GPT disk, byte-identical hash, absent twin)
  is not CI-wired; it rides the pending manual
  workflow package, so STATUS stays candidate.
