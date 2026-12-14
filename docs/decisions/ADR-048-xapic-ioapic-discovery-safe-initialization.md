# ADR-048: Staged xAPIC/IOAPIC discovery and fail-closed masking

- **Status:** Proposed — design only; no WP05 implementation or volatile MMIO access is accepted.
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

WP05 is split into two independently reviewable gates.

### Gate A — pure contracts and active-root mapping proof

1. Add pure, allocation-free decoders for the Local APIC Version register and
   IOAPIC ID/Version registers. Test all bitfields, reserved bits, unsupported
   versions and malformed values without touching hardware.
2. Derive each IOAPIC's inclusive GSI interval from the MADT GSI base and the
   zero-based maximum redirection-entry index. Use checked arithmetic and
   reject overflow or overlapping intervals.
3. Design and test a QEMU-only active-root MMIO-window transaction. It must:
   - reserve a fixed, canonical kernel virtual window and prove it is unmapped;
   - use the live resource registry, current active-table inventory, a fresh
     PAT snapshot and complete page-bound alias audits;
   - map only exact-UC, 4 KiB, writable, supervisor-only and NX leaves;
   - use allocator-owned page-table frames with bounded ownership and rollback;
   - publish PTEs and execute a planned local invalidation before any future
     volatile access; unmap, invalidate again, reclaim frames only after the
     invalidation and verify that the aliases are gone;
   - leave CR3 unchanged and add no permanent BSS or heap workspace.
4. The TLB executor is local-CPU-only. Gate A therefore requires an explicit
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
3. **GSI topology:** treat the Version register's maximum-redirection-entry
   field as a zero-based inclusive index. The GSI interval is
   `[gsi_base, gsi_base + max_redirection_entry]`. Use checked addition and
   reject overlap between IOAPIC intervals. The current supported index
   ceiling is 119: the 8-bit IOREGSEL map allocates two indices per 64-bit
   redirection entry beginning at `0x10`, with entry 119 occupying `0xFE-0xFF`.
   Reject larger values rather than truncate or wrap an index.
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
  Order Number 253668-085US, §12.4.8: Local APIC Version register at xAPIC
  offset `0x30`, read-only; version, maximum LVT entry and EOI-broadcast
  suppression fields.
- Intel® 500 Series Chipset Family PCH Datasheet, Volume 2, Document
  631120-002, §§25.1.1–25.1.3 and §§25.2.1–25.2.2: IOAPIC ID index `0x00`,
  Version index `0x01`, redirection entries beginning at index `0x10`, the
  indirect Index/Data window at physical offsets `0x00`/`0x10`, and the
  redirection mask bit.
- The Intel PCH register map lists RTE119 at selector indices `0xFE-0xFF`.
  The same datasheet's VER prose mentions a wider 0..239 range, but the
  concrete 8-bit IOREGSEL table only enumerates through RTE119. WP05 therefore
  adopts 119 as its conservative supported ceiling and rejects any larger
  reported index until a device-specific selector map proves otherwise.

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
3. The transaction proves BSP-only execution, IF clear, unchanged CR3 and no
   remote TLB assumptions.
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

## Consequences

WP04 remains accepted and unchanged. WP05 is a design candidate only. No
active-root MMIO mapper, volatile accessor, IOAPIC mask write or Local APIC
register access is introduced by this ADR. The first volatile access requires
the Gate A evidence and a separate implementation review.
