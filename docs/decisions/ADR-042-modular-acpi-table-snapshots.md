# ADR-042: Modular ACPI Table Parsing and Immutable Platform Snapshots

- **Status:** Accepted — exact-commit GitHub Actions Run `49159012712`.
- **Accepted commit:** `62c5bab0ecb6cb87e54a66773378b3601856c60c`.
- **Date:** 2026-12-13
- **WBS:** `ZYR.02.01.01.003` (legacy milestone `B2.0B.2` / `K-05` first increment)
- **Related:** ADR-034, ADR-038, ENGINEERING_STANDARDS.md, WORK_BREAKDOWN_STRUCTURE.md

## Context

The accepted ACPI RSDP and RSDT/XSDT catalog provide validated physical table
addresses, but the Kernel does not yet consume MADT/FADT records. Interrupt and
timer bring-up needs platform facts while preserving the current single-CPU,
interrupt-disabled, read-only boot contract.

Keeping all table-specific parsing in one discovery function would couple
firmware discovery, binary-layout validation and future hardware activation.
The parser must also remain allocation-free and must not copy firmware pointers
into long-lived Kernel state.

## Decision

Separate the ACPI responsibilities into cohesive modules:

- `boot::acpi` — RSDP/root discovery, child-table range checks and publication
  of the platform snapshot;
- `boot::acpi::sdt` — common System Description Table header validation;
- `boot::acpi::madt` — bounded x86 interrupt-topology record parsing;
- `boot::acpi::fadt` — bounded fixed-feature and PM-timer metadata parsing.

MADT and FADT parsers accept byte slices and physical table identities, return
owned immutable snapshots, and have no hardware-access capability. Unknown but
well-formed MADT records are skipped using their declared lengths. Known
records with malformed lengths, invalid reserved fields, invalid flag
encodings, duplicate identities or capacity exhaustion fail closed.

The larger platform snapshot resides in a dedicated, aligned BSS workspace. The
small `BootInfoSnapshot` remains a reference/scalar handoff and does not embed
large firmware tables. No dynamic allocation is introduced in early boot.

The first increment captures:

- MADT local APIC address/flags, local APIC and x2APIC processor identities,
  IOAPIC descriptors, interrupt-source overrides, NMI records and unknown
  record count;
- FADT flags, hardware-reduced status, legacy PM timer fields, extended GAS
  metadata and a read-only preferred-timer description.

## Explicit non-goals

This ADR does not authorize or implement PAT writes, UC MMIO mappings, APIC or
IOAPIC register access, PIC/LINT masking, IRQ vector dispatch, enabling IF,
hardware timer reads, scheduler preemption, SMP startup, or Production CR3
activation. Those remain separately numbered work packages and acceptance
gates under ADR-034.

## Consequences

### Positive

- Table-specific parsers can evolve independently behind stable snapshot APIs.
- Firmware parsing is testable with synthetic byte slices.
- Fixed-capacity snapshots make memory cost explicit and avoid boot-time heap use.
- Unknown records remain forward-compatible when their common length framing is valid.
- Hardware activation remains a separate privilege and failure boundary.

### Costs and risks

- The dedicated BSS snapshot increases static Kernel memory and must be measured.
- Fixed capacities impose explicit upper bounds; overflow must fail closed and
  be visible in diagnostics.
- ACPI revisions may append fields; parsers must gate optional fields by table
  length and ignore reserved fields as required by the ACPI specification.
- The first implementation supports the x86-relevant MADT record subset; other
  architectures and currently unused record types remain outside this scope.

## Acceptance criteria

1. Common SDT headers are checked for signature, minimum length, declared
   range and address overflow; consumed MADT/FADT tables pass full checksum.
2. All child table ranges are proven to reside in ACPI-mapped memory before
   dereferencing; no Limine or firmware pointer escapes the capture boundary.
3. MADT and FADT parsers are bounded, allocation-free, and covered by valid and
   malformed synthetic fixtures.
4. MADT/FADT snapshots are stored in the dedicated BSS workspace and its exact
   ELF size is added to the resource inventory after compiler measurement.
5. Boot diagnostics identify table availability and captured record counts.
6. All existing nine QEMU profiles and exact-commit CI pass.
7. No MMIO, port I/O, APIC enablement, interrupt enablement or CR3 policy change
   occurs in this work package.

## Acceptance record

Exact-commit CI Run `49159012712` passed Rustfmt, dependency governance,
Memory Core and Hosted Platform tests, Clippy, Kernel Release, ELF/W^X, ISO
and all nine QEMU profiles. Normal QEMU validated the RSDT, MADT and FADT
snapshots, including valid consumed-table checksums, one processor, one IOAPIC,
five interrupt-source overrides and available 24-bit PM-timer metadata. The
pointer-free platform snapshot occupies 3,008 bytes of BSS. This acceptance
does not authorize MMIO, APIC/IOAPIC access, interrupt enablement or Production
CR3 activation.

## References

- ACPI Specification 6.6, Section 5.2 (System Description Tables), including
  the SDT header, FADT, GAS and MADT layouts.
- ISO/IEC/IEEE 42010:2022 for architecture-description structure and viewpoints.
- ISO/IEC/IEEE 12207:2026 for incremental software life-cycle processes.
