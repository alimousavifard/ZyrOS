# NVMe data path (STO-13/14/16, ADR-146/147/149)

Bounded controller discovery, admin/I/O queue
bring-up, Identify and single-sector reads, with
GPT/ESP/install-plan discovery over those reads
(STO-14, mirroring AHCI ADR-145), and STO-16
consent-gated install format + store mount mirroring
AHCI ADR-148. Outside the armed write window the
NVMe disk is observed, never written.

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
  interrupts disabled. The controller then stays
  enabled inside a `Session`: single-block Read
  commands (PRP1 only), polled on the completion
  phase bit with classified status
  (`admin-failed`/`io-failed`/`read-failed`), capped
  by a hard discovery read budget
  (`read-budget`); out-of-capacity LBAs refuse
  without a command and the first failure latches, so
  a mid-scan failure discards the accumulated plan
  fail-closed.
- GPT validation (including backup recovery), ESP/FAT
  inspection, bootloader verification and install-plan
  streaming run over those reads through the shared
  sector-read source (ADR-145). Records mirror the
  virtio records with `source=nvme` and `class=nvme`.
  Source priority for the context install plan is
  virtio, then AHCI, then NVMe; records print for
  every present source, but only the highest-priority
  plan is installed.
- STO-16: the session also carries bounded
  single-block Write + Flush behind an armed write
  window enforced at the sink (two journal header
  sectors + 16 store slots during the consent format,
  store slots only once mounted; GPT/ESP/reserved
  never writable, out-of-window refused
  `write-refused` without a command, hard write
  budget, latched classified failures). Flush is
  issued only when Identify reports a volatile write
  cache. The exact consent command on an installed
  NVMe plan runs the STO-07 journal sequence,
  provisions the STO-09 identity and mounts the store
  in the same boot; later boots mount a formatted
  store under STO-08/09 identity rules (mismatch/
  duplicate fail closed) with boot append and
  note/object writes bounded inside the data
  partition. Wrong suffix, blocked, recovered,
  formatted and corrupt states refuse zero-write.
- Boot record: `[INFO] nvme class=ok slot=..
  function=.. bar0=.. model=.. serial=..
  capacity_sectors=.. boot=protective-mbr+gpt
  reads=.. writes=refused|consent-gated|mounted-data`
  (`read_class=` added on a latched failure), or a
  classified failure record. Absence is
  `class=absent`.
- The controller is shut down (CC.EN=0, bounded
  not-ready wait) on close and every open failure
  path; a retained consent/mount session stays
  enabled for the boot. No Format or Dataset
  Management command exists in the driver.

## Limits

- Namespace 1 only, 512-byte sectors only, one I/O
  queue pair, PRP1 single-block transfers only, polling
  only, first controller on bus 0 only.
- BAR0 is reached through proven-present HHDM; there
  is no dedicated UC window yet (same limit as AHCI,
  ADR-144).
- Guest proofs `scripts/test_nvme_readonly.py` (q35
  NVMe ready disk, corrupt twin, byte-identical hash,
  absent twin) and `scripts/test_nvme_format.py`
  (wrong suffix byte-identical, consent format
  window, reboot identity reuse and note persistence)
  are not CI-wired; they ride the pending manual
  workflow package, so STATUS stays candidate.
