# ADR-023: HHDM NX transition preflight

- Status: Proposed
- Date: 2026-12-06
- Accepted baseline: CI #132, commit `970bbff19832a6665185a816dd53c0ed88887172`
- Related: ADR-022 HHDM alias W^X remediation sequence

## Context

CI #132 reports 16 distinct 4 KiB active HHDM leaves covering 64 KiB:
physical base `0xFE90000`, virtual base `0xFFFF80000FE90000`.
The effective permissions are writable, supervisor-only and executable.

## Decision

Before modifying any active PTE, the kernel must prove all preconditions for
an NX-only transition. C1.3.1 performs a read-only preflight:

1. CPU NX capability exists and `EFER.NXE` is enabled.
2. Maskable interrupts are disabled.
3. The active translation of each page preserves the expected physical
   identity, is exactly 4 KiB, and has the expected current RW/supervisor/X
   permissions.
4. The TLB planner can construct a local invalidation for every page using
   the current PCID and including global translations.
5. The preflight covers all 16 pages.

The serial record reports the number of pages and plans, NXE state,
interrupt state, and explicitly states `mutation=deferred`.

## Non-goals

- Do not write active PTEs in this phase.
- Do not execute INVLPG or INVPCID in this phase.
- Do not switch CR3.
- Do not claim W^X remediation.
- Do not claim SMP safety; the TLB planner is local to the current logical CPU.
- Do not infer that the two known aliases exhaust every possible alias without
  a complete active mapping inventory.

## Follow-up requirements

The actual transition phase must:
- inventory all aliases of the physical frames, including kernel-image,
  HHDM, and any other active virtual mappings;
- validate that all affected leaves are 4 KiB and identify their owning
  page-table frames;
- ensure the page-table pages are writable through a verified alias;
- precompute all TLB invalidation plans before the first PTE write;
- save exact original PTE values;
- set NX without changing Present, Writable, User, Global, cache, or address
  bits;
- publish each PTE update and invalidate all affected translations;
- verify the effective mapping permissions by walking the active tables;
- roll back every changed PTE if any step fails, invalidate again, and
  fail-stop if rollback cannot be proven complete;
- keep production CR3 activation NO-GO until its independent gates pass.

## Acceptance for C1.3.1

- host tests and freestanding checks pass;
- Kernel and ELF build pass;
- all QEMU profiles pass;
- preflight reports `pages=16`, `tlb_plans=16`, `nxe=1`,
  `interrupts_disabled=1`, `mutation=deferred`;
- the existing RWX count remains visible and is not falsely reported as fixed.
