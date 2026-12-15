# ADR-053: Transactional publication of active-root APIC UC mappings

- **Status:** Proposed — design for WP05 Gate A.2.2.2; ADR-053 design passed Run `49601175481`; guard-plan subgate A.2.2.2-01 accepted by Run `49611166261`; exact read-only path-model subgate A.2.2.2-02a is pending CI; no active APIC mapping PTE has been published.
- **Date:** 2026-12-15
- **Scope:** QEMU-only active-root mapping of the Local APIC and discovered IOAPIC pages into the reserved supervisor window.
- **Related:** ADR-043, ADR-047, ADR-049, ADR-050, ADR-051, ADR-052, ADR-054.

## Accepted predecessor evidence

Exact-commit CI Run `49592809932` tested source commit
`1d5c093728f9d477a01f740ad494dfa809b77d2b`. WP05 Gate A.2.2.1 passed the
atomic A/D-preserving NX transaction, its deterministic publication/rollback
probe, the five-invalidation rollback, all nine QEMU profiles, Production
ELF invariance and the 32 KiB Stack reserve.

The read-only active APIC planner reported two target pages, 11 active table
frames, three missing intermediate tables, three temporary frames zeroed and
released, zero pre-existing APIC aliases, two target-page TLB plans and PAT UC
index 3. It did not publish an APIC mapping PTE, execute a TLB invalidation or
dereference an MMIO address. The next stage must not treat that plan report as
a retained transaction: it must refresh all evidence and rebuild every plan
immediately before mutation.

## Documentation commit validation — Run 49601175481

The ADR-053 design commit was recorded as exact source commit
`109932d1d076b2a079919fe9a1eda6a99fd664c7` and passed GitHub Actions Run
`49601175481`: 448 Python regressions, Project Metadata, both Rustfmt
workspaces, 86-package dependency governance, Memory Core, Hosted Platform,
both Clippy jobs, Kernel Release, ELF/W^X, both ISO builds and all nine QEMU
profiles. This validates the documentation and repository consistency only.

The run's QEMU marker still reported `tlb_plans=2` for two target pages. It did
not plan either guard address, publish an APIC PTE, execute a TLB invalidation
or dereference MMIO. Commit A2.2.2-01 therefore remains a required code change:
extend the fixed-capacity plan array to `page_count + 2`, append the leading and
trailing guards, and assert `guard_pages=2` plus the exact total in QEMU
diagnostics. This plan refinement remains read-only and must not be mistaken
for active mapping publication.

## Guard-plan acceptance — Run 49611166261

Exact source commit `7884c82c2aa1e131f5126c80fc27bf79eee622e1` passed all
nine QEMU profiles. The read-only plan included both guards and every APIC
target page, producing four local `INVLPG` plans for the current two-page
registry. The marker remained absent from Normal Boot. No active PTE write,
TLB invalidation or MMIO dereference occurred. This accepts only A.2.2.2-01.
The exact path model and full CPU/APIC-base revalidation are separately
specified by proposed ADR-054.

## Historical guard-plan implementation attempt — Run 49606360378

The A.2.2.2-01 candidate added the two guard addresses to the bounded
read-only INVLPG plan set and required the exact `page_count + 2` count in the
QEMU harness. Run `49606360378` passed 449 Python regressions and Project
Metadata, but stopped at one Kernel Rustfmt formatting hunk. The actual
dependency audit, Rust builds, Clippy, ELF/W^X, ISO and QEMU profiles were not
run. The code gate therefore remains unaccepted; the formatter correction
must receive a fresh exact-commit full CI.

## Context

The reserved APIC virtual window is fixed at
`0xffff_fe00_0000_0000`, 2 MiB aligned, with one leading and one trailing
unmapped guard page. The QEMU candidate currently contains one Local APIC page
and one IOAPIC page. Both target physical pages have zero pre-existing active
aliases and share one fresh PAT snapshot with an exact UC selector.

The active root currently has 11 inventoried table frames and the target path
requires three missing intermediate frames. The current read-only planner
records two local INVLPG plans for the two target pages. That is sufficient to
prove the current target-page strategy but does not explicitly plan invalidation
for the two guard addresses. The publication implementation must close this
gap before any active PTE write.

## Decision

1. Keep the implementation QEMU-only and separate from Normal Boot. Require
   BSP execution, no online APs, IF=0, unchanged active CR3/CR4/paging feature
   state, NXE enabled, and a fresh read-only APIC-base snapshot consistent
   with the candidate registry.
2. Immediately before mutation, re-inventory the complete active page-table
   hierarchy; re-audit every active table HHDM alias as identity-preserving,
   RW/Supervisor/NX; refresh PAT and every APIC physical-alias audit; require
   zero pre-existing aliases for every APIC target page; and recheck the target
   pages plus both guards as unmapped.
3. Rebuild local TLB plans from the fresh CPU snapshot. The plan array must
   cover `page_count + 2` addresses: every APIC target page, the leading guard
   and the trailing guard. Use `include_global=true` and require
   `InvlpgCurrentPage` for each. Do not reuse plan objects from the earlier
   read-only preflight. Execute the local invalidations for all target and
   guard addresses before publication and again after publication. The
   unmap/rollback stage must build fresh plans and invalidate the same complete
   set before reclaiming any table frame.
4. Allocate exactly the missing intermediate table frames, bounded by
   `levels - 1` and the existing 16-frame QEMU-only Buddy zone. For the current
   QEMU topology this is three frames. Retain each Buddy ownership token until
   a later accepted teardown/reclamation proof. Verify every frame's HHDM
   translation is identity-preserving, writable, supervisor-only and NX;
   zero it before constructing page-table entries.
5. Prefer constructing the missing page-table suffix while it is unreachable
   from the active root. Populate the new tables completely, with only the
   APIC target leaves and zero guard leaves, before linking the first missing
   parent entry. Publish the first active parent slot with an aligned atomic
   compare-exchange from exactly zero. If the target path already reaches an
   active leaf PT, publish each target leaf with an aligned atomic
   compare-exchange from exactly zero. Never overwrite a nonzero or unexpected
   software state.
6. Every target leaf must be exactly 4 KiB, Present, Writable, Supervisor,
   NX, non-global and use the exact UC PAT index derived from the fresh PAT
   snapshot. Do not hardcode the QEMU-observed index 3. Parent entries must be
   Present, Writable and Supervisor; newly created private parents are NX.
   Do not apply NX or other permission changes to pre-existing shared parents.
   Do not use large pages or change the PAT MSR.
7. Use the same active-PTE atomicity contract as ADR-052 for active slots.
   Construct offline child-table contents before publishing the parent pointer;
   use release ordering so the initialized subtree is visible before hardware
   page walks can reach it. Treat A/D as hardware-managed and mask only those
   bits during post-publication comparisons. No non-atomic software access may
   race an active atomic PTE reference.
8. After publication and local invalidation, revalidate CR3/CR4/features, IF,
   PAT and NXE. Verify each APIC virtual translation resolves to the exact
   registry physical page as a 4 KiB leaf with effective RW/Supervisor/NX
   permissions and the exact UC PAT selector. Verify both guard pages remain
   unmapped. Re-inventory the active page tables and all aliases of the newly
   linked table frames; require every table alias to remain non-executable.
9. Do not dereference the APIC virtual addresses or access APIC/IOAPIC
   registers in Gate A.2.2.2. The successful mapping marker is proof of page
   table state only, not proof of device access or controller readiness.
10. On any failure before the first active PTE publication, release all
    allocated frames and prove Buddy accounting is restored. Once any active
    PTE is published, never return a frame while it may remain reachable.
    Full deterministic partial-publication rollback, unmap, post-unmap alias
    proof and safe reclamation are validated by the separate A.2.2.3 gate. If
    rollback cannot be proven, fail-stop and retain all possibly reachable
    frames.

## Resource and security constraints

- No heap allocation, new permanent BSS, production code path or production
  allocator dependency.
- Use only the existing bounded QEMU Buddy test zone; do not reduce the
  65,536-slot Buddy free-block capacity or its 585-slot measured margin.
- Keep all transaction records fixed-capacity and stack-local. Every relevant
  checkpoint must retain at least 32 KiB Bootstrap Stack headroom.
- Normal Boot must not emit the active mapping marker or contain the
  validation-only publication path in the Production ELF.
- No CR3/CR4 write, PAT/MTRR change, APIC MSR write, MMIO dereference, volatile
  register access, IF enablement, IPI, AP startup or SMP shootdown.

## Acceptance

The exact pushed commit must pass all repository regressions, Project
Metadata, both Rustfmt workspaces, dependency governance, Memory Core
host/freestanding/telemetry, Hosted Platform, both Clippy jobs, Kernel Release,
ELF/W^X, both ISO builds, resource reports and all nine QEMU profiles. The
active mapping marker must appear in all eight specialized profiles and remain
absent from Normal Boot. The report must include target-page count, guard-page
count, missing/retained table-frame counts, exact PAT UC index, PTE publication
count, local invalidation count, post-map alias-audit result, CPU-state
invariance and minimum Stack headroom. No MMIO register read/write is allowed.

## Consequences

This ADR defines the next active-root publication boundary, not a production
mapping API. A.2.2.3 remains mandatory for deterministic failure injection,
rollback, unmap, guard/target invalidation, post-unmap alias proof and safe
frame reclamation. Gate B remains separately gated on first volatile access.
