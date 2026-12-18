# ADR-058 — IOAPIC identity and GSI discovery on q35

WP05 T006 B.2–B.3, 2026-12-18. Review of Run 360 at
`b30dea70133cccd7a28f0cd561acdc008054b067`.

## Decision

The Local APIC read and teardown passed Run 360. Approve indirect ID
and Version reads only for a new single-BSP q35 discovery test with IF
clear, four paging levels, one IOAPIC and the existing exact-UC window.
Keep the B.1 image as a separate control. The discovery feature depends
on B.1 and inherits all of its incompatible-feature checks. No control,
production boot or terminal inspection gains device writes.

## Review of the access and teardown paths

- The immutable MADT registry used by the candidate must have one
  IOAPIC at 0xfec00000. Page one must be this device. The fixed window,
  validated leaves, active root, guards, PAT, ownership and teardown
  plan must be intact. The Local APIC sample must decode before the
  selector operation. Check the CPU state before and after access.
- Only the BSP may touch the selector. The experiment starts no AP and
  enables no interrupts. No handler uses the selector. Keep all raw
  pointers inside the synchronous operation. Do not expose an arbitrary
  index or write-capable data window to callers.
- Use aligned 32-bit volatile operations at offsets 0 and 0x10. Save
  the original eight-bit IOREGSEL value. Select ID (0) and Version (1),
  checking each selection before reading IOWIN. Always restore and verify
  the saved selector after an attempted selection. Restoring a selector
  does not read or write the selected data register. Never write IOWIN.
- A pre-existing Dirty bit is a conflict. Successful selector writes
  require hardware Accessed and Dirty on exactly the second leaf. Check
  the complete entry and compare-exchange it to zero without retry or
  masking bits. Preserve the original clear routine on every other path.
  A bad address, an ambiguous restore or an unexpected paging change
  stops execution with all three frames retained.
- If selection fails but restoration succeeds, omit the snapshot, finish
  reclamation and reject the boot. Decode raw values after release and
  validate the ID, version-specific bits and inclusive GSI bounds with
  the existing Gate A.1 routines. A bad response cannot produce a
  discovery result. No recovery from a CPU exception is promised.

## Evidence and limits

Compare QEMU device traces to the B.1 control. Require exact selector,
readback, data and restore order with no extra writes. Check the gate
logs independently against the MADT record and reject incomplete
evidence. The access policy and register layout follow ADR-048.

This review records the implementation decision for the emulator.
It does not claim human sign-off or general device support. Multiple
controllers, masking and routing remain outside this experiment.
Review T007 separately before changing any redirection entry.
