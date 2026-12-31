# ADR-146 — NVMe read-only data path

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, thirteenth increment).
Acceptance requires exact-commit CI; the guest
proof's CI wiring rides the pending manual workflow
package.

## Decision

1. Discover the first NVMe function (class 01/08) on
   bus 0 from PCI config space, decode BAR0 bounded,
   prove the BAR0 page present via HHDM before any
   MMIO access, and enable memory space + bus
   mastering with INTx disabled and read back. This
   mirrors the AHCI contract (ADR-144).
2. Validate CAP before enable (NVM command set,
   4 KiB minimum page, queue depth >= 2 capped at
   16); disable a controller left enabled and await
   not-ready bounded. Claim two Buddy DMA frames
   only when a controller exists (admin SQ/CQ, I/O
   SQ/CQ, one data page), retained, so diskless
   accounting stays exact and no large state sits on
   the bootstrap stack.
3. Bring up the admin queue, enable with
   IOSQES=6/IOCQES=4/MPS=0, await ready bounded
   (CFS classifies fatal), then Identify Controller
   and Namespace 1. Only 512-byte sectors with no
   metadata are supported; other formats classify
   `unsupported-sector-size` instead of guessing.
4. Create one I/O queue pair (Set Features first)
   and read LBAs 0/1 with single-block Read commands
   through PRP1, polled on the completion phase bit
   with classified status. The boot record mirrors
   the AHCI record shape with `writes=refused`.
5. Shut the controller down (CC.EN=0) on every path
   after enable. No Write/Flush/Format command is
   constructed; the disk is never mounted.

## Consequences

- A real NVMe disk becomes observable (model,
  serial, capacity, boot-sector classification) with
  zero write risk, proving the queue/DMA machinery
  the discovery increment will reuse.
- GPT/ESP/install-plan discovery over NVMe reads is
  the next increment, behind the same sector-read
  source as AHCI (ADR-145); mounting or formatting
  stays behind the identity/journal/consent rules.
- Namespace 1, 512-byte sectors, one queue pair,
  PRP1-only, polling-only, first controller, HHDM
  BAR0 without a UC window, and the guest proof not
  CI-wired remain recorded limits.
