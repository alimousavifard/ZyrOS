# ADR-046: Read-Only IA32_APIC_BASE Mode Snapshot

- **Status:** Accepted — exact-commit CI Run `49281404088`, source commit `e1b0646aa23f17ea579a9b8846f863e4a100e74b`.
- **Date:** 2026-12-14
- **WBS:** `ZYR.02.01.02.001-WP03`
- **Related:** ADR-034, ADR-044, ADR-045

## Context

WP01 supplies a validated, candidate-only APIC resource registry from MADT.
WP02 now supplies complete active-root alias audits bound to one read-only PAT
snapshot. Neither stage determines whether the Local APIC is currently disabled,
enabled in xAPIC mode or enabled in x2APIC mode.

The architectural IA32_APIC_BASE MSR is at index `0x1B`. CPUID.01H:EDX[9]
reports APIC capability; CPUID.01H:ECX[21] reports x2APIC capability. The
IA32_APIC_BASE mode bits are EN (bit 11) and EXTD (bit 10); BSP is bit 8.
The architectural mode table defines `00` as disabled, `01` as invalid,
`10` as xAPIC and `11` as x2APIC. The IA32_APIC_BASE APIC Base field is
architecturally fixed at bits `35:12`; bits `63:36` are reserved regardless of
MAXPHYADDR. The decoded base must also fit within the processor's reported
physical-address width.

Intel's SDM describes xAPIC register access through the memory-mapped
interface and x2APIC register access through MSRs. This work package only
identifies the current mode. It does not access either register interface.

## Decision

Add `arch::x86_64::interrupts::apic_base::ApicBaseSnapshot` with:
- a feature-gated, read-only `RDMSR` capture of IA32_APIC_BASE;
- a pure decoder that can be tested without privileged instructions;
- a typed `Disabled`, `XApic` or `X2Apic` mode;
- the decoded physical base, raw MSR value and BSP flag;
- explicit errors for unsupported features, invalid mode combinations,
  reserved bits, physical-address width, BSP flag and MADT mismatch.

The capture function must check CPUID.APIC before executing RDMSR. x2APIC
mode additionally requires CPUID.x2APIC. The snapshot is taken on the BSP
using the same CPU facts used by the APIC candidate registry.

The decoder validates:
1. physical-address width is within the supported 36..=52 range;
2. every reserved IA32_APIC_BASE bit is zero, including all bits `63:36`;
   the APIC Base field is restricted to bits `35:12`;
3. the current processor's BSP flag is set;
4. the EN/EXTD combination is architecturally valid;
5. x2APIC mode is supported by CPUID;
6. the base is nonzero, page-aligned and within physical width;
7. the MSR base equals the validated MADT Local APIC address.

A failed capture or reconciliation produces no snapshot. The boot integration
retains the snapshot as an `Option`; failure leaves APIC unavailable and does
not halt otherwise-valid normal boot. An explicitly disabled APIC mode also
prevents later APIC alias-token consumption.

## Explicit non-goals

WP03 does not execute WRMSR, alter EN or EXTD, enable/disable APIC, read
x2APIC register MSRs, map xAPIC MMIO, access Local APIC/IOAPIC registers,
mask PIC/LINT, read timers, install IRQ dispatch, enable IF, mutate page
tables, change CR3, invalidate TLBs, start APs or activate device drivers.

## Consequences

### Positive
- APIC mode becomes explicit and traceable before any register access.
- The hardware mode is reconciled with both CPUID capability and the validated
  firmware address rather than inferred from QEMU defaults.
- Pure decoding tests cover invalid and unsupported states without privileged
  instructions.
- A typed optional snapshot lets later WP04 mapping logic require a known,
  enabled xAPIC mode rather than guessing.

### Costs and risks
- RDMSR is a privileged instruction. CPUID.APIC gates the instruction, and
  normal boot is on the BSP at CPL 0. Platforms that virtualize or conceal
  APIC capability must not expose an inconsistent CPUID/MSR contract.
- This snapshot is a point-in-time observation. A future multi-CPU or
  concurrent configuration path would require explicit synchronization and
  per-CPU snapshots.
- Equality with MADT is deliberately strict; firmware/platform disagreement
  fails closed rather than silently choosing one address.

## Acceptance criteria

1. No IA32_APIC_BASE RDMSR occurs when CPUID.APIC is absent.
2. The four EN/EXTD combinations are decoded exactly as specified.
3. x2APIC mode is rejected if CPUID.x2APIC is absent.
4. BSP flag, reserved fields and physical-address width are validated.
5. The MSR base is reconciled with the validated MADT Local APIC address.
6. Contract tests cover valid and invalid decode cases without RDMSR.
7. Normal QEMU reports the mode and address reconciliation.
8. Exact-commit CI passes all existing tests and nine QEMU profiles.
9. No MSR write, APIC register access, MMIO, page-table, CR3 or interrupt
   side effect occurs.

## Follow-on

WP04 consumes the accepted WP02 alias evidence and WP03 mode snapshot. It
must re-audit immediately before constructing a detached candidate-root UC
mapping. Only enabled xAPIC mode may proceed to the MMIO mapping experiment;
x2APIC uses a separate future MSR-register path. Mapping, translation,
rollback and TLB behavior must be proven before WP05 hardware bring-up.

## Architectural reference

- Intel® 64 and IA-32 Architectures Software Developer's Manual, Volume 3A,
  APIC chapter, Figure 13-26 (IA32_APIC_BASE field layout) and Table 13-5
  (x2APIC operating-mode combinations). The APIC Base field is `[35:12]`;
  bits `[63:36]` are reserved.
  <https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf>


## Acceptance evidence

Exact-commit CI Run `49281404088` passed 395 Python regressions, both
Rustfmt workspaces, dependency governance (86 packages; zero policy failures),
Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO, resource
inventory and all nine QEMU profiles. Each QEMU profile reported enabled
xAPIC mode, raw `IA32_APIC_BASE=0x00000000fee00900`, physical base
`0x00000000fee00000`, BSP identity and exact MADT address reconciliation.

The production ELF reported 22 registered static objects, 1,419,888 tracked
static-symbol bytes and 1,425,408 allocated NOBITS bytes. No permanent APIC
workspace was added. The 256 MiB QEMU guest remains a test configuration, not
a minimum-RAM support claim.

WP03 is accepted as a read-only discovery boundary only. It does not authorize
xAPIC MMIO mapping, register access, interrupt activation or Production CR3.
