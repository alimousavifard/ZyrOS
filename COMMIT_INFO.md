# ZyrOS — current accepted state and next implementation candidate

## Current accepted state — B2.1 WP02

- Stable WBS: `ZYR.02.01.02.001-WP02`; ADR-045.
- Exact accepted source commit: `2c0d2572b37373f5941bac6a5b6c76935d516908`.
- Exact-commit GitHub Actions Run: `49262902548`.
- Result: **Accepted**. 391 Python regressions, both Rustfmt workspaces,
  dependency governance (86 packages; zero policy failures), Memory Core,
  Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO, resource inventories
  and all nine QEMU profiles passed.
- Normal QEMU completed active-root alias audits for Local APIC
  `0xFEE00000` and IOAPIC `0xFEC00000`; both had zero existing aliases,
  UC selector 3 and page-bound audit tokens.
- Alias storage: 32 records × 56 bytes = 1,792 bytes, reused sequentially
  on the Bootstrap Stack; no permanent BSS or heap allocation added.
- Production ELF: 471,752 bytes; PT_LOAD memory union: 1,813,975 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 static objects and 1,419,888
  tracked symbol bytes.
- Bootstrap Stack high-water: 23,736 bytes; minimum headroom: 41,544 bytes
  across 615 observations and nine QEMU profiles.
- Runtime allocator telemetry: PMM peak 517 frames; Buddy peak 15 frames.
  The 64,951-slot Buddy free-block requirement still leaves 585 slots of
  source-derived margin; no capacity reduction is authorized.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM claim.
- No APIC register access, MMIO mapping, MSR write, page-table mutation,
  CR3 transition or interrupt enablement occurred.

## Current implementation candidate — B2.1 WP03

- Stable WBS: `ZYR.02.01.02.001-WP03`; ADR-046.
- Feature-gated, read-only capture of IA32_APIC_BASE (`0x1B`) on the BSP.
- Decode Disabled, xAPIC and x2APIC modes; reject invalid EN/EXTD states,
  unsupported x2APIC, non-BSP execution and invalid addresses. The APIC Base
  field is fixed to bits 35:12; bits 36:63 are always reserved.
- Reconcile the MSR base with the validated MADT Local APIC address.
- Keep the snapshot optional; any capture or reconciliation failure leaves
  APIC unavailable and does not halt otherwise-valid normal boot.
- No WRMSR, x2APIC register MSRs, APIC/IOAPIC register access, MMIO, page-table
  mutation, CR3 change or interrupt enablement.
- CI Run `49268429723` on source commit `33763df02719dd87f7ee1e972a0777346d57d9fa`
  stopped in Python regressions: 394/395 passed. The sole failure counted the
  WP03 summary row and detailed heading as duplicate identifiers. Rustfmt,
  Cargo, Clippy, ELF/W^X, resource inventory and QEMU did not run.
- Source review corrected the decoder's overly broad physical-address mask:
  IA32_APIC_BASE bits 36..63 are reserved regardless of MAXPHYADDR. Added
  valid-bit-35 and reserved-bit-36/51 decoder cases.
- CI Run `49279378447` on exact source commit
  `c2b18c8895779a9dde52d5362213cee95d141704` passed 395 Python regressions,
  metadata/whitespace, both Rustfmt workspaces, dependency governance
  (86 packages; zero policy failures), Memory Core, Hosted Platform and
  Clippy. Kernel Release failed with E0432: `apic_base.rs` imported
  `super::cpu`, but `cpu` is a sibling of `interrupts`. Corrected to
  `super::super::cpu` and added a source-level regression guard.
- ELF/W^X, ISO and QEMU did not run in that execution. Exact-commit
  Kernel Build and QEMU validation remain pending.

---

# ZyrOS — B2.0C PAT discovery and detached UC MMIO mapping

## Accepted source baseline

- Project: ZyrOS
- Kernel package: `0.0.80` (experimental; not a stable OS release)
- Exact accepted source commit: `ae285068c3d1fa332235ec52b9c89e31d2761151`
- Exact-commit GitHub Actions run: `49213185875`
- Result: **Accepted for the B2.0C implementation boundary** — repository,
  Rust, Kernel, ELF/W^X, ISO, resource-inventory and all nine QEMU gates passed.
- Previous accepted baseline: B2.0B.2, CI Run `49159012712`, commit
  `62c5bab0ecb6cb87e54a66773378b3601856c60c`.

## Accepted work package

- Stable WBS: `ZYR.02.01.01.004`
- Legacy milestone: `B2.0C`
- ADR: `ADR-043`
- Accepted commit subject: `fix(ci): register PAT MMIO stack checkpoint`

## Delivered implementation

- CPUID.PAT capability detection.
- Guarded, read-only capture of IA32_PAT (MSR `0x277`) and typed decoding of
  all eight PAT entries, including reserved encodings and non-default layouts.
- Exact-UC selection without assuming a fixed PAT index.
- PAT selector decoding for 4 KiB and large page-table leaves; correct handling
  of the 4 KiB PAT bit 7 versus the large-page PAT bit 12.
- PAT-aware active and detached page-table inspection.
- Complete-alias inventory API and a PAT-snapshot/physical-page-bound
  `MmioAliasAudit` token.
- A separate detached 4 KiB supervisor-only, NX UC MMIO mapping API.
- Ordinary borrowed-RAM mapping APIs remain prohibited for MMIO/device memory.
- QEMU-only synthetic detached map/translate/unmap test with PAT selector
  retention and empty-workspace restoration.

## Exact-commit validation evidence

- Python repository regressions: **378 passed**.
- Host Memory Core: **89 passed** plus one compile-fail documentation test.
- QEMU telemetry Memory Core: **90 passed** plus one compile-fail documentation
  test.
- Hosted Platform: **33 passed** across four crates.
- Dependency governance: **86 packages inspected; zero policy failures**.
  The early `cargo metadata unavailable` diagnostic in the Python log is the
  intentional failure-path regression fixture; the actual CI license audit
  subsequently passed.
- Rustfmt: Kernel and Hosted Platform workspaces passed; no formatting changes
  were required by the packaged source.
- Clippy: both workspaces passed with non-blocking warnings.
- Kernel Release, ELF/W^X, resource inventory and ISO: passed; four `PT_LOAD`
  segments, no writable+executable segment, 22 registered production objects,
  99.61% named-BSS coverage and zero workspace overlap.
- QEMU: **9/9 profiles passed** — Normal, Exception, IST1, CR3 rollback,
  HHDM NX rollback and four Buddy capacity-fallback profiles.
- PAT policy contract marker: **9/9 profiles**.
- Detached UC MMIO round-trip marker: **8/8 applicable specialized profiles**;
  Normal production boot intentionally omits the Buddy page-table experiment.
- QEMU PAT capture: `available=1`, raw value `0x0000010500070406`,
  exact-UC index `3`.
- Bootstrap Stack: peak observed high-water **23,752 bytes**; minimum headroom
  **41,528 bytes** across 615 observations and all nine profiles.
- Runtime allocator telemetry: PMM peak **517 frames**; Buddy peak **15 frames**,
  five blocks and 57 occupied free-block slots. CR3 rollback retains 512
  candidate frames at its final snapshot.
- Production ELF: **461,040-byte file**, `PT_LOAD` memory union **1,810,711
  bytes**, allocated NOBITS **1,425,408 bytes**.
- QEMU validation ELF: 586,920-byte file and 2,058,031-byte PT_LOAD memory
  union. Its additional 139,264-byte Buddy test-memory and alias-inventory
  workspaces are validation-only and excluded from the production ELF.

## Safety boundaries and validation limits

- IA32_PAT is read only after CPUID.PAT is confirmed; no PAT write or MTRR
  change is introduced.
- The QEMU Buddy experiment uses a synthetic audit token to verify detached
  PTE encoding and map/translate/unmap behavior. It does not exercise a live
  active-root alias inventory, activate CR3, dereference the synthetic device
  address or access real device registers.
- The alias collector returns an error when its fixed-capacity output storage
  is full; callers must treat that result as incomplete and must never pass a
  truncated prefix to `audit_mmio_page_aliases`.
- No APIC/IOAPIC initialization, PIC/LINT masking, IRQ dispatch, timer access,
  interrupt enablement, SMP startup or Production CR3 activation is authorized.
- No minimum-RAM or general hardware-compatibility claim follows from the
  256 MiB QEMU test configuration.

## Resource interpretation

- The production Buddy free-block workspace remains 65,536 slots. The
  source-derived requirement is 64,951 slots, leaving 585 slots of
  source-derived capacity headroom. This is not live occupancy and does not
  authorize a capacity reduction.
- Runtime Buddy occupied-slot telemetry is a separate measurement: peak 57
  occupied slots in the tested profiles.
- The 1 MiB Buddy free-block metadata workspace remains a major RAM cost.
  Any future reduction requires a representation redesign, worst-case proof,
  and all capacity-fallback/recovery tests.
- Static workspace capacity, runtime occupancy, ELF PT_LOAD/NOBITS, HHDM
  coverage and PMM frame inventory are separate measurements and must not be
  added together.

## Next work package

- B2.1 — staged IRQ and xAPIC/IOAPIC bring-up, per ADR-034; establish its stable WBS before implementation.
- Before any real device mapping, integrate validated firmware resource
  ownership with a complete active-root alias inventory, fail-closed storage
  capacity handling, cache-type reconciliation and a test-only candidate-root
  transaction with rollback/TLB validation.
- Keep Normal Boot interrupt-disabled and Production CR3 **NO-GO** until a
  later exact-commit milestone explicitly proves otherwise.


## Historical candidate record — B2.1 WP01 before exact-commit acceptance (superseded)

- Stable WBS: `ZYR.02.01.02.001-WP01`; parent `ZYR.02.01.02.001`.
- Base accepted commit: `ae285068c3d1fa332235ec52b9c89e31d2761151`
  (B2.0C, CI Run `49213185875`).
- New module: `src/arch/x86_64/interrupts.rs`.
- The bounded registry validates the enabled BSP identity against MADT,
  CPU APIC support, physical-address width, 4 KiB alignment, memory-map
  ordering and memory class, duplicate IOAPIC IDs/GSI bases and resource-page
  overlap. Capacity is fixed at eight IOAPIC descriptors, matching the
  accepted MADT parser bound.
- Boot diagnostics expose the Local APIC page and each IOAPIC page/GSI base
  with `candidate_only=1`.
- A focused allocation-free Rust contract is wired into boot. A Python
  source-contract suite covers module registration and fail-closed wiring.
- No APIC-base MSR access, MMIO, port I/O, page-table mutation, PIC/LINT
  masking, CR3 transition or interrupt enablement is included.
- CI attempt `49224423767` on source commit
  `e6b583025cfb7186f63510e8226b661fa9def600` failed before Rust/QEMU stages:
  12 of 383 repository regressions exposed module-order, duplicate-WBS and
  typed-handoff compatibility issues.
- Corrective candidate: restore canonical Orchestrator module order; keep the
  original compact `CapturedBootState` and `CpuBootstrapState` contracts by
  capturing the read-only CPUID identity in the dedicated APIC phase; remove
  the duplicate WBS identifier. The corrected full Python suite passes
  383/383 and the project metadata checker passes.
- **Superseded by acceptance:** exact source commit
  `c86157c3d39fa257b4497f7309a04935e60fc057` passed GitHub Actions Run
  `49253447815`, including Rustfmt, Cargo, Clippy, ELF/W^X, resource inventory
  and all nine QEMU profiles. The accepted boundary is recorded at the top of
  this file; this section is retained only as the implementation history.
