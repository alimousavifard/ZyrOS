# ADR-047: Detached test-only APIC UC mapping transaction

- **Status:** Accepted — exact-commit CI Run `49309782137`; source commit `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`.
- **Date:** 2026-12-14
- **WBS:** `ZYR.02.01.02.001-WP04`
- **Related:** ADR-034, ADR-043, ADR-044, ADR-045, ADR-046

## Context

WP01 provides a bounded MADT-derived APIC resource registry. WP02 provides
complete active-root alias inventories and page-bound `MmioAliasAudit` tokens
tied to one read-only PAT snapshot. WP03 captures the BSP's read-only
`IA32_APIC_BASE` state and reconciles the physical base with MADT. Exact-commit
CI Run `49281404088` accepted WP03 on source commit
`e1b0646aa23f17ea579a9b8846f863e4a100e74b`.

The existing `DetachedPageTable::map_mmio_4k` API already encodes a 4 KiB
supervisor-only, NX MMIO leaf using the audited exact-UC PAT selector. Earlier
QEMU coverage exercised this API with a synthetic fixture token. WP04 replaces
that APIC-specific synthetic use with the actual Local APIC and IOAPIC
resources, live alias tokens and accepted xAPIC mode snapshot.

## Decision

Add a QEMU-only `interrupts::apic_mapping` boundary that composes:
- an enabled `ApicBaseMode::XApic` snapshot from the BSP;
- the validated `ApicResourceRegistry`;
- a complete `ApicAliasAuditSet` whose per-page tokens match each resource;
- one PAT snapshot whose exact UC selector matches every token.

The evidence constructor rejects Disabled and x2APIC modes, a missing
snapshot, a non-BSP snapshot, Local APIC/MADT disagreement, IOAPIC count
mismatch, missing page tokens, token/resource mismatch, PAT snapshot mismatch
and a PAT layout without an exact UC entry.

The QEMU-only experiment runs after the existing Buddy HHDM NX transaction:
1. Re-inventories the now-current active
   page-table frames, captures a fresh IA32_PAT snapshot and recollects every
   Local APIC/IOAPIC physical alias immediately before mapping.
2. Confirms the candidate root is nonzero, empty and physically distinct from
   the active root.
3. Maps the Local APIC and each IOAPIC page using the existing
   `DetachedPageTable::map_mmio_4k` API and the matching token/PAT snapshot.
4. Verifies each translation's exact physical address, 4 KiB page size,
   selected UC PAT index, writable permission, supervisor-only access and NX.
5. Attempts a duplicate leaf mapping and requires `EntryAlreadyOccupied`
   without damaging the original translation.
6. Rolls back the mapped prefix, verifies translations are absent and requires
   `validate_empty_workspace`.
7. Maps the complete resource set, verifies every translation, unmaps all
   pages in reverse order, and again requires an empty workspace.

The module is compiled only with `qemu-buddy-page-table-test`. The fresh
alias audit uses a fixed 32-record (1,792-byte) stack workspace and the
existing active-table inventory storage. The mapping experiment reuses the
reserved Buddy page-table frame pool and adds no permanent BSS or heap
allocation. The Normal Boot profile intentionally omits the Buddy experiment;
the detached APIC mapping is required in the eight applicable specialized
Buddy-validation profiles.

## TLB and activation boundary

The candidate root is never loaded into CR3. Consequently the APIC candidate
translations cannot be cached by the active processor, and this detached
experiment performs **zero TLB invalidations**. It proves detached PTE
construction, translation, rollback and teardown only. It does not prove an
active-root invalidation protocol or authorize Production CR3 activation.

Any future active-root APIC mapping must separately define and test the
required local/remote TLB invalidation, synchronization, cache policy and
rollback protocol before activation.

## Explicit non-goals

WP04 does not:
- dereference a mapped APIC/IOAPIC virtual address;
- perform volatile MMIO reads or writes;
- read or write Local APIC or IOAPIC registers;
- execute WRMSR or change IA32_APIC_BASE / IA32_PAT / MTRRs;
- mutate the active root as part of the APIC mapping substep, write CR3,
  execute INVLPG or enable interrupts;
- mask PIC/LINT, discover IOAPIC redirection counts, route external IRQs,
  read timers, install IRQ dispatch, start APs or activate drivers.

## Acceptance criteria

1. After the existing HHDM NX transaction, the active page-table frame
   inventory, IA32_PAT snapshot and complete APIC-page alias audit are refreshed
   immediately before the detached mapping transaction.
2. Evidence construction accepts only enabled xAPIC mode and matching BSP,
   MADT resource, page-bound alias tokens and one PAT snapshot.
3. Disabled/x2APIC modes and all incomplete/mismatched evidence fail closed.
4. Every Local APIC/IOAPIC resource page maps only through `map_mmio_4k`.
5. Every translation matches the resource physical page, 4 KiB size, exact UC
   selector, writable, supervisor-only and NX policy.
6. Duplicate-map rejection preserves the original mapping and rollback
   restores an empty detached workspace.
7. Full map/translate/unmap lifecycle completes and the workspace is empty.
8. Candidate root differs from the active root; the APIC mapping substep makes
   no CR3 write and performs zero TLB invalidations.
9. All eight applicable Buddy-validation QEMU profiles pass and report the
   detached APIC mapping result; the Normal Boot profile intentionally omits
   this experiment.
10. No permanent BSS or heap workspace is added; production ELF inventory and
    default Normal Boot remain unchanged.
11. Exact-commit CI passes Python, Rustfmt, dependency governance, Memory Core,
    Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO, resource inventory
    and all nine QEMU profiles.

## Acceptance evidence

Accepted by exact-commit GitHub Actions Run `49309782137` on source commit
`91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`.

- 403 repository Python regressions passed; Project Metadata passed.
- Both Rustfmt workspaces passed.
- Dependency governance audited 86 packages with zero policy failures.
- Host Memory Core: 89 tests plus one compile-fail documentation test passed.
- QEMU telemetry Memory Core: 90 tests plus one compile-fail documentation test passed.
- Hosted Platform: 33 tests passed; both Clippy jobs passed.
- Kernel Release, ELF inspection, W^X validation and both ISO builds passed.
- All nine QEMU profiles passed. The detached APIC mapping marker passed in
  all eight applicable specialized profiles; Normal intentionally omits the
  Buddy/APIC experiment.
- Every specialized profile reported two pages mapped/unmapped, duplicate
  rejection and rollback verified, a detached root, ten active table frames,
  zero alias records, 1,792 bytes of temporary alias storage, UC selector 3,
  a fresh alias audit and zero TLB invalidations.
- Production ELF remained 480,328 bytes with a 1,807,775-byte PT_LOAD memory
  union and 1,425,408 bytes of allocated NOBITS. No permanent APIC BSS or
  heap workspace was added.

This acceptance proves the QEMU-only detached construction/translation/rollback/
teardown boundary. It does not prove active-root mapping or volatile register
access and does not authorize Production CR3 activation.

## Follow-on

WP05 is now tracked by proposed ADR-048. It requires a separately accepted
active-root UC mapping and local TLB-invalidation protocol before any volatile
APIC/IOAPIC register access. External IOAPIC routes must remain masked and
Normal Boot must remain interrupt-disabled. x2APIC requires a separate
MSR-register backend and must not use this xAPIC MMIO path.
