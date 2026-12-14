# ADR-050: Active page-table HHDM aliases must be non-executable before PTE publication

- **Status:** Proposed — CI #307 confirmed ten executable active-table HHDM aliases; the first is the active CR3 root via a 4 KiB HHDM leaf. Complete all-alias topology is the next read-only gate.
- **Date:** 2026-12-15
- **Scope:** WP05 Gate A.2.2.1 and A.2.2.2.

## Context

CI Run `49388657701` passed repository tests, both Rustfmt workspaces, dependency
governance, Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO
generation and Normal QEMU boot. The exception-test QEMU profile reached the
Buddy-backed page-table experiment and failed closed with:

`active page-table HHDM alias is executable`

The active APIC transaction planner inventories the active page-table frames
and checks each HHDM translation for physical identity, writable permission,
supervisor-only permission and NX. CI Run `49388657701` emitted the diagnostic
`count=10`, with the first executable HHDM alias at physical frame
`0x0ff7d000` / virtual address `0xffff80000ff7d000` and a 4 KiB leaf. This
matches the active CR3 root. The count is the number of executable HHDM
translations observed by the planner; it is not yet a complete physical-alias
inventory. The existing Buddy HHDM NX transaction hardens only its dedicated
16-frame test zone; it does not establish NX for every active page-table frame.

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
6. Before mutation, enumerate every physical alias for every active table
   frame, including leaf size, PTE storage frame/slot, effective permissions
   and shared-slot duplicates. An incomplete inventory is a hard failure.
7. Keep the topology diagnostic read-only. No active PTE write, TLB operation,
   MMIO access, interrupt enablement or production behavior is authorized by it.

## Consequences

A.2.2.1 remains blocked until the complete alias topology is known and the
HHDM NX prerequisite is implemented and verified. A.2.2.2 PTE publication and Gate B volatile access cannot begin before
that proof. Production CR3, IRQ routing, timers and SMP remain NO-GO.
