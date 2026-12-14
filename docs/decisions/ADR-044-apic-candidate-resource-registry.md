# ADR-044: Candidate-Only APIC Resource Registry

- **Status:** Accepted — exact-commit CI Run `49253447815` on `c86157c3d39fa257b4497f7309a04935e60fc057`.
- **Date:** 2026-12-14
- **WBS:** `ZYR.02.01.02.001-WP01` (legacy milestone `B2.1`, first increment)
- **Related:** ADR-034, ADR-042, ADR-043, ADR-024, ADR-038

## Context

The accepted ACPI snapshots provide a validated MADT with a Local APIC
physical base, processor APIC identities, IOAPIC descriptors and GSI bases.
The accepted CPU snapshot provides APIC capability, BSP APIC ID and physical
address width. The normalized Limine memory map provides the current
allocator-classification boundary.

These facts are sufficient to build a descriptive resource catalog, but not
to access device registers. Safe MMIO still requires a complete active-root
alias inventory, cache-type reconciliation, a live audit token, and a
controlled candidate-root mapping transaction.

## Decision

Introduce `arch::x86_64::interrupts::ApicResourceRegistry` as a bounded,
allocation-free, read-only catalog.

The builder consumes:
- a validated `MadtSnapshot`;
- the CPUID APIC-capability bit;
- the BSP APIC ID captured during CPU discovery;
- the CPU physical-address width;
- the immutable normalized boot memory map.

It produces:
- one 4 KiB candidate Local APIC page;
- up to eight 4 KiB candidate IOAPIC pages, each retaining its MADT ID and GSI
  base;
- no raw firmware pointers, heap allocations, MMIO pointer, or mapping token.

The builder fails closed when:
- the CPU lacks APIC capability;
- the BSP is not represented by an enabled MADT processor record;
- physical-address width, page alignment or page-end bounds are invalid;
- the normalized memory map is empty, unsorted, overlapping, zero-length or
  overflowing;
- a candidate page overlaps any memory-map classification other than
  `Reserved`;
- IOAPIC IDs or GSI bases are duplicated;
- Local APIC/IOAPIC pages overlap, or IOAPIC pages duplicate/overlap;
- the fixed IOAPIC capacity is exceeded.

A candidate page may lie in a gap in the normalized memory map because MADT is
the firmware source identifying the device address. This is only a descriptive
candidate; a gap is not treated as proof of cache safety, ownership, mapping
availability or permission to access the device. Any overlapping non-Reserved
memory-map range is rejected, including `ReservedMapped`, ACPI, framebuffer,
bootloader, usable and unknown ranges.

## Explicit non-goals

WP01 does not read IA32_APIC_BASE, write any MSR, read or write APIC/IOAPIC
registers, map MMIO, alter page tables, activate CR3, invalidate TLB entries,
mask PIC/LINT, install IRQ dispatch, enable IF, read timers, start APs or
change normal boot behavior. The registry is not an authorization token.

## Consequences

### Positive
- Firmware and CPU facts are reconciled once into a compact, immutable value.
- Resource-page alignment, physical-width and memory-map conflicts are
  rejected before any future mapping code is reached.
- Fixed-capacity storage avoids early-boot allocation and makes the bound
  explicit.
- The next work package can focus on active-root alias collection and PAT
  reconciliation rather than re-parsing MADT data.

### Costs and risks
- A MADT address plus a memory-map gap does not prove the address is a live
  device or that it can safely be mapped.
- GSI range lengths remain unknown until the IOAPIC Version register is read
  in a later, audited MMIO stage.
- The registry's eight-IOAPIC bound must remain consistent with the MADT
  parser capacity.
- The local APIC access mode (disabled, xAPIC or x2APIC) is not determined in
  WP01; a separate read-only IA32_APIC_BASE snapshot is required in WP03.

## Acceptance criteria

1. Registry construction consumes only validated MADT, CPU and memory-map
   snapshots.
2. BSP APIC identity must match an enabled MADT processor record.
3. All candidate pages are 4 KiB aligned and fit the detected physical width.
4. Memory-map corruption and all non-Reserved overlaps fail closed.
5. Duplicate IOAPIC IDs/GSI bases and overlapping APIC pages fail closed.
6. Storage is fixed-capacity and no allocation is introduced.
7. Normal QEMU emits candidate-only registry diagnostics for Local APIC and
   IOAPIC pages.
8. Contract tests cover success and every failure class.
9. All existing QEMU profiles, Rustfmt, Clippy, ELF/W^X, resource inventory
   and exact-commit CI pass.
10. No MSR, MMIO, port I/O, page-table, CR3 or interrupt side effect occurs.

## Follow-on sequence

- WP02: complete active-root alias inventory for the candidate pages. Capacity
  exhaustion is an incomplete inventory and must never issue an audit token.
- WP03: feature-gated, read-only IA32_APIC_BASE snapshot and xAPIC/x2APIC mode
  reconciliation with MADT.
- WP04: test-only detached UC mapping and rollback/TLB proof.
- WP05: APIC/IOAPIC version discovery and safe initialization.
- WP06: normalized IRQ entry and dispatch contract.

Production CR3 activation and interrupt enablement remain NO-GO.


## CI attempt 49224423767 and corrective action

The first integrated candidate failed the repository regression gate before
Rust/QEMU validation. The failures were integration-contract issues rather
than APIC hardware-test results: the Orchestrator module declaration was not
in canonical alphabetical order, the WBS active dictionary contained one
repeated identifier, and extra CPU fields widened the established
`CapturedBootState` destructuring boundary.

The correction preserves the existing typed boot handoff and captures a
read-only `CpuInfo` snapshot inside the non-inlined APIC resource phase. The
module list is alphabetically ordered and the WBS cross-reference no longer
repeats a machine-readable identifier. The corrected source passes all 383
repository Python tests and the project metadata checker. This is not a
substitute for exact-commit Rustfmt, Cargo, ELF/ISO or QEMU acceptance.


## Acceptance evidence

- Exact source commit: `c86157c3d39fa257b4497f7309a04935e60fc057`.
- GitHub Actions Run: `49253447815`.
- Repository, metadata, Rustfmt, dependency governance (86 packages; zero
  policy failures), host and QEMU Memory Core, Hosted Platform, Clippy,
  Kernel Release, ELF/W^X, ISO, resource inventories and all nine QEMU profiles
  passed.
- Normal QEMU emitted `candidate_only=1` with Local APIC page
  `0xFEE00000` and IOAPIC page `0xFEC00000`, ID 0, GSI base 0.
- APIC registry contract marker passed in the normal and specialized QEMU
  profiles. No APIC register, MMIO or interrupt side effect occurred.
- The 256 MiB guest is a CI test configuration only, not a minimum-RAM claim.

WP01 is accepted only for the candidate-resource registry boundary. WP02
(active-root alias inventory and exact-UC reconciliation) remains a separate
work package; acceptance of WP01 does not authorize MMIO mapping or hardware
activation.
