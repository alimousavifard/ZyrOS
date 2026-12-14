# ADR-050: Active page-table HHDM aliases must be non-executable before PTE publication

- **Status:** Proposed — CI #305 found an executable active-table HHDM alias; diagnostic follow-up pending.
- **Date:** 2026-12-14
- **Scope:** WP05 Gate A.2.2.1 and A.2.2.2.

## Context

CI Run `49380721638` passed repository tests, both Rustfmt workspaces, dependency
governance, Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO
generation and Normal QEMU boot. The exception-test QEMU profile reached the
Buddy-backed page-table experiment and failed closed with:

`active page-table HHDM alias is executable`

The active APIC transaction planner inventories the active page-table frames
and checks each HHDM translation for physical identity, writable permission,
supervisor-only permission and NX. The existing Buddy HHDM NX transaction
hardens only its dedicated 16-frame test zone; it does not establish NX for
every active page-table frame.

## Decision

1. Do not weaken `audit_active_table_hhdm` or treat an executable alias as
   acceptable for PTE publication.
2. Before any active PTE write, every active table frame that may be accessed
   for mutation must have an identity-preserving RW/Supervisor/NX HHDM alias.
3. Inventory all physical aliases of each affected frame. A second executable
   alias is a blocker even if the HHDM alias itself is NX.
4. Record the translation leaf size. For 4 KiB leaves, use exact per-entry
   NX transactions. For large leaves, either audit and prove the entire
   physical range is non-executable before changing the shared leaf, or split
   the large mapping with a separately reviewed transaction that preserves all
   original attributes and aliases.
5. Pre-plan local invalidations, revalidate CPU and PTE snapshots before the
   first write, rollback partial changes, invalidate restored translations,
   and verify the complete post-transition alias inventory.
6. Keep the diagnostic change read-only. No active PTE write, TLB operation,
   MMIO access, interrupt enablement or production behavior is authorized by it.

## Consequences

A.2.2.1 remains blocked until the HHDM NX prerequisite is implemented and
verified. A.2.2.2 PTE publication and Gate B volatile access cannot begin before
that proof. Production CR3, IRQ routing, timers and SMP remain NO-GO.
