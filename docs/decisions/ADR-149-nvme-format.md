# ADR-149 — NVMe consent-gated install format and store mount

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, sixteenth increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. The NVMe session gains bounded single-block Write
   (opcode 0x01, NLB=0, no FUA) and Flush (opcode
   0x00), polled like reads, behind an explicitly
   armed write window enforced at the sink: a write
   whose LBA lies outside the window (or beyond
   capacity) is refused `write-refused` without
   issuing a command, and a hard write budget
   (`MAX_SESSION_WRITES`) fails closed. Device errors
   latch classified (`write-failed`/`flush-failed`/
   timeouts); a refused write does not latch. Flush
   is issued only when Identify Controller reports a
   volatile write cache (VWC, byte 525 bit 0); without
   one writes are non-volatile and no command is sent.
2. The window is armed only from a ready install plan:
   the two journal header sectors plus the 16 store
   slots inside the data partition during the consent
   format, narrowed to the store slots alone once the
   store mounts. GPT, ESP and reserved partitions are
   outside every armed window and can never be written
   through this path.
3. The exact consent command on an NVMe plan
   (installed only when no virtio or AHCI plan exists;
   priority virtio, AHCI, NVMe unchanged) runs the
   identical STO-07 journal sequence as virtio/AHCI —
   intent, flush, slot erase, committed B, readbacks,
   committed A — through the io state machine,
   provisions the STO-09 store identity, and mounts
   the store in the same boot. Wrong suffix, blocked
   plan, recovered GPT, already formatted and corrupt
   journal all refuse zero-write with their existing
   classes.
4. On later boots a formatted NVMe journal mounts the
   store under the STO-08/09 identity rules (provision
   or reuse; mismatch/duplicate/unsupported fail closed
   read-only), the boot append increments `boot_count`
   inside the armed slot window, and note/object
   appends, format-erase and the stop flush run over
   the retained session. The retained-session slot in
   the registered install workspace now holds either
   an AHCI or an NVMe session (4088 -> 4176 bytes,
   ELF-verified); the dispatcher context is unchanged
   at 11056 bytes and no large temporary touches the
   bootstrap stack.
5. Session io executes synchronously at poll time (the
   drivers poll anyway), so io deadlines, wake
   accounting and demo counters are unchanged. Boot
   records gain `source=nvme` install-state and
   store-identity lines; the NVMe ok record ends
   `writes=refused|consent-gated|mounted-data`.

## Consequences

- A real NVMe disk becomes installable end to end with
  the same consent, journal, identity and bounds rules
  as virtio-blk and AHCI; the write sink is the single
  enforcement point for the partition bound.
- With a virtio or AHCI plan present the NVMe disk
  stays discovery-only and its session closes at boot,
  exactly as in ADR-147.
- First controller on bus 0, namespace 1, 512-byte
  sectors, one I/O queue pair, PRP1 single-block
  transfers, BAR0 through proven-present HHDM, and the
  guest proof not CI-wired remain recorded limits.
  Primary-GPT repair from backup is a later increment
  behind the same consent rules.
