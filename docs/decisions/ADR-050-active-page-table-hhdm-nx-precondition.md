# ADR-050: Active page-table HHDM aliases must be non-executable before PTE publication

- **Status:** Accepted for the bounded QEMU-only WP05 A.2.2.1 prerequisite after exact-commit CI Run `49592809932`.
- **Date:** 2026-12-15
- **Scope:** WP05 Gate A.2.2.1 and A.2.2.2.

## Exact-commit acceptance evidence

Run `49592809932` tested source commit
`1d5c093728f9d477a01f740ad494dfa809b77d2b`. The complete CI passed, including
both Rustfmt workspaces, Kernel Release, ELF/W^X, both ISOs and all nine QEMU
profiles. The active-table NX transaction hardened all 11 inventoried active
table frames. Its dedicated rollback profile restored all 11 PTEs after the
five-invalidation fault injection and verified the original alias audit.
Bootstrap Stack minimum headroom was 41,544 B. The Production ELF is byte-
identical to the CI #313 baseline. This accepts the NX precondition only for
the existing single-BSP, interrupt-disabled QEMU validation path.

## Context

CI Run `49393894924` passed repository tests, both Rustfmt workspaces, dependency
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
inventory. CI Run `49393894924` completed the per-frame inventory: ten active
frames, ten HHDM aliases, all 4 KiB, all RW/Supervisor/executable, with no
non-HHDM executable or large executable alias reported. All ten PTEs reside in
leaf table `0x0ff75000` at distinct indices `371, 372, 373, 374, 375, 376, 378,
379, 380, 381`; index 373 is the table's self-HHDM mapping. The topology
report's duplicate-slot field is scoped to aliases within one frame; the new
NX candidate separately checks uniqueness across all target frames. The
existing Buddy HHDM NX transaction hardens only its dedicated 16-frame test
zone; it does not establish NX for every active page-table frame.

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
8. Apply the separate transactional policy in ADR-051 before A.2.2.1 can be
   accepted; the transaction candidate is QEMU-validation-only and does not
   authorize APIC PTE publication or volatile MMIO access.

## Consequences

The complete topology is now known for the current QEMU boot root. A.2.2.1
remains blocked until the ADR-051 NX transaction candidate passes exact-commit
CI, including partial-invalidation rollback, post-transition alias audit and
stack-budget checks. A.2.2.2 PTE publication and Gate B volatile access cannot
begin before that proof. Production CR3, IRQ routing, timers and SMP remain
NO-GO.
