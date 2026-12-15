# ADR-049: WP05 Gate A.2.1 fixed active-root APIC window preflight

- **Status:** Gate A.2.1, A.2.2.1 and A.2.2.2-01 accepted in their QEMU-only scopes; Run `49611166261` validated four target-plus-guard INVLPG plans. A.2.2.2-02a exact path-model candidate is pending CI.
- **Date:** 2026-12-14
- **WBS:** `ZYR.02.01.02.001-WP05-A2.1`
- **Related:** ADR-045, ADR-047, ADR-048, ADR-054

## Exact-commit acceptance evidence — Run 49592809932

Run `49592809932` tested source commit
`1d5c093728f9d477a01f740ad494dfa809b77d2b`. Gate A.2.1's fixed window and
guard-page read-only preflight remained valid. Gate A.2.2.1's active-table
HHDM NX transaction and atomic A/D-preserving CAS path passed the complete
exact-commit CI and all nine QEMU profiles. The active APIC planner reported
two APIC pages, 11 active table frames, three missing intermediate tables,
three temporary frames zeroed/released, zero pre-existing APIC aliases, two
target-page TLB plans and PAT UC index 3. No APIC mapping PTE was published and
no APIC TLB invalidation or MMIO dereference occurred. A.2.2.1 is accepted as a
read-only plan plus NX prerequisite; A.2.2.2 remains a separate active-root
publication gate.

## Guard-plan acceptance — Run 49611166261

Exact source commit `7884c82c2aa1e131f5126c80fc27bf79eee622e1` passed the full
workflow. All 449 Python regressions, both Rustfmt workspaces, dependency
governance (86 packages, zero policy failures), Memory Core, Hosted Platform
(33 tests), both Clippy jobs, Kernel Release, ELF/W^X, both ISO builds and all
nine QEMU profiles passed. The active transaction marker appeared in all eight
specialized profiles and reported `pages=2`, `guard_pages=2` and `tlb_plans=4`.
No APIC PTE write, TLB invalidation or MMIO dereference occurred. A.2.2.2-01 is
accepted for its read-only planning scope only.

## Historical guard-plan candidate CI — Run 49606360378

Candidate commit `877a9d7` added read-only local INVLPG plans for the leading
guard, every target page and the trailing guard, and extended the QEMU marker
and host parser to require `guard_pages=2` and
`tlb_plans=page_count + guard_pages`. The run passed 449 Python regressions,
Project Metadata and Hosted Platform Rustfmt, but Kernel Rustfmt stopped on
one formatting-only condition in `active_apic_transaction.rs`. No dependency
audit, Rust build, Clippy, ELF/ISO or QEMU step ran. This is not acceptance of
A.2.2.2-01. The exact formatter correction is prepared for a new CI run.

## Context

WP05 Gate A.1 is accepted by exact-commit CI Run `49338123368` on source
commit `9106d521bcb634758a14c0f17290ef3313dfbbe9`. The corrected Local APIC
Max LVT decoder uses the complete eight-bit bits-23:16 field. All nine QEMU
profiles passed, and the APIC discovery contract marker appeared in all eight
specialized profiles while remaining absent from Normal Boot.

ADR-048 requires Gate A.2 to prove an active-root MMIO-window lifecycle and
local TLB invalidation before any volatile MMIO access. The existing
`PageTableInspector` is read-only; `DetachedPageTable` is deliberately detached;
and `tlb::execute_local` is local-CPU-only. The active-root mutation primitive
does not yet exist. Implementing it before reserving and validating a stable
virtual window would combine address-space selection, page-table mutation,
TLB behavior and rollback in one unreviewable change.

## Decision

Split Gate A.2 into three independently reviewable subphases: read-only preflight, active-root publication, and separately tested rollback/reclamation.

### Gate A.2.1 — read-only fixed-window preflight

1. Reserve the fixed 2 MiB-aligned supervisor virtual base
   `0xffff_fe00_0000_0000`. This is a kernel-half canonical address under both
   four-level and five-level paging. The candidate must prove the full interval
   is actually unmapped.
2. The window contains one Local APIC page plus up to eight IOAPIC pages
   (`MAX_APIC_MMIO_PAGES = 9`). A later subphase maps them contiguously in
   registry order. Keep one unmapped guard page before and after the window.
   The mapped interval is at most 36 KiB and remains within one 2 MiB leaf-table
   span because the base is 2 MiB aligned.
3. Preflight every page in the mapped interval and both guard pages with the
   current `PageTableInspector`. Any present translation, malformed walk,
   noncanonical address, page-count mismatch or arithmetic overflow fails
   closed. Do not split a pre-existing 1 GiB/2 MiB leaf.
4. Capture `TlbCpuState` before inspection using direct CR3/CR4 reads and
   CPUID-only feature queries. Require its root (CR3 bits 51:12) to match the
   inspector root and its paging-level count to match the inspector. Require
   IF=0. Re-capture after the walk and require exact CR3/CR4/feature-state
   equality. This snapshot must not read EFER or any MSR.
5. This subphase performs no allocation, no software page-table write, no
   TLB plan or invalidation, no CR3/CR4 write, no MSR access, no volatile MMIO
   access and no APIC/IOAPIC register access. The inspector reads table entries
   through HHDM; x86 hardware may set Accessed bits on the HHDM translations
   used for those reads. This hardware-managed effect is accepted by ADR-031
   and is not a software PTE write.
6. Compile and run only with `qemu-buddy-page-table-test`. Require the
   preflight marker in all eight specialized QEMU profiles and forbid it in
   Normal Boot.

### Gate A.2.2.2 — active-root mapping publication

A separate implementation and acceptance commit must:

1. Allocate at most `levels - 1` missing intermediate page-table frames from
   the existing 16-frame QEMU-only Buddy test zone. The contiguous window
   requires one leaf PT; the root is never replaced. Reuse present table
   branches only after validating their type and effective permissions.
2. Zero every newly allocated table frame before publishing any parent entry.
   Prove its HHDM alias is writable, supervisor-only and NX. Retain allocator
   ownership tokens through the later accepted teardown/reclamation proof.
3. Require the BSP xAPIC snapshot, a single-CPU QEMU topology, IF=0, a complete
   active page-table inventory, a fresh PAT snapshot, complete page-bound
   alias audits with zero pre-existing APIC aliases, and all target/guard
   translations still absent immediately before the first PTE write.
4. Map only 4 KiB exact-UC, writable, supervisor-only, NX leaves. Parent entries
   must be present, writable and supervisor-only; newly created parents are
   NX. Never set the global bit on the APIC leaves.
5. Build fresh `TlbInvalidationRequest::Page { include_global: true }` plans
   for every target page and both guard pages (`page_count + 2`); require
   `InvlpgCurrentPage` for each. The read-only A.2.2.2-01 refinement proves
   this bounded strategy before publication. Rebuild plans from the fresh
   CPU snapshot immediately before mutation; do not reuse stale plan objects.
6. Publish the complete, prebuilt table subtree using aligned atomic updates
   for active entries, preserving hardware-managed A/D bits. Execute local
   invalidations for target and guard pages before and after publication, then
   revalidate CR3/CR4/features and IF. No fallback that reloads CR3 or changes
   CR4 is accepted.
7. Verify each translation and a fresh physical-alias inventory without
   dereferencing any APIC virtual address. Confirm exact physical targets,
   4 KiB leaves, UC selector, effective RW/Supervisor/NX permissions and both
   unmapped guards. Re-inventory active table frames and aliases of new frames.
8. Preserve CR3/CR4, IF=0, BSP-only/no-online-AP execution and the Normal
   Boot path. No volatile APIC/IOAPIC access is allowed in Gate A.2.2.2.

### Gate A.2.2.3 — rollback, unmap and reclamation

This is a separate implementation and acceptance gate:

1. Add deterministic fault injection after partial parent/leaf publication and
   after partial local invalidation.
2. Roll back only transaction-owned entries, preserve A/D semantics, and
   revalidate IF, CR3, CR4, paging features and PAT.
3. Unmap target leaves; invalidate every target and both guard pages; verify
   target and guard absence and a fresh zero-alias audit.
4. Detach only transaction-owned empty intermediate tables, invalidate the
   complete affected window again, and only then return their frames to the
   issuing Buddy manager.
5. Prove exact Buddy ownership-token return and restoration of the expected
   zone accounting. If rollback or reachability cannot be proven, halt without
   reclaiming any possibly reachable frame.

## Resource constraints

- Reuse the existing 16-frame validation-only Buddy test zone; do not reduce
  the 65,536-slot Buddy free-block capacity or its 585-slot current margin.
- Add no permanent BSS, heap, static alias inventory or production dependency.
- Keep transaction records fixed-capacity and stack-local. Measure Stack
  high-water on all QEMU profiles; require at least 32 KiB minimum headroom.
- Report the production ELF separately from the validation ELF. Normal Boot
  must exclude the new module.

## Acceptance and non-goals

Gate A.2.1 acceptance requires all existing repository checks, Rustfmt,
dependency governance, Kernel/ELF/W^X/ISO/resource gates, all nine QEMU
profiles, the new preflight marker in all eight specialized profiles, and its
absence in Normal Boot. This accepts only read-only window preflight.

Run `49355523053` passed the full CI and all eight specialized markers. A
source audit then found that the previous `TlbCpuState::capture()` reached
`PagingCpuState::capture()` and executed `RDMSR` for EFER, contrary to items
4/5. The follow-up removes that unnecessary MSR read and narrows the serial
claim from `page_table_mutations=0` to `software_pte_writes=0`, consistent
with ADR-031's accepted hardware Accessed-bit behavior. Formal acceptance
requires a fresh exact-commit CI after these corrections.

Gate A.2.2.2 requires all eight specialized profiles to prove mapping,
permissions, target-plus-guard local invalidation, post-map alias absence and
CPU-state invariance. Gate A.2.2.3 separately proves partial-failure rollback,
unmap, empty-table reclamation, post-unmap alias absence and Buddy quiescence.

No volatile MMIO read/write, APIC register discovery, IOAPIC selector write,
redirection masking, external route enablement, CPU interrupt enablement,
IRQ dispatch, EOI, timer, IPI, SMP startup or Production CR3 activation is
authorized by either subphase. Gate B still requires a separate review of the
first volatile access.

## Consequences

The fixed window is reserved by architecture policy but is not assumed empty:
the exact active root must prove it. A2.1 is intentionally read-only and can
fail without changing machine state. A2.2 will own a narrowly scoped active
root transaction with bounded frames and local invalidation; it must not reuse
the detached WP04 API as if that API modified the active root.


## Exact-commit acceptance and next subgates (2026-12-14)

Gate A.2.1 is accepted by GitHub Actions Run `49361261614` on exact source
commit `9efdbee84a763d2a56fcccc6be3ec87cad03e063`. The no-MSR TLB snapshot
correction is present: CR3/CR4 are read directly and PCID/INVPCID are queried
through CPUID. The serial evidence is precisely named
`software_pte_writes=0`; it does not claim that hardware cannot update
Accessed bits on HHDM translations. All nine QEMU profiles passed, with the
active-window preflight marker in all eight specialized profiles and absent
from Normal Boot.

Gate A.2.2 is decomposed to keep each unsafe boundary independently reviewable:

### Gate A.2.2.1 — active transaction planning (current candidate)

- Re-inventory every active table frame and prove its HHDM alias is identity,
  writable, supervisor-only and NX before it is considered for mutation.
- Refresh IA32_PAT and all APIC page-bound alias audits; require zero
  pre-existing aliases of the Local APIC and every IOAPIC page.
- Walk the target parent path read-only. Reject large-page parents, malformed
  physical addresses, missing inventory records, non-writable/user parents,
  and non-present entries that contain software state. Verify every target
  leaf and both guards remain empty.
- Determine the exact missing table-frame count, bounded by `levels - 1`.
  Allocate only that many tokens from the existing 16-frame validation-only
  Buddy zone, verify exact RW/Supervisor/NX HHDM access, zero them and release
  them without publishing any APIC mapping PTE.
- Build all per-page `include_global=true` TLB plans before any future write;
  require `InvlpgCurrentPage` for every page. This subgate does not execute
  invalidations or write PTEs.
- Exact-commit CI is pending. The marker must appear in all eight specialized
  profiles and remain absent from Normal Boot. No production BSS or heap is
  permitted.

### Gate A.2.2.2 — active-root PTE publication and local invalidation

A later separate commit will zero and publish only transaction-owned
intermediate tables, publish exact-UC RW/Supervisor/NX 4 KiB APIC leaves,
execute the already-planned local INVLPG operations, and verify the resulting
translations and effective permissions. No APIC virtual address is dereferenced.

### Gate A.2.2.3 — rollback, unmap and reclamation

A later separate commit will inject failures after partial leaf publication
and partial invalidation, restore all leaves and transaction-owned parents,
re-invalidate affected pages, prove zero APIC aliases and exact restoration of
the original active-table inventory, and only then return the owned frames.
If restoration cannot be proven, execution halts without reclaiming referenced
frames.

Gate B remains separately blocked. No volatile APIC/IOAPIC register access,
interrupt enablement, external IRQ routing, SMP or Production CR3 activation is
included in A.2.2.1, A.2.2.2 or A.2.2.3.


### CI #304 formatting correction status (2026-12-14)

GitHub Actions Run `49375746117` tested `53a1673cf68545b7eda0f196a483847de3cdb75d` and stopped at the
Kernel Rustfmt check. The 424 Python regressions and Project Metadata passed;
Hosted Platform formatting passed. The Kernel formatter reported only
canonical formatting changes in `buddy_page_table.rs`,
`active_apic_transaction.rs` and `buddy_experiment.rs`.

No compilation, dependency audit, Clippy, ELF/W^X, ISO, resource or QEMU
acceptance gate ran. The A.2.2.1 implementation therefore remains a candidate,
not an accepted gate. The next commit applies only the exact formatter changes;
all A.2.2.1 acceptance criteria remain mandatory. A.2.2.2 must not begin until
a fresh exact-commit CI passes.
