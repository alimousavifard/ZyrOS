# ADR-148 — AHCI consent-gated install format and store mount

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, fifteenth increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. The AHCI session gains bounded single-sector WRITE
   DMA EXT (0x35) and FLUSH CACHE EXT (0xea), polled
   like reads, behind an explicitly armed write window
   enforced at the sink: a write whose LBA lies outside
   the window (or beyond capacity) is refused
   `write-refused` without issuing a command, and a
   hard write budget (`MAX_SESSION_WRITES`) fails
   closed. Device errors latch classified
   (`write-failed`/`flush-failed`/timeouts).
2. The window is armed only from a ready install plan:
   the two journal header sectors plus the 16 store
   slots inside the data partition during the consent
   format, narrowed to the store slots alone once the
   store mounts. GPT, ESP and reserved partitions are
   outside every armed window and can never be written
   through this path.
3. The exact consent command on an AHCI plan (installed
   only when no virtio plan exists; priority virtio,
   AHCI, NVMe unchanged) runs the identical STO-07
   journal sequence as virtio — intent, flush, slot
   erase, committed B, readbacks, committed A — through
   the io state machine, provisions the STO-09 store
   identity, and mounts the store in the same boot.
   Wrong suffix, blocked plan, recovered GPT, already
   formatted and corrupt journal all refuse zero-write
   with their existing classes. NVMe stays read-only
   (`class=nvme-readonly`).
4. On later boots a formatted AHCI journal mounts the
   store under the STO-08/09 identity rules (provision
   or reuse; mismatch/duplicate/unsupported fail closed
   read-only), the boot append increments `boot_count`
   inside the armed slot window, and note/object
   appends, format-erase and the stop flush run over
   the retained session. The session and pending io
   operation live in the registered install workspace
   (3976 -> 4088 bytes, ELF-verified); the dispatcher
   context is unchanged at 11056 bytes and no large
   temporary touches the bootstrap stack.
5. AHCI io executes synchronously at poll time (the
   driver polls the port anyway), so io deadlines, wake
   accounting and demo counters are unchanged. Boot
   records gain `source=ahci` install-state and
   store-identity lines; the AHCI ok record ends
   `writes=refused|consent-gated|mounted-data`.

## Consequences

- A real SATA disk becomes installable end to end with
  the same consent, journal, identity and bounds rules
  as virtio-blk; the write sink is the single
  enforcement point for the partition bound.
- With a virtio plan present the AHCI disk stays
  discovery-only and its session closes at boot,
  exactly as in ADR-145.
- First controller/port on bus 0, 512-byte sectors,
  LBA48 only, ABAR through proven-present HHDM, and
  the guest proof not CI-wired remain recorded limits.
  NVMe writes are a later increment behind the same
  rules.
