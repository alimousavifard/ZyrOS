# ADR-048: Staged xAPIC/IOAPIC discovery and fail-closed masking

- **Status:** Gate A.1 accepted by Run `49338123368`. Gate A.2 accepted for single-BSP q35 through Run `50282049498`. B.1 passed Run 360 under ADR-057. B.2–B.3 passed Run 361 under ADR-058. B.4 passed Run 362. ADR-060 records WP05 acceptance for single-BSP q35.
- **Date:** 2026-12-14
- **WBS:** `ZYR.02.01.02.001-WP05`
- **Related:** ADR-043, ADR-045, ADR-046, ADR-047

## Context

WP01 through WP04 are accepted. WP04 proves that the validated Local APIC and
IOAPIC pages can be mapped, translated and removed in a detached candidate
root with exact UC/RW/supervisor/NX policy, duplicate-map rollback and an
empty-workspace result. It deliberately does not dereference either device
page, access a register, mutate the active root or execute a TLB invalidation.

The next WBS deliverable requires xAPIC/IOAPIC version discovery, IOAPIC GSI
range discovery and fail-closed masking without enabling an external route.
That work crosses a new safety boundary: an active-root MMIO mapping and
volatile device-register access. The existing `DetachedPageTable` cannot
supply this capability because it is explicitly detached. The existing TLB
module is local-CPU-only and does not provide SMP shootdown or address-space
lifetime coordination. Therefore the detached WP04 result cannot be treated
as authorization for active MMIO.

## Decision

WP05 is split into two independently reviewable gates, with Gate A divided into
a pure-contract subphase and an active-root mapping subphase.

### Gate A.1 — pure register decoders and GSI topology

1. Add pure, allocation-free decoders for the Local APIC Version register and
   IOAPIC ID/Version registers. Test all bitfields, reserved bits, supported
   and unsupported versions without touching hardware.
2. The Local APIC Version register decoder accepts integrated APIC versions
   `0x10..=0x15`; version values outside this range are rejected. It extracts
   the 8-bit maximum-LVT-entry index from bits 16–23 and EOI-broadcast
   suppression support from bit 24. Bits 8–15 and 25–31 are reserved and must
   be zero. Bit 23 is part of the Max LVT Entry field, not a reserved bit.
3. The IOAPIC ID decoder extracts bits 24–27 and reconciles the decoded
   4-bit ID with the corresponding validated MADT registry record. The
   implementation-specific bit 15 is reserved on Intel 82093AA (`0x11`) but
   is the PCH Scratchpad (SPD) field on Intel 500-series IOxAPIC (`0x20`); Gate
   A.1 captures that PCH flag without writing it. All other non-ID bits are
   rejected. An 8-bit MADT ID that cannot match the hardware field fails closed.
4. The IOAPIC Version decoder extracts version bits 0–7 and maximum
   redirection-entry bits 16–23. Bits 24–31 are reserved for both supported
   implementations. On 82093AA (`0x11`), bits 8–15 are reserved. On Intel
   500-series PCH (`0x20`), bits 8–14 are reserved and bit 15 is the PRQ
   capability flag; Gate A.1 captures the raw flag without acting on it. The
   current explicit support whitelist is `0x11` and `0x20`; other versions are
   rejected until a device-specific register map is reviewed and added.
5. For IOAPIC version `0x11`, the supported maximum redirection-entry index
   is exactly 23 (the 82093AA exposes 24 entries). For PCH version `0x20`, the
   current supported maximum is 119. It is a zero-based inclusive index; RTE119
   is the final entry in the published 8-bit selector table. Values above 119
   are rejected rather than truncated or wrapped.
6. Derive each inclusive GSI range as
   `[gsi_base, gsi_base + max_redirection_entry]` using `checked_add`. Reject
   register-snapshot count mismatch, missing registry entries, ID mismatch,
   arithmetic overflow and any inclusive overlap. Adjacent ranges are valid.
7. The first implementation is compiled only with the explicit
   `qemu-buddy-page-table-test` validation feature. It adds no permanent BSS or
   heap workspace and performs no MMIO, volatile access, MSR access, page-table
   mutation or TLB invalidation. Normal Boot and the default Production ELF
   remain unchanged.

### Gate A.1 exact-commit acceptance — CI Run 49338123368

Gate A.1 is accepted on exact source commit
`9106d521bcb634758a14c0f17290ef3313dfbbe9`. The run passed 411 Python
regressions, both Rustfmt workspaces, dependency governance (86 packages, zero
policy failures), Memory Core host/freestanding/telemetry checks, Hosted
Platform, Clippy, Kernel Release, ELF/W^X, both ISOs, resource inventories and
all nine QEMU profiles.

The corrected Local APIC Version decoder accepts the complete 8-bit Max LVT
Entry field in bits 23:16, EOI-broadcast suppression in bit 24, and rejects
reserved bits 31:25. The discovery contract marker appeared in all eight
specialized profiles and was absent from Normal Boot. The correction adds no
production BSS/heap workspace and no hardware register access.

Gate A.1 proves pure decoding, version-aware reserved-bit handling, MADT ID
reconciliation and checked inclusive GSI topology only. It does not prove an
active-root MMIO mapping, TLB invalidation, volatile register access or
interrupt routing.

## Gate A.2 — active-root mapping proof

1. Design and test a QEMU-only active-root MMIO-window transaction. It must:
   - reserve a fixed, canonical kernel virtual window and prove it is unmapped;
   - use the live resource registry, current active-table inventory, a fresh
     PAT snapshot and complete page-bound alias audits;
   - map only exact-UC, 4 KiB, writable, supervisor-only and NX leaves;
   - use allocator-owned page-table frames with bounded ownership and rollback;
   - publish PTEs and execute a planned local invalidation before any future
     volatile access; unmap, invalidate again, reclaim frames only after the
     invalidation and verify that the aliases are gone;
   - leave CR3 unchanged and add no permanent BSS or heap workspace.
2. The TLB executor is local-CPU-only. Gate A therefore requires an explicit
   single-BSP/no-online-AP precondition, maskable interrupts disabled, and
   revalidation of the captured CR3/CR4/feature state. No SMP shootdown is
   implied or authorized.

No volatile MMIO access is allowed during Gate A. Its acceptance proves only
the active-root mapping and local invalidation lifecycle.

### Gate B — bounded register discovery and fail-closed IOAPIC masking

Gate B may start only after Gate A is accepted and a separate code review
explicitly approves the first volatile access.

1. **Local APIC:** read the 32-bit, read-only Version register at page offset
   `0x30`. Decode the version byte, maximum LVT-entry index and EOI-broadcast
   suppression capability. Reject reserved bits and unsupported version
   encodings. Do not write the Local APIC ID, SVR, TPR, LVT, timer, EOI or ICR.
2. **IOAPIC identity/version:** use 32-bit accesses to the indirect Index
   register at page offset `0x00` and Data/Window register at `0x10`.
   Select index `0x00` to read the IOAPIC ID and compare its ID field with the
   corresponding validated MADT record. Select index `0x01` to read the
   Version register. The selector write changes only the indirect register
   pointer; it is still a volatile MMIO write and must remain inside the
   reviewed accessor.
3. **GSI topology:** use the validated inclusive ranges from Gate A.1. The
   maximum redirection-entry field is zero-based. Reject overlap, overflow,
   missing or mismatched IOAPIC snapshots and values above 119.
4. **Fail-closed mask:** for every redirection entry from zero through the
   validated maximum, read its low 32-bit half using selector
   `0x10 + 2 * entry`. Preserve only writable low-half fields (vector,
   delivery mode, destination mode, polarity and trigger mode), set mask bit
   16, and write the low half back. Do not write the high destination half.
   Read back every entry and require mask bit 16 to be set. The low-half
   writable-field mask is `0x0000_AFFF`; the mask bit is `0x0001_0000`.
   Read-only Delivery Status (bit 12) and Remote IRR (bit 14), and reserved
   bits, must not be echoed into writes.
5. No code path may clear the mask bit, program a destination/vector, enable an
   external route, enable CPU IF, or dispatch an IRQ. If an access or
   verification fails, remain on the BSP with IF clear and stop the boot path;
   never continue to an interrupt-enable stage. A successful report requires
   every discovered redirection entry on every registered IOAPIC to be masked.
6. Explicitly unmap the temporary active-root MMIO window after the discovery
   and masking pass. Complete the local invalidation, ownership release and
   post-unmap alias audit before reporting completion.

## Register layout references

- Intel® 64 and IA-32 Architectures Software Developer's Manual, Volume 3A,
  Order Number 253668-085US, October 2024, §12.4.8 and Figure 12-7: Local APIC
  Version register at xAPIC offset `0x30`; integrated APIC versions `0x10` to
  `0x15`; maximum LVT index and EOI-broadcast-suppression capability.
  https://cdrdv2-public.intel.com/835754/253668-sdm-vol-3a.pdf
- Intel® 82093AA I/O APIC, Order Number 290566-001, May 1996, §§3.2.1–3.2.2:
  ID register field and IOAPIC version `0x11` with maximum-redirection-entry
  field.
- Intel® 500 Series Chipset Family On-Package Platform Controller Hub,
  Datasheet Volume 2, Order Number 631120-002, §25.1.1–§25.1.2 and Table
  25-1: PCH ID bit 15 Scratchpad, Version bit 15 PRQ, Version `0x20`, default
  Version value `0x00770020`, and RTE119 at selector indices `0xFE–0xFF`.
  https://cdrdv2-public.intel.com/631120/631120-002.pdf


## Post-CI specification correction — Local APIC Max LVT width

GitHub Actions Run `49332299987` passed on source commit
`768681c438bfaab48c1ed0dd5b92ac0507c2ac93`, including the QEMU decoder
contract. A subsequent independent review of Intel SDM Vol. 3A §12.4.8,
Figure 12-7, found that the candidate decoder incorrectly treated bit 23 as
reserved and decoded Max LVT Entry as seven bits. The architectural field is
bits 23:16 (eight bits); EOI-broadcast suppression is bit 24, and bits 31:25
are reserved. The CI contract mirrored the same mistaken seven-bit
assumption, so its green result did not expose the defect.

The Gate A.1 acceptance is therefore withheld pending the exact-commit
correction and full CI rerun. The corrected decoder accepts bit 23 as part of
the field, supports the full 0..=255 encoded index (with a 16-bit count of
1..=256), and continues to reject bits 25..31. This correction remains
feature-gated and does not add hardware access or production storage.

The explicit IOAPIC version whitelist is a ZyrOS support policy, not a claim
that no other IOAPIC implementations exist. The 82093AA datasheet specifies
MRE `0x17` for its 24-entry table; Gate A.1 therefore requires exactly 23 for
version `0x11`. The PCH datasheet's MRE prose describes a wider range, but its
published 8-bit selector table ends at RTE119 (`0xFE`); ZyrOS intentionally
caps version `0x20` at 119 until a wider selector mechanism is documented. The
PCH-specific ID Scratchpad
and Version PRQ bits are captured as raw flags and are not modified or used to
change routing policy in Gate A.1. Unsupported versions fail closed. The 119
ceiling follows the concrete 8-bit selector table, which ends at RTE119 on
indices `0xFE–0xFF`; wider VER prose in older documentation is not used to
authorize selector truncation or wrap.

## Explicit non-goals

WP05 does not enable external routes, enable CPU interrupts, install IRQ
dispatch, send EOIs/IPIs, configure the APIC timer, program Local APIC LVT/SVR/
TPR/ICR, mask or reprogram the legacy PIC, start APs, enable SMP, enter x2APIC
mode, change IA32_APIC_BASE/IA32_PAT/MTRRs, activate a candidate CR3, or
activate a production device driver.

The Normal production boot remains interrupt-disabled and does not perform
APIC/IOAPIC volatile MMIO access. WP05's first implementation remains behind
an explicit QEMU validation feature until its own exact-commit CI acceptance.

## Acceptance criteria

1. Pure decoders and GSI interval arithmetic pass exhaustive boundary and
   malformed-input tests.
2. The active-root MMIO transaction passes QEMU mapping, permission,
   invalidation, rollback, teardown and post-unmap alias-audit tests.
3. The transaction proves BSP-only execution, IF clear, unchanged CR3/CR4 and
   no remote TLB assumptions.
4. The separately reviewed register-access phase reads and validates Local
   APIC Version plus every IOAPIC ID/Version without writing Local APIC state.
5. Every IOAPIC GSI interval is checked, inclusive and non-overlapping.
6. Every redirection entry is masked and read back; no entry is unmasked and
   no destination/vector is changed.
7. Any unsupported or incomplete condition fails closed; IF remains clear and
   no IRQ dispatch or route-enable path is reachable.
8. All eight applicable specialized QEMU profiles pass; Normal production
   boot remains unchanged and excludes the WP05 experiment.
9. Production ELF/BSS/heap and resource inventories are reported separately
   from validation-only workspaces. No workspace capacity is reduced without
   a separate worst-case proof.
10. Exact-commit CI passes the full repository, Rustfmt, dependency governance,
    Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO, resource
    inventory and all nine QEMU profiles.

## Gate A.2 review on 2026-12-18

Run `50282049498` verified commit `dd264d83d23cfc17300a5594dc1525e2b1d2c83c`.
Together with the controlled failure paths in ADR-056, this meets the
mapping lifecycle criteria for the tested q35 configuration.

| Criterion | Evidence and boundary |
|---|---|
| Ownership and topology | One BSP, no AP startup, four levels and IF clear. Two q35 pages and both guards have a fixed canonical window. The original inventory has 11 tables. |
| Mapping | Kernel checks fresh PAT, CPU state and target aliases. The stopped terminal guest retains three owned frames. A host walk from CR3 checks both guard positions, exact UC, 4 KiB supervisor RW/NX leaves, and unused entries. |
| Local invalidation | Four addresses per batch. The five cancellation profiles cover completed prefixes 0 through 4 independently after install and after unlink. No volatile access occurs. |
| Recovery | Five unlink cuts cover the two leaves and three parents. All eight regular experimental boots return to 11 tables with no target aliases. The owner keeps three tokens until final invalidation and a fresh absence audit. |
| Memory | All three tables are scrubbed and the free count returns to 16 in reclaiming profiles. Terminal inspection deliberately retains the frames. Production ELF matches Run 357. No permanent workspace was added. |

Only controlled pauses with known progress resume. Ambiguous failures
halt with ownership retained. There is no claim of arbitrary fault
recovery, SMP shootdown, other paging modes or production device support.
The new host replay is a follow-up check against the captured evidence.
It was run locally on Run 358 and passed CI in Run 359.

## Consequences

Gate A is accepted within this scope. WP05 remains open. The separate ADR-057 review for T006
covers how a verified mapping owner bounds a register accessor, how
cancellation and teardown exclude it, and how read errors lead to safe
cleanup. The rollback-only and terminal test paths must never expose a
usable device handle. No first volatile read or selector write is
approved by this decision. T007 remains downstream of T006.
