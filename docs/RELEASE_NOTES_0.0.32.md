# ZyrOS 0.0.32 — Controlled CR3 rollback probe

## Purpose

Implement and test the first post-switch exception rollback path without
activating the detached candidate during ordinary kernel boot.

## Implemented

- One-shot atomic rollback state and saved-CR3 storage.
- Exception-dispatch rollback before serial diagnostics.
- CR3 reload with bit 63 clear for non-global translation invalidation.
- Global translation invalidation using INVPCID type 2 when PCID and INVPCID
  are available, otherwise a CR4.PGE toggle that restores the original CR4.
- Record the CR3 active immediately before rollback and exact read-back
  comparison of the restored CR3 value; the QEMU check requires the candidate
  root to have been active before the injected exception.
- Dedicated `qemu-cr3-rollback-test` feature: switch to the candidate root,
  deliberately raise #UD, restore the old root in the existing exception path,
  report the result, and halt.
- Separate CI build, ISO creation, and QEMU acceptance test.

## Explicitly not performed in normal boot

- No candidate CR3 load or address-space switch.
- No production activation or process isolation.
- No AP startup, SMP/TLB shootdown, or external interrupt enable.
- No IST/TSS or CPL3 transition.

## Acceptance

The normal build, ELF inspection, normal QEMU boot, controlled exception test,
and post-switch CR3 rollback test must all pass on the exact pushed commit
before 0.0.32 is accepted.
