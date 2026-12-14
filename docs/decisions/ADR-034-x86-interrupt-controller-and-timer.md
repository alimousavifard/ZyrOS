# ADR-034: Staged x86-64 interrupt-controller and hardware-timer bring-up

- **Status:** Accepted for staged implementation; B2.0A through B2.0C accepted by exact-commit CI (latest: Run `49262902548`); B2.1 WP01/WP02/WP03 accepted; WP04 detached test-only APIC UC mapping candidate
- **Date:** 2026-12-07
- **Baseline:** CI #153, commit `f92488b53e6ae694016f3d5a63d529f8b6240402`
- **Related:** ADR-027, ADR-028, ADR-029, ADR-031, ADR-044, ADR-045, ADR-046, ADR-047

## Context

The current kernel has a 256-entry IDT storage object, but `exceptions.rs`
installs and audits only the 32 architectural CPU exception gates (vectors
0–31). External interrupts remain disabled. There is no general IRQ dispatcher,
Local APIC driver, IOAPIC driver or production timer subsystem.

The current CPU discovery contract is deliberately read-only. In the CI #152
QEMU `q35` profile, the reported features include:

```text
apic=1
x2apic=0
tsc=1
tsc_deadline=0
invariant_tsc=0
```

Therefore an x2APIC-only implementation or a timer design that assumes
TSC-deadline/invariant-TSC support would not cover the existing baseline.

The boot log reports an HHDM top of `0x40000000`. The conventional xAPIC
MMIO base is commonly `0xFEE00000`, but the kernel must read the actual Local
APIC base from `IA32_APIC_BASE`; it must not hardcode it. IOAPIC addresses and
GSI bases must come from a validated ACPI MADT, not from QEMU-specific
constants.

Candidate C1.3.16 added the first RSDP handoff boundary. C1.3.17 removed the
unsupported root-table natural-alignment assumption and was accepted by exact-
commit CI #157. The accepted boundary validates the Limine response and RSDP
checksums, converts the base-revision-4+ HHDM virtual address to a physical
address, checks the RSDP and root-table header ranges against ACPI-mapped memory
types, and retains a pointer-free scalar snapshot. It does not yet validate the
root SDT checksum or parse MADT/FADT entries.

Before B2.0C, the detached page-table builder had no PAT-aware MMIO path
and its borrowed mapping APIs did not preserve PAT/PCD/PWT attributes. B2.0A,
B2.0B.1 and B2.0B.2 now provide validated, pointer-free ACPI RSDP/root-table/
MADT/FADT snapshots; B2.0C adds read-only PAT discovery and a detached 4 KiB
UC mapping API. The QEMU integration uses a synthetic audit token only: it
does not exercise a live active-root alias inventory, activate CR3 or access
device registers. Therefore the implementation is a prerequisite for, not
completion of, safe APIC/IOAPIC access.

## Decision

### 1. Keep CPU exceptions and hardware IRQs separate

- Vectors 0–31 remain architectural CPU exceptions and continue to use the
  existing exception-frame/dispatch contract.
- Hardware IRQ entry gets a separate, normalized frame and dispatcher.
- Proposed vector allocation:
  - `0x20–0x2F`: reserved for legacy PIC compatibility; masked in the APIC path.
  - `0x40`: Local APIC timer.
  - `0x41–0x4F`: reserved Local APIC/error vectors.
  - `0x50–0xDF`: assignable external interrupt vectors after routing policy exists.
  - `0xF0`: reserved for a future reschedule IPI; not enabled in this milestone.
  - `0xFF`: Local APIC spurious vector.
- The vector map must be centralized and checked for collisions.

### 2. Add a validated ACPI discovery boundary

- Request the RSDP through the supported Limine boot protocol instead of
  treating bootloader console messages or BIOS scans as kernel-owned data.
- Validate RSDP signatures, revisions and checksums; validate RSDT/XSDT and
  table lengths/checksums before following any physical pointer.
- Parse MADT entries with strict length/bounds checks. Capture the Local APIC
  address override, IOAPIC address/GSI base, interrupt-source overrides and
  supported processor/APIC records. Unknown well-formed entries may be
  skipped; malformed entries fail closed.
- Copy validated facts needed after boot into an immutable ZyrOS-owned
  snapshot; do not retain Limine or firmware pointers.
- ACPI reclaimable, ACPI NVS and reserved-mapped ranges are not allocatable in
  the current memory core. Do not add an ACPI reclaim path until every consumer
  has copied its required facts and released its references.
- Do not hardcode the Local APIC or IOAPIC physical addresses.

### 3. Add explicit x86 MMIO cache policy before device mapping

- Keep x86 cache-control details in `arch/x86_64`; the platform-neutral
  memory core must not acquire PAT/PCD/PWT concepts.
- Add explicit Uncacheable mapping support for 4 KiB device pages and expose
  effective cache attributes through the page-table inspector/audit.
- Read and validate the active PAT configuration; select an actual UC PAT
  entry or fail closed. Do not assume firmware left a particular PAT layout.
- Reject a device mapping if the selected cache policy cannot be proven safe,
  if the physical range is invalid, if a conflicting WB alias exists, or if
  the requested range is not page-aligned.
- APIC/IOAPIC pages use 4 KiB mappings only in the first implementation.
  Do not map device registers with the ordinary-RAM borrowed mapping APIs or
  2 MiB leaves.
- Audit the Local APIC/IOAPIC mappings as supervisor-only, NX and UC, and
  verify that no conflicting cache-type alias exists in the participating
  address space.

### 4. Use xAPIC as the baseline backend

- The first implementation targets xAPIC MMIO because the current QEMU
  baseline reports APIC support but not x2APIC support.
- x2APIC may be added as an optional backend later; it must not be the only
  supported route.
- Read `IA32_APIC_BASE`, verify APIC enable state and physical address width,
  and validate the Local APIC mapping before touching any register.
- Discover each IOAPIC from MADT. Read its version to determine the supported
  redirection-entry count. Mask every IOAPIC redirection entry before any
  device source is unmasked.
- Mask legacy PIC lines and Local APIC LINT inputs during the timer-only test.
  Do not enable external device IRQs as a side effect of APIC initialization.

### 5. Exercise the controller only in a test-only candidate address space

- Build the test candidate with explicit UC mappings for the discovered Local
  APIC and IOAPIC pages.
- Audit the mappings, IDT, handler pages, kernel code, current stack, TSS/IST
  and all rollback dependencies before the transition.
- Use a dedicated QEMU test feature/profile to enter the candidate root,
  initialize and test the controller, then disable IF and mask the timer
  before invoking the already-tested rollback path.
- Run the post-resume candidate-retention audit after returning to the old
  root. The test-only transition does not authorize production CR3 activation.
- Normal boot remains on the existing root and keeps maskable interrupts
  disabled.

### 6. Define a minimal, non-blocking IRQ entry contract

- Assembly stubs normalize the vector/frame, preserve all general-purpose
  registers, clear DF and satisfy the x86-64 Rust call-stack alignment ABI.
- Exception entry and IRQ entry remain distinct. A CPU exception must never
  be acknowledged as an APIC interrupt.
- The first timer handler only increments a bounded atomic tick counter and
  performs exactly one Local APIC EOI.
- No allocation, blocking, serial output, general-purpose lock or scheduler
  operation is permitted in the first-level timer handler.
- The spurious vector follows the APIC spurious-interrupt rule and does not
  issue an ordinary EOI. Unexpected enabled vectors fail closed and are
  diagnosed outside the interrupt context.

### 7. Calibrate a one-shot Local APIC timer without assuming modern TSC features

- Use the ACPI PM timer described by the validated FADT as the preferred
  calibration reference when available.
- Provide a bounded PIT channel-2 polling fallback for platforms without a
  usable ACPI PM timer.
- Do not assume `TSC-deadline`, invariant TSC or x2APIC support.
- The first accepted test is one bounded one-shot timer interrupt. Periodic
  preemption and scheduler ticks are deferred until the thread and scheduler
  milestones.

## Implementation sequence

1. **B2.0A — RSDP handoff:** Limine request, HHDM address conversion, ACPI
   memory-range checks, RSDP signature/checksum/length validation and a
   pointer-free snapshot. Accepted by exact-commit CI #157.
2. **B2.0B.1 — Root-table catalog:** bounded RSDT/XSDT signature, length,
   entry-width, checksum and entry-capacity validation; physical entry
   addresses copied into an immutable snapshot. Accepted in the B2.0B.2
   exact-commit baseline, CI Run `49159012712`.
3. **B2.0B.2 — MADT/FADT:** bounded SDT/MADT/FADT parsing and immutable
   platform snapshot. Accepted by exact-commit CI Run `49159012712`.
4. **B2.0C — PAT/MMIO:** read-only PAT capture, exact-UC selection, PAT-aware
   inspection and detached 4 KiB UC mapping API. Accepted by exact-commit CI
   Run `49213185875`; live active-root alias integration and device access
   remain out of scope.
5. **B2.1 — IRQ and xAPIC:** vector map, IRQ assembly entry, physical-resource
   registry, live complete alias inventory, xAPIC/IOAPIC discovery and
   fail-closed masking in a test-only candidate address space.
6. **B2.2 — Hardware timer:** PM-timer/PIT calibration and one-shot LAPIC timer.
7. **B2.3 — QEMU proof:** bounded candidate-root timer test, one tick/EOI,
   shutdown, CR3 rollback and zero-mask retention audit.
8. **B2.4 — External routes:** individually enabled IOAPIC routes and recovery.

## Acceptance criteria

The milestone is not accepted until exact-commit CI demonstrates:

- valid RSDP/root-table/MADT/FADT checksums and bounded parsing;
- correct discovered Local APIC and IOAPIC addresses and GSI ranges;
- proven UC cache attributes and absence of conflicting cache aliases;
- all external IOAPIC routes masked before the test enables IF;
- valid IRQ stack/register frame and exception/IRQ separation;
- exactly one timer interrupt and one EOI, with no unexpected vector;
- timer masked and IF disabled after the test;
- candidate-root rollback and post-resume retention audit pass;
- Normal Boot remains interrupt-disabled and production CR3 remains `NO-GO`.

Kernel threads (B3) must precede the scheduler (B4). This ADR does not authorize
SMP, user mode, production preemption, production CR3 activation or device
driver enablement.


## B2.0A implementation boundary

The RSDP handoff is isolated in `src/boot/acpi.rs` and `src/boot/limine.rs`.
The accepted B2.0A snapshot records the RSDP physical address, revision,
declared length, RSDT address, selected root kind and selected root physical
address. It does not retain any Limine response pointer. Missing or invalid
ACPI is non-fatal to the current memory-only boot path and explicitly leaves
APIC/IRQ setup disabled.

The synthetic B2.0A boot contract covers ACPI 1.0 RSDT selection, ACPI 2.0+
XSDT selection, base and extended checksums, signature/length/root failures,
unaligned root-table addresses, and accepted/rejected ACPI memory-region
classes. Exact-commit CI #157 accepted the correction.

ACPI SDT addresses are treated as byte addresses. RSDT/XSDT parsing must not
invent a 4-byte or 8-byte alignment requirement; it must instead validate
overflow-safe coverage of the complete declared table in an ACPI-mapped region.
Firmware data is read through bounded byte operations, never naturally aligned
Rust references to firmware-provided addresses.

## B2.0B.1 root-table parser boundary

Candidate C1.3.18 extends the early capture path to validate the selected
RSDT/XSDT signature, length, entry width, checksum and bounded entry capacity.
The snapshot stores only scalar header facts and up to 256 physical table
addresses. Its large fixed-capacity catalog is borrowed by reference to avoid
unnecessary stack copies. The parser requires an exact declared-length slice.
Child tables are not dereferenced in this substep. The Normal QEMU
profile must prove that Limine's actual root table is captured and that its
checksum is valid. MADT/FADT validation and parsing remain B2.0B.2.


## B2.0B.2 and B2.0C accepted boundaries

B2.0B.2 was accepted by exact-commit CI Run `49159012712`. The Normal QEMU
profile validated the RSDT, MADT and FADT snapshots and their checksums; the
captured platform facts included one processor, one IOAPIC, five interrupt
source overrides and available 24-bit ACPI PM-timer metadata.

B2.0C was accepted by exact-commit CI Run `49213185875` on commit
`ae285068c3d1fa332235ec52b9c89e31d2761151`. The run passed 378 Python
regressions, Rustfmt, dependency governance (86 packages, zero policy
failures), host/platform tests, Clippy, Kernel Release, ELF/W^X, resource
inventory, ISO and all nine QEMU profiles. PAT policy passed in all nine
profiles; the synthetic detached UC MMIO round-trip passed in all eight
applicable specialized profiles. Normal QEMU reported PAT raw value
`0x0000010500070406` and exact-UC index 3.

The accepted B2.0C boundary is deliberately limited to read-only PAT discovery,
cache-selector inspection, an auditable alias-token API and detached mapping
construction. The QEMU fixture uses a synthetic audit token. It does not
exercise a live active-root alias inventory, activate CR3 or access hardware.
Before B2.1 can map real APIC/IOAPIC resources, the implementation must
integrate a validated physical-resource registry, complete active-root alias
collection (treating `PhysicalAliasStorageFull` as failure), cache-type
reconciliation, candidate-root transaction/rollback and TLB validation.
Production CR3 remains NO-GO.


## B2.1 WP01 candidate registry

The first B2.1 increment is tracked as `ZYR.02.01.02.001-WP01` and is
specified by ADR-044. It builds a bounded candidate-only APIC resource
registry from the accepted MADT, BSP CPU snapshot and normalized memory map.
It performs no APIC-base MSR access, MMIO, port I/O, page-table mutation or
interrupt operation. It was accepted by exact-commit CI Run `49253447815`
(source commit `c86157c3d39fa257b4497f7309a04935e60fc057`).



## B2.1 WP02 acceptance

WP02 is accepted by exact-commit CI Run `49262902548` on source commit
`2c0d2572b37373f5941bac6a5b6c76935d516908`. The complete active-root alias
inventory and PAT-bound APIC resource audit passed all nine QEMU profiles.
This acceptance authorizes only page-bound audit evidence, not MMIO mapping or
device-register access.

## B2.1 WP03 acceptance

WP03 is accepted by exact-commit CI Run `49281404088` on source commit
`e1b0646aa23f17ea579a9b8846f863e4a100e74b`. The run passed the full
repository, Rust, Kernel, ELF/W^X, ISO and all nine QEMU gates. Runtime
diagnostics confirmed enabled xAPIC mode and exact reconciliation of
IA32_APIC_BASE with the validated MADT Local APIC address. No APIC/IOAPIC
register access, MMIO mapping, CR3 transition or interrupt enablement occurred.

## B2.1 WP04 boundary

WP04 is a QEMU-only detached mapping experiment. After the existing Buddy
HHDM NX transaction, it refreshes the active table-frame inventory, captures
IA32_PAT and recollects the WP02 page-bound APIC aliases immediately before
mapping. It uses the existing exact-UC `map_mmio_4k` API, verifies
translations and permissions, exercises duplicate-map rollback, and restores
an empty detached workspace. Because the candidate root is never activated,
the APIC mapping substep performs zero TLB invalidations. Active-root APIC
mapping and hardware-register access remain outside WP04.
