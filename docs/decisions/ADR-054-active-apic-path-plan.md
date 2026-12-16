# ADR-054: Read-only active APIC page-table path and CPU-state model

- **Status:** Accepted — WP05 Gate A.2.2.2-02a; exact-commit CI Run `49631331514`.
- **Date:** 2026-12-16
- **Scope:** QEMU-only read-only exact-path and CPU-state planning for the active-root APIC mapping transaction.
- **Related:** ADR-031, ADR-049, ADR-050, ADR-051, ADR-052, ADR-053, ADR-055.

## Context

The accepted A.2.2.2-01 gate plans local `INVLPG` for every APIC target page
and both guard pages. It does not publish any PTE. The previous active
transaction planner calculated only the number of missing intermediate table
frames. A later active-root publisher also needs the exact first missing
parent slot, its level and index, the path entries already observed, and the
level sequence of the private page-table suffix.

The mapping boundary additionally requires a complete CPU paging-state
snapshot, including CR0.WP and EFER.NXE, plus a fresh read of IA32_APIC_BASE.
The TLB-only `TlbCpuState` intentionally omits CR0 and EFER; it remains the
correct separate input for local invalidation planning.

## Decision

1. Keep this phase under `qemu-buddy-page-table-test`. It is read-only and
   single-BSP, IF=0. Do not add a production mapping API.
2. Capture `PagingCpuState` before inspection and require its existing
   validation contract: protected mode, paging, CR0.WP, CR4.PAE, EFER.LMA,
   EFER.NXE and supported physical-address width. Require its active root,
   paging levels and physical width to match the `PageTableInspector`.
3. Independently capture `TlbCpuState` for `include_global=true` local
   `InvlpgCurrentPage` plans. Do not conflate the two snapshots: the TLB
   snapshot is not an NXE proof.
4. Re-read IA32_APIC_BASE using the candidate's retained BSP CPUID features,
   current physical-address width and MADT Local APIC address. Require the
   complete current snapshot to equal the validated candidate before and after
   path inspection. This is a read-only MSR access; no APIC MMIO address is
   dereferenced and no MSR is written.
5. Model each virtual path with fixed-capacity storage for at most four parent
   slots (five-level paging). Each parent-slot record stores its table physical
   address, architectural table level, entry index and exact raw entry value.
   The path plan also stores the first missing level, ordered missing child
   table levels, final leaf-table physical address when present and leaf index.
6. For the target base, walk from the active root down to the first missing
   parent or the leaf PT. Every present parent must be present, writable,
   supervisor-only, non-large, physically valid and refer to a frame in the
   complete active-table inventory. A non-present parent is accepted only
   when its complete raw entry is exactly zero.
7. If the target path is missing at level `L`, the exact private suffix is
   `L-1, L-2, ..., 1`, and the required frame count is `L-1`. Record the
   physical address and index of the first missing parent slot. The diagnostic
   missing-level mask uses bit `N` to represent a missing child table at level
   `N`; the first missing parent level itself is not included. Do not allocate
   or zero frames in this phase.
8. The 2 MiB-aligned window keeps every APIC target page and the trailing guard
   in the same final-level table. If that table exists, prove every target leaf
   and the trailing-guard leaf is exactly zero. Inspect the leading guard's
   preceding 2 MiB path independently; if its leaf table exists, its leaf slot
   must also be exactly zero. A missing guard path remains missing and does not
   create an allocation requirement.
9. Revalidate PAT, `TlbCpuState`, full `PagingCpuState`, IF and IA32_APIC_BASE
   after the walk. Any drift fails closed.
10. Extend the QEMU serial marker with the exact target/guard path summary:
    paging-level count, path-entry counts, first missing levels, missing-level
    masks, first missing
    parent physical addresses/indices, leaf-table-presence flags, leaf indices,
    NXE verification and APIC-base verification.

## Explicit non-goals

- No software PTE write or atomic PTE update.
- No Buddy allocation, frame zeroing, frame release or ownership-token change.
- No execution of INVLPG or any other TLB invalidation.
- No CR3/CR4 write, PAT write, EFER write or IA32_APIC_BASE write.
- No volatile APIC/IOAPIC access, device-page dereference, IRQ route or
  interrupt enablement.
- No production BSS, heap allocation, `Vec`, or production-code-path change.

## Acceptance

The exact pushed commit must pass all repository regressions, Project Metadata,
both Rustfmt workspaces, dependency governance, Memory Core host/freestanding/
telemetry, Hosted Platform, both Clippy jobs, Kernel Release, ELF/W^X, both ISO
builds, resource reports and all nine QEMU profiles. The enhanced active-path
marker must appear in all eight specialized profiles and remain absent from
Normal Boot. The QEMU parser must verify:

- target and both guard paths are structurally described and path-entry counts
  agree with the captured four- or five-level paging mode;
- target leaf indices begin at zero, end at `page_count - 1`, and the trailing
  guard index equals `page_count`;
- the leading guard leaf index is 511 for the 2 MiB-aligned window;
- if target tables are missing, the first missing level and suffix count agree,
  the first missing parent is identified, and no leaf table is claimed present;
- if the target path is complete, no missing level is reported, the missing-
  parent sentinel is canonical and the leaf table is present;
- the leading-guard missing-level mask and missing-parent sentinel agree with
  whether its leaf table is present;
- full paging state, NXE and IA32_APIC_BASE are revalidated;
- `software_pte_writes=0`, `tlb_invalidations=0`, and no MMIO access occurred;
- minimum Bootstrap Stack headroom remains at least 32 KiB and Production ELF
  and permanent BSS remain unchanged.

## Consequences

A.2.2.2-02a is accepted by exact-commit CI Run `49631331514` for its
read-only scope. It turns the count-only preflight into an exact, bounded path
model and proves the full paging/NXE and IA32_APIC_BASE invariants. It is
diagnostic evidence, not a reusable mutation token.

A.2.2.2-02b is separately specified by ADR-055. It may build only the private
suffix in Buddy-owned offline frames and must retain the exact ownership
tokens until the subtree has been audited and cleared. A.2.2.2-02c must capture
fresh CPU/PAT/APIC-base/alias evidence again immediately before any active PTE
publication.
