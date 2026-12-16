# ADR-055: Offline APIC page-table subtree construction

- **Status:** Accepted — WP05 Gate A.2.2.2-02b; exact-commit CI Run `49718908271`, source commit `31239f9567c173fbb65660dafc5d5c9d4eb0c512`.
- **Date:** 2026-12-16
- **Scope:** QEMU-only construction and audit of a private APIC mapping suffix.
- **Related:** ADR-031, ADR-049, ADR-050, ADR-051, ADR-052, ADR-053, ADR-054.

## Context

ADR-053 defines the active-root APIC mapping publication boundary. ADR-054
records the exact target and guard paths, first missing parent, ordered missing
table levels, full paging state and current IA32_APIC_BASE. The accepted
A.2.2.2-02a plan is read-only; the next safe increment is to prove that the
private page-table suffix can be constructed and audited without making it
reachable from the active root.

The QEMU validation Buddy zone is deliberately bounded. Its frame tokens must
remain owned by the transaction while the private hierarchy is being written,
inspected and, on completion, cleared before they are returned to the allocator.

## Decision

1. Keep the implementation behind `qemu-buddy-page-table-test`. It is a
   single-BSP, IF=0 experiment and introduces no production mapping API.
2. After allocating the exact number of missing table frames, refresh the full
   active page-table inventory, HHDM permission audit, PAT snapshot, APIC
   physical-alias evidence, `PagingCpuState` and IA32_APIC_BASE snapshot.
   Reject any drift from the accepted 02a path plan.
3. Retain every exact Buddy ownership token for the complete offline build and
   audit. Require each token's HHDM mapping to be identity, writable,
   supervisor-only and NX. Reject duplicate tokens, active-table aliases,
   invalid physical addresses or nonzero table contents.
4. Construct the suffix in level order `L-1, L-2, ..., 1`, where `L` is the
   first missing parent level. Write intermediate child pointers only into the
   newly allocated offline frames. Never write the first missing parent entry
   in the active hierarchy.
5. Populate only the exact APIC resource leaves as 4 KiB mappings. Derive the
   PWT/PCD/PAT selector from the fresh PAT snapshot and require the selected
   entry to be UC. Leaf mappings are present, writable, supervisor-only,
   non-global and NX. Do not hardcode a PAT index.
6. Keep both guard leaves and all unrelated entries zero. Audit all 512 entries
   of every newly allocated table against the expected child link or APIC leaf.
   Re-run the full active plan after construction and require the active target
   and guard paths, PAT, APIC base and paging state to remain unchanged.
7. Clear every offline table frame before releasing any Buddy token, including
   when construction or audit fails. Release only after the active root has
   been proven not to reference the offline suffix and cleanup has succeeded.
8. Do not execute INVLPG, change CR3/CR4/EFER/PAT, write IA32_APIC_BASE, enable
   interrupts, dereference an APIC/IOAPIC virtual address or access a device
   register.

## Explicit non-goals

- No active-root parent or leaf PTE publication.
- No TLB invalidation or SMP shootdown.
- No APIC/IOAPIC volatile access, IRQ route, timer, IPI or AP startup.
- No production BSS, heap allocation, dynamic collection or capacity change.
- No Production CR3 activation or general supported-hardware claim.

## Acceptance

The exact pushed commit passed all repository regressions, Project Metadata,
both Rustfmt workspaces, dependency governance, Memory Core host/freestanding/
telemetry, Hosted Platform, both Clippy jobs, Kernel Release, ELF/W^X, both ISO
builds, resource reports and all nine QEMU profiles. The offline-subtree marker
must appear in all eight specialized profiles and remain absent from Normal
Boot. The QEMU parser must verify:

- frame count equals the exact missing-table count and each token is unique,
  Buddy-owned, zeroed, HHDM identity-mapped and RW/Supervisor/NX;
- intermediate links follow the recorded missing-level order;
- every target leaf is the expected physical APIC page with the fresh PAT UC
  selector, RW/Supervisor/NX and no global bit;
- both guard slots and all unrelated entries remain zero;
- the first missing parent and the complete active target/guard paths remain
  unchanged, with zero active-root PTE writes;
- every token is cleared and returned, and the Buddy zone returns to its
  expected free-frame accounting;
- no INVLPG or MMIO dereference occurs; Bootstrap Stack headroom remains at
  least 32 KiB; Production ELF and permanent BSS remain unchanged.

## Consequences

A.2.2.2-02b proves only the correctness and ownership lifecycle of an offline
APIC page-table suffix. It does not authorize publication. A.2.2.2-02c must
re-capture all relevant evidence immediately before the first active-root
mutation, then separately prove atomic publication, local invalidation and
translation permissions. Gate B remains blocked pending the complete Gate A
sequence and a separate first-volatile-access review.
