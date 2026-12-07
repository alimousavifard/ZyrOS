# ADR-024: Complete active physical-alias inventory before HHDM NX mutation

- Status: Accepted
- Date: 2026-12-07
- Accepted baseline: CI #134, commit `73cd3bf643390d08d6d750aa0f659902dd70dce`
- Related: ADR-022 HHDM alias W^X remediation sequence; ADR-023 HHDM NX transition preflight

## Context

The C1.3.1 preflight proves the expected 16-page HHDM mapping geometry, NXE
availability, disabled maskable interrupts, and one local global-safe TLB
invalidation plan per HHDM page. It does not prove that the HHDM and kernel-image
mappings are the only active aliases of the target physical frames. It also
does not prove that the page-table pages containing executable leaf entries
are writable through a validated mapping.

Changing only the known HHDM PTEs before those facts are established could
leave another executable alias active or fail after a partial page-table
update.

## Decision for C1.3.2

Add a read-only active page-table walker that collects every leaf mapping whose
physical extent overlaps a page-aligned target range. Each record includes:

- the virtual and physical leaf bases;
- the leaf size and effective permissions;
- the physical page containing the leaf entry;
- the leaf-entry index and exact raw entry value.

For the dedicated 16-frame Buddy test zone, the boot experiment must prove:

1. Every physical frame has active alias coverage.
2. Every frame is covered by both its expected kernel-image and HHDM aliases.
3. No alias is user-accessible.
4. Every executable alias is a 4 KiB leaf; executable large leaves are rejected
   until a separately reviewed split operation exists.
5. The page-table page containing each executable leaf is reachable through a
   writable, supervisor HHDM mapping and maps back to the expected physical
   frame.
6. No executable leaf-table slot is reached through multiple virtual paths;
   shared-slot mutation requires a separate transaction representation.
7. The fixed alias workspace is complete; capacity exhaustion is a hard
   preflight failure, never a truncated inventory.

The QEMU report emits the total alias-entry count, HHDM and kernel-image page
coverage, executable and W+X leaf counts, and the number of distinct writable
leaf-table pages.

## Explicit non-goals

- Do not write active page-table entries.
- Do not execute INVLPG or INVPCID.
- Do not change CR3, PCID, PGE, or NXE state.
- Do not claim W^X remediation.
- Do not claim SMP safety or remote TLB shootdown.
- Do not activate the detached candidate address space.

## Follow-up requirements

The next mutation phase must precompute every PTE update and TLB invalidation,
revalidate exact raw PTE values immediately before the first write, change only
the NX bit, invalidate every affected virtual alias, verify all aliases, and
restore exact original entries plus invalidations on any recoverable failure.
If rollback cannot be proven complete, the kernel must fail-stop. Production
CR3 activation remains NO-GO until its independent gates pass.

## Acceptance criteria

- The complete active hierarchy is traversed in both four- and five-level modes.
- Large leaves and shared table paths are represented correctly or rejected
  explicitly when unsupported.
- The 16-page QEMU test zone reports complete HHDM and kernel-image coverage.
- Every executable leaf's containing table page passes the writable supervisor
  HHDM identity check.
- The metadata checker and QEMU gate require the alias-inventory report.
- The existing `mutation=deferred` status remains explicit.


## Acceptance evidence

CI #134 passed for commit `73cd3bf643390d08d6d750aa0f659902dd70dce`.
The QEMU diagnostics reported 32 active alias records: 16 HHDM pages and
16 kernel-image pages, with 16 executable/W+X entries and one distinct
writable leaf-table page. The complete inventory and NX preflight passed in
Normal, Exception, IST and CR3-rollback profiles. Active PTE mutation remained
deferred in this accepted inventory-only stage.

## Follow-up

The next candidate is governed by ADR-025. Acceptance of this inventory does
not itself authorize broad HHDM permission changes, CR3 activation, or SMP
TLB shootdown claims.
