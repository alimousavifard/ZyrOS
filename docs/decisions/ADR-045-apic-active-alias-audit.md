# ADR-045: Complete Active-Root Alias Audit for APIC Resources

- **Status:** Accepted — exact-commit CI Run `49262902548` on `2c0d2572b37373f5941bac6a5b6c76935d516908`.
- **Date:** 2026-12-14
- **WBS:** `ZYR.02.01.02.001-WP02`
- **Related:** ADR-024, ADR-034, ADR-043, ADR-044

## Context

ADR-044 accepts a bounded candidate registry for the Local APIC and IOAPIC
physical pages. The registry is descriptive only. Before any detached UC
mapping can be constructed, every active virtual alias of each physical page
must be discovered and reconciled against the current IA32_PAT layout.

The kernel already provides:
- `PageTableInspector::inventory_table_frames` for a bounded inventory of
  every table page reachable from the active root;
- `PageTableInspector::collect_physical_aliases` for complete leaf-mapping
  collection over one page-aligned physical interval;
- explicit `PhysicalAliasStorageFull` failure when caller storage is too small;
- `PatSnapshot::audit_mmio_page_aliases` for exact-UC, supervisor-only and NX
  policy plus a PAT-snapshot-bound `MmioAliasAudit` token.

## Decision

Implement `ApicResourceRegistry::audit_active_aliases` using those existing
primitives. The caller must first provide the complete active table-frame
inventory for the inspector's root. The audit checks that the inventory is
nonempty and that its root address and level match the inspector.

For each resource page:
1. Collect every active-root leaf mapping overlapping exactly that 4 KiB
   physical page.
2. Treat any collector error, including capacity exhaustion, as incomplete.
   Never pass a written prefix to the PAT auditor.
3. Reconcile the complete alias slice against one immutable `PatSnapshot`.
4. Accept only exact UC aliases that are supervisor-only and NX.
5. Retain one physical-page-bound `MmioAliasAudit` token per resource page.
6. Return the complete `ApicAliasAuditSet` only after every APIC page succeeds.
   Any page failure drops all partial tokens.

An empty alias list is valid only when the full active-root traversal completed
successfully. It yields a PAT-bound token for the page; it does not imply that
the device is mapped or safe to dereference.

## Bounded storage and resource policy

- Alias storage is a fixed 32-record array in a non-inlined stack frame.
- The same array is reused sequentially for the Local APIC and each IOAPIC.
- No permanent BSS workspace, heap allocation or new global mutable state is
  introduced.
- Capacity exhaustion fails closed and returns no audit set.
- The actual byte cost is reported using `size_of_val` and the target record
  size; QEMU Stack high-water must remain within the existing 64 KiB budget.
- If real platforms exceed 32 aliases for a page, the safe outcome is an
  unavailable audit. Capacity can be raised only with measured Stack evidence
  and regression tests.

## Failure behavior

The audit returns no token when:
- the active table inventory is absent or does not match the inspected root;
- alias storage is empty or the collector reports capacity exhaustion;
- the page-table walk reports malformed entries or address overflow;
- PAT is unsupported or has no exact UC selector;
- any overlapping alias is non-UC, executable or user-accessible.

These failures keep APIC mapping unavailable but do not halt otherwise-valid
normal boot. No partial token set is exposed.

## Explicit non-goals

WP02 does not read IA32_APIC_BASE, map MMIO, touch APIC/IOAPIC registers,
change page tables, change CR3, invalidate TLB entries, mask PIC/LINT, install
IRQ dispatch, enable IF, read timers, start APs or activate production drivers.
The audit token authorizes only the later detached mapping API for the exact
physical page and matching PAT snapshot.

## Acceptance criteria

1. Active table-frame inventory is complete and precedes alias collection.
2. The Local APIC and every IOAPIC page are collected independently.
3. Collector capacity exhaustion is distinguishable and fails closed.
4. Empty complete alias sets are accepted; truncated or failed sets are not.
5. Exact UC supervisor/NX aliases are accepted.
6. Write-back, executable, user-accessible and malformed aliases are rejected.
7. Returned tokens bind each physical page to one raw PAT snapshot.
8. QEMU normal boot reports each page's alias count, UC selector and storage
   capacity; all existing QEMU profiles pass.
9. Stack high-water and target-sized alias workspace are reported.
10. No MMIO, APIC register, page-table, CR3 or interrupt side effect occurs.

## Acceptance evidence

Exact-commit CI Run `49262902548` passed 391 Python regressions, both Rustfmt
workspaces, dependency governance (86 packages; zero policy failures), Memory
Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO, resource inventory
and all nine QEMU profiles. Normal QEMU reported complete empty alias sets for
the Local APIC and IOAPIC pages, UC selector 3, 32 records per page and 1,792
bytes of sequential stack storage. Bootstrap Stack high-water remained 23,736
bytes with 41,544 bytes of minimum observed headroom.

## Follow-on

WP03 separately captures and reconciles IA32_APIC_BASE mode. WP04 must repeat
the alias audit immediately before constructing a detached candidate-root UC
mapping and must verify translation, rollback and TLB behavior. No audit token
from an earlier boot phase may be treated as indefinitely valid.
