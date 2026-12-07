# ADR-034: Staged x86-64 interrupt-controller and hardware-timer bring-up

- **Status:** Proposed; architecture plan only, no IRQ/APIC implementation accepted
- **Date:** 2026-12-07
- **Baseline:** CI #152, commit `28d1daf118f310ebd8a9751f6d7e1582cdd02d20`
- **Related:** ADR-027, ADR-028, ADR-029, ADR-031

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

The current detached page-table builder explicitly documents that its
borrowed mapping APIs do not preserve PAT/PCD/PWT attributes and must not be
used for MMIO or device memory. The kernel does not yet own a validated
ACPI RSDP/MADT snapshot. Consequently, the existing ordinary-RAM mapping
path is not a safe APIC/IOAPIC access path.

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
- Copy the validated facts needed after boot into an immutable ZyrOS-owned
  snapshot and reserve the backing ranges until all readers are finished.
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

1. **B2.0:** Limine RSDP request, owned ACPI snapshot, MADT/FADT validation,
   PAT inspection and UC 4 KiB MMIO mapping/audit.
2. **B2.1:** IRQ vector map, IRQ assembly entry, xAPIC register access,
   IOAPIC discovery/masking and PIC/LINT masking.
3. **B2.2:** PM-timer/PIT calibration and one-shot Local APIC timer handler.
4. **B2.3:** Dedicated QEMU candidate-root test, bounded IF window, one tick,
   one EOI, timer shutdown, CR3 rollback and zero-mask retention audit.
5. **B2.4:** Individually enabled IOAPIC external routes with source-specific
   tests and recovery.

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
