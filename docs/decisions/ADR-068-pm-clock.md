# ADR-068 — Validate the ACPI PM reference before timer calibration

## Decision

Run 369 accepted WP06-08 on q35. WP06-09 uses an independent image
with interrupts disabled. No APIC device, candidate-root transition,
device write or scheduler is needed. The FADT parser stays read-only
and contains no port access. The probe runs after the boot snapshot
has been validated, before the physical allocator handoff.

The [ACPI specification, section 4.7.3.3](https://uefi.org/sites/default/files/resources/ACPI_4.pdf#page=93)
defines a 32-bit register access and a counter width of 24 or 32 bits
selected by TMR_VAL_EXT. Use 3,579,545 ticks per second as the nominal
reference. Treat upper bits of a 24-bit reading as unused.

## Resource ownership

In this profile require a checksummed FADT, conventional ACPI, a
four-byte legacy PM timer matching the observed q35 port 0x608, and a
supported width. If an extended address is present, require the same
address, System I/O, bit offset zero, register width 32 and access
size unspecified or dword. Reject conflicts, even if the generic
firmware parser could fall back to the legacy field. Derive the IN
operand from the validated FADT. Never probe a guessed port. This
profile intentionally excludes MMIO, other chipsets and PIT fallback.

## Measurement and failure behavior

- Capture one starting value and two consecutive windows. Reuse the
  first endpoint for the start of the second. Allow 32,768 additional
  reads per window. This caps all reads at 65,537.
- Sum modular deltas from consecutive samples. End each window at the
  first accumulated value of at least 3,580 ticks. Reject any total
  above 357,954 ticks. A stall cannot extend the polling budget. A
  short reversal becomes an oversized modular delta.
- A complete unobserved wrap is ambiguous. Poll limits bound work and
  cannot establish a physical deadline or calibrate the LAPIC.
- Report both windows after checking IF again. Reject failure before
  the handoff. Require the PM records to be absent from all controls.
  Retain the existing read-only, masked rollback and countdown tests.

## Acceptance and next step

Require exact-commit CI with all 18 smoke profiles, the separate APIC
publication check and all three replay tools. The host tests cover
both widths, including synthetic wraparound. The independent local
trace compares QMP firmware bytes, actual dword reads and serial data.
Next bracket masked LAPIC samples with PM reads and bound sampling
error before accepting a rate. Keep the live IRQ, EOI and delivery
closure requirements of ADR-034 and ADR-066 in force.
