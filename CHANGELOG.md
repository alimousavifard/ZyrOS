## Unreleased — WP05 A.2.2.2-02b offline APIC subtree candidate

- Starting from exact source commit `4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`
  accepted by CI Run `49631331514`, add a QEMU-only offline page-table suffix
  builder for the active APIC mapping transaction.
- Re-run active table inventory, HHDM RW/Supervisor/NX audit, PAT and APIC
  physical-alias evidence, full paging-state validation and IA32_APIC_BASE
  verification after Buddy frame allocation.
- Require exactly the missing table-frame count, retain every Buddy ownership
  token, verify identity HHDM permissions and zero each page before writing.
- Build only the private intermediate links and exact-UC 4 KiB APIC leaves in
  offline frames; audit all entries and both guard slots while the active root
  remains unchanged.
- Clear and release all tokens after audit. No active-root PTE publication,
  INVLPG execution, MMIO dereference, production BSS or production-path change.
- Local checks: **452 Python regressions**, **10 focused APIC tests**, Python
  source compilation and `bash -n scripts/test-qemu.sh` passed. Rustfmt, Cargo,
  rustc and QEMU are unavailable locally; exact-commit CI is pending.

## WP05 A.2.2.2-02a exact active-root path model accepted by CI Run 49631331514

- Exact source commit `4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`
  (`fix(apic): satisfy rustfmt for exact path plan`) passed the complete
  workflow: 451 Python tests, Project Metadata, both Rustfmt workspaces,
  86-package dependency audit, Memory Core, Hosted Platform (33 tests), both
  Clippy jobs, Kernel Release, ELF/W^X, both ISO builds, all nine QEMU profiles
  and resource reports.
- All eight specialized profiles reported the exact parent-slot path, full
  paging/NXE and APIC-base checks; Normal Boot remained free of the marker.
- The read-only plan reported two APIC target pages, two guards, 11 active
  tables, three missing tables, four local INVLPG plans, zero pre-existing
  aliases and PAT UC index 3. No active APIC PTE write, TLB invalidation or
  MMIO dereference occurred.
- Production ELF remained 480,304 B and bit-identical to its baseline.
  Validation ELF was 652,856 B; Bootstrap Stack high-water was 23,736 B with
  41,544 B minimum headroom. A.2.2.2-02a is accepted only for read-only
  exact-path and CPU-state planning.

## Historical — WP05 A.2.2.2-02a formatting-only blocker (superseded)

- Run `49626052066` checked source commit
  `1e237b0dc904316c3ec93b01bad68f0cf32378f2`; 451 Python regressions and
  Project Metadata passed, but Kernel Rustfmt stopped on one formatting-only
  hunk. The correction was applied and the follow-up exact-commit Run
  `49631331514` passed the complete workflow.
- This earlier run did not establish runtime or resource acceptance; it is
  superseded by the successful exact-commit result above.

## Accepted — WP05 A.2.2.2-02a exact active-root path model

- Replace the count-only target-path walk with fixed-capacity records for each
  parent slot: table physical address, architectural level, entry index and raw
  entry. Record the first missing parent and ordered missing child-table levels.
- Inspect the leading guard's preceding 2 MiB path independently; verify target
  leaves and trailing guard remain exactly zero when their leaf table exists.
- Capture and revalidate full `PagingCpuState` including CR0.WP and EFER.NXE,
  plus a fresh read-only IA32_APIC_BASE snapshot against the validated MADT
  candidate.
- Extend QEMU diagnostics/parser with exact parent-slot, missing-level,
  leaf-index, NXE and APIC-base evidence. No active-root PTE writes, TLB
  invalidations, CR3/CR4 writes, MSR writes or MMIO dereferences.

## Unreleased — WP05 Gate A.2.2.2-01 accepted by CI Run 49611166261

- Exact source commit `7884c82c2aa1e131f5126c80fc27bf79eee622e1` passed the
  complete CI workflow: 449 Python tests, metadata, both Rustfmt workspaces,
  86-package dependency audit, Memory Core, Hosted Platform (33 tests), both
  Clippy jobs, Kernel Release, ELF/W^X, both ISOs and all nine QEMU profiles.
- All eight specialized QEMU profiles reported four read-only local INVLPG
  plans for two APIC pages and both guards; Normal Boot remained free of the
  marker.
- No APIC PTE write, TLB invalidation, MMIO dereference or Production ELF/BSS
  growth occurred. A.2.2.2-01 is accepted only for read-only planning.

## Unreleased — WP05 A.2.2.2-01 Rustfmt correction after CI Run 49606360378

- Exact candidate `877a9d7` implemented read-only local INVLPG plans for both guard pages and every APIC target page.
- Run `49606360378` passed 449 Python regressions, Project Metadata and Hosted Platform Rustfmt, but failed Kernel Rustfmt on one formatting-only condition in `active_apic_transaction.rs`.
- The run stopped before the real dependency audit, Rust builds, Clippy, ELF/W^X, ISO, QEMU and resource reports. No runtime acceptance is claimed.
- Prepared a one-line formatting-only correction; the exact pushed commit must pass the complete CI before A.2.2.2-01 is accepted.

## Unreleased — WP05 A.2.2.2-01 candidate: include APIC guard pages in INVLPG planning

- Extend the fixed-capacity active APIC TLB plan from `page_count` to
  `page_count + 2`, covering every target page and both unmapped guards.
- Keep this phase read-only: it creates local `INVLPG` plans but performs no
  PTE write, TLB instruction or MMIO access. No new frame allocation is added;
  the existing preflight still zeroes and releases its three temporary frames.
- Report `guard_pages=2` and the total plan count in the QEMU serial marker;
  require the updated marker in all eight specialized profiles and forbid it
  in Normal Boot.
- Exact-commit CI for this code candidate is pending.

## Unreleased — CI Run 49601175481 validated ADR-053 documentation

- Documentation-only commit `109932d1d076b2a079919fe9a1eda6a99fd664c7`
  (`docs(apic): specify active-root UC mapping publication`) passed the
  repository regressions (448), Project Metadata, both Rustfmt workspaces,
  86-package dependency audit, Memory Core, Hosted Platform (33 tests), both
  Clippy jobs, Kernel Release, ELF/W^X, both ISO builds and all nine QEMU
  profiles.
- The active APIC transaction remained read-only. All eight specialized
  profiles reported two target-page TLB plans; no APIC PTE write, TLB
  invalidation or MMIO dereference occurred.
- Production and validation ELF identities and resource footprints remained
  unchanged from Run 49592809932. Stack high-water and allocator peaks were
  also unchanged.
- This accepts the documentation commit only. Guard-page INVLPG planning and
  active-root PTE publication remain separate code gates.

## Unreleased — WP05 Gate A.2.2.2 active APIC mapping design (ADR-053)

- Defined the next active-root publication boundary without adding Rust behavior.
- The design requires exact-UC 4 KiB RW/Supervisor/NX leaves, fresh PAT/alias/
  CPU-state evidence, transaction-owned intermediate frames and atomic active
  PTE publication.
- Identified that the current read-only planner reports two target-page TLB
  plans for two APIC pages. The next implementation must plan and invalidate
  both guard pages as well, for `page_count + 2` local INVLPG plans.
- APIC virtual addresses remain undereferenced; Gate B volatile register access
  remains NO-GO.

## Unreleased — CI Run 49592809932 accepted the atomic active-PTE CAS gate

- Exact source commit `1d5c093728f9d477a01f740ad494dfa809b77d2b` passed the complete CI workflow.
- All 448 Python regressions, Project Metadata, both Rustfmt workspaces, the 86-package dependency-license audit, Memory Core host/freestanding/telemetry checks, 33 Hosted Platform tests, both Clippy jobs, Kernel Release, ELF/W^X, both ISO builds and all nine QEMU profiles passed.
- The deterministic active-PTE probe preserved injected A/D updates during publication and rollback, required two retries in each path, and rejected an unexpected software state in all eight specialized QEMU profiles.
- Active-table NX committed on 11 frames; the dedicated five-invalidation rollback restored all 11 PTEs and the original alias audit.
- Bootstrap Stack high-water remained 23,736 B with 41,544 B minimum headroom.
- The Production ELF is byte-identical to the CI #313 baseline; no production BSS or image growth occurred. The validation-only image contains the CAS probe without additional BSS.
- ADR-050, ADR-051, ADR-052 and WP05 Gate A.2.2.1 are accepted within their stated QEMU-only scope. Active APIC mapping PTE publication and all volatile APIC/IOAPIC access remain separately gated.

## Unreleased — atomic active-table PTE A/D preservation candidate (ADR-052)

- Replaced active-table PTE volatile read/modify/write publication and rollback
  with aligned `AtomicU64` strong compare-exchange/retry updates. Every retry
  revalidates all software-controlled bits and carries forward the latest
  hardware Accessed/Dirty bits.
- Added atomic active-PTE loads, an eight-attempt bounded retry budget, and a
  deterministic stack-local race probe covering NX publication, rollback and
  rejection of unexpected software bits. Added QEMU serial/debug acceptance
  markers and actual CAS-retry telemetry.
- The implementation remains inside the existing QEMU-only Buddy page-table
  validation module. No production code path, permanent BSS, heap or PMM
  allocation was added.
- Local validation before push: 448 Python regressions passed and
  `bash -n scripts/test-qemu.sh` passed.
- Exact-commit CI Run `49587521964` tested commit
  `7d75fa7f76e5da69e6eb50dfd3d0c9a3514d402f`: Python (448) and Project
  Metadata passed, but Kernel Rustfmt failed on four formatter-only hunks in
  `src/arch/x86_64/buddy_page_table.rs`. Hosted Platform Rustfmt passed.
  The workflow stopped before the real dependency audit, Rust builds, Clippy,
  ELF/W^X, ISO generation and QEMU. No CAS runtime or production ELF evidence
  is established by this run.
- The next correction is formatting-only. Production CR3 and WP05
  A.2.2.2/Gate B remain NO-GO.

## Unreleased — CI #313 stack telemetry and active-table NX rollback passed

- GitHub Actions Run `49537074738` tested exact source commit
  `7e59ee1ed86908ff129e51d51c9b72790b1df1fd` and passed in 2m06s.
- All 443 Python regressions, Project Metadata, both Rustfmt workspaces,
  dependency governance (86 packages, zero policy failures), Memory Core,
  Hosted Platform (33 tests), both Clippy jobs, Production Kernel Release,
  ELF/W^X and both ISO builds passed.
- All nine QEMU profiles passed. The active-table NX commit hardened 11 frames;
  the dedicated five-invalidation rollback restored all 11 PTEs, completed all
  11 rollback invalidations and verified the original alias topology.
- Bootstrap stack high-water remained 23,736 B with 41,544 B headroom. This CI
  still used volatile active-PTE updates; the separate ADR-052 CAS candidate
  has not yet received exact-commit validation.

## Unreleased — CI #312 active-table NX commit and stack telemetry parser correction

- GitHub Actions Run `49532606318` tested exact source commit
  `6bf92c34b8cd6aa74eecff045ab028d14d06cba5`. All 439 Python tests,
  Project Metadata, both Rustfmt workspaces, dependency governance (86
  packages, zero policy failures), Memory Core, Hosted Platform, Clippy,
  Production Kernel Release, ELF/W^X, ISO generation and Normal QEMU passed.
- Exception QEMU completed the active-table HHDM NX commit on 11 active page
  table frames: 11 PTEs updated, 11 local TLB invalidations, executable aliases
  reduced from 11 to zero, no cross-frame duplicate PTE slots. Stack high-water
  was 23,736 B with 41,544 B headroom.
- The guest reached the expected controlled INT3 exception handler and QMP
  graceful shutdown. The workflow failed in the host stack parser because four
  kernel-emitted APIC active-plan checkpoints were missing from the parser's
  accepted/required phase lists.
- Added those four phases in exact emission order, made them required for Buddy
  validation profiles, added presence/order regression tests, and enforced the
  existing 32 KiB stack reserve at each APIC active-plan checkpoint.
- No kernel PTE/NX algorithm, TLB operation, allocator behavior or production
  boot behavior changes in this parser correction. The later IST, CR3 rollback,
  dedicated active-table NX rollback and four capacity-fallback profiles were
  not reached. Hardware A/D atomic-update review and dedicated rollback proof
  remain open acceptance requirements.
- Production ELF remains 480,304 B. Validation ELF is 643,256 B with 1,609,728 B
  allocated NOBITS. The validation-only NOBITS delta is 184,320 B; 139,264 B is
  accounted for by the named Buddy test pool and alias inventory, with 45,056 B
  still requiring linker-map reconciliation.

## Unreleased — CI #311 rollback feature-gate correction

- CI Run `49518310074` tested commit
  `8fa1de89b6577dd4f7718cb76695378745f2af86`. The run passed 436 Python
  regressions, Project Metadata, both Rustfmt workspaces, dependency audit
  (86 packages, zero policy failures), Memory Core, Hosted Platform (33 tests),
  both Clippy jobs, Production Kernel Release, ELF/W^X, normal ISO and Normal
  QEMU.
- The exception-test kernel failed with Rust E0425 because the rollback
  success-report block referenced `ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS`
  without sharing its `qemu-hhdm-nx-rollback-test` cfg gate.
- Added a narrow feature-gate correction and regression tests. No NX mutation,
  PTE, TLB, allocator, production code or resource layout changes.
- The exception-test build failed before validation ELF/ISO and specialized
  QEMU profiles. Active-table NX rollback and normal commit remain unverified.
- ADR-051's atomic Accessed/Dirty update requirement remains open.

## Unreleased — CI #310 Rustfmt correction for active-table NX candidate

- CI Run `49511551721` tested exact source commit
  `4bbe90f4864af9edab96193e0b75f9b27b390498` and stopped after 1m08s at Kernel
  Rustfmt. All 436 Python tests and Project Metadata passed; Hosted Platform
  Rustfmt passed.
- Applied the formatter-reported changes in
  `src/arch/x86_64/buddy_page_table.rs`: remove trailing commas after
  block-valued match arms in `ActiveTableNxCheckpointNamespace::phase` and
  normalize the rollback-test `match` indentation.
- No runtime or transaction behavior changed. Dependency governance,
  compilation, Clippy, ELF/W^X, ISO, resource reports and QEMU were not reached.
- The active-table NX transaction remains unaccepted. The hardware-managed
  Accessed/Dirty atomic-update review in ADR-051 remains a separate
  pre-acceptance requirement.

## Unreleased — CI #309 Rustfmt correction for active-table NX transaction

- GitHub Actions Run `49504342358` tested exact source commit
  `00ea609291225c74144e9b4d7a8cf9c0e359115d` and failed after 1m18s at
  `scripts/format-rust-workspaces.sh --check`.
- All 436 Python repository tests and Project Metadata passed. Hosted Platform
  Rustfmt passed; Kernel Rustfmt reported nine diff blocks, all in
  `src/arch/x86_64/buddy_page_table.rs`.
- The real dependency-license audit, Memory Core, Hosted Platform tests,
  Clippy, Kernel Release, ELF/W^X, ISO, resource reports and QEMU were not
  reached. The governance artifact contains only `platform/Cargo.lock`.
- Applied only the exact formatting changes requested by the CI Rustfmt diff.
  No PTE logic, NX semantics, TLB operations, rollback behavior, allocator
  ownership, static BSS or stack layout was changed.
- The candidate remains unaccepted. Compilation, injected rollback, normal NX
  commit, post-transition alias audit and the 32 KiB stack budget require a
  fresh exact-commit CI.

## Unreleased — WP05 active-table HHDM NX transaction candidate (CI #308 follow-up)

- CI Run `49393894924` tested exact source commit
  `51f506caefff15a12a9d90fec201636700359348`. 429 Python regressions,
  Project Metadata, both Rustfmt workspaces, dependency governance (86
  packages, zero policy failures), Memory Core, Hosted Platform, both Clippy
  jobs, Kernel Release, ELF/W^X, ISO builds and Normal QEMU passed.
- Exception QEMU completed the read-only active-table topology report, then
  failed closed at the active APIC planner. Ten active frames each had one
  4 KiB RW/Supervisor/executable HHDM alias. All ten PTEs reside in level-one
  table `0x0ff75000` at unique indices `371, 372, 373, 374, 375, 376, 378, 379,
  380, 381`; index 373 is the table's self-HHDM mapping.
- Added a QEMU-only bounded active-table NX transaction candidate: 16-frame
  stack-local snapshots/plans; exact alias and cross-frame PTE-slot checks;
  preplanned global-safe local INVLPG; NX-bit-only publication; complete
  post-transition audit; and rollback that preserves hardware Accessed/Dirty
  bits.
- Extended the existing HHDM NX rollback profile with active-table fault
  injection after five invalidations, followed by a normal NX commit. Added
  QEMU acceptance markers and stack checkpoint validation; require at least
  32 KiB headroom at every active-table NX checkpoint.
- No production BSS, heap, Buddy allocation, page-table split, APIC PTE
  publication, MMIO access, interrupt enablement or Production CR3 activation
  is added. Exact-commit CI, Rustfmt, compilation, rollback and stack-budget
  proof remain pending.

## Unreleased — WP05 active page-table alias topology diagnostic

- CI Run `49388657701` tested commit
  `4fc25c41ddc6a0f62cff73ce045afd23ccc1fd7f`. All static/build gates and
  Normal QEMU passed; exception-test QEMU failed closed at active-table HHDM
  NX audit.
- The diagnostic reported ten executable active-table HHDM translations. The
  first is physical frame `0x0ff7d000`, the active CR3 root, via HHDM virtual
  `0xffff80000ff7d000` with a 4 KiB leaf.
- The 4 KiB first leaf does not prove all aliases are 4 KiB or that every
  physical alias has been inventoried. Added a read-only complete alias
  topology report for each active page-table frame, including leaf size,
  PTE storage frame/slot, raw entry and effective permissions.
- The diagnostic performs no active PTE writes and no TLB invalidations.
  Active PTE publication remains blocked pending complete alias evidence and
  a separately reviewed NX transaction.

## Unreleased — CI #306 Rustfmt correction for HHDM alias diagnostics

- Exact tested source commit: `1d1458e2c9b4392655fc68df9556e812da7a8674`;
  GitHub Actions Run `49385424586` failed after 1m03s at
  `scripts/format-rust-workspaces.sh --check`.
- All 426 Python regressions and Project Metadata passed. Hosted Platform
  Rustfmt passed; Kernel Rustfmt reported two formatting-only differences in
  `active_apic_transaction.rs`.
- Dependency license audit, compilation, Clippy, ELF/W^X, ISO, resource
  reports and QEMU did not run after the formatting gate failed.
- Corrected the two exact Rustfmt line breaks. No runtime logic, permissions,
  PTE writes, TLB operations, allocator behavior or BSS layout changed.
- The diagnostic follow-up has not yet been compiled or observed in QEMU.
  CI #305's executable active-table HHDM alias remains unresolved, and
  A.2.2.2 active PTE publication remains blocked.

## Unreleased — WP05 A.2.2.1 HHDM NX blocker found in CI #305

- Exact tested source commit: `2af291fdb6db09b7ca2d3fc12f168b8ea9412e9e`;
  GitHub Actions Run `49380721638` failed in the exception-test QEMU profile.
- 424 Python regressions, Project Metadata, both Rustfmt workspaces, dependency
  governance, Memory Core host/freestanding/telemetry, Hosted Platform, both
  Clippy jobs, Kernel Release, ELF/W^X, both ISOs and Normal QEMU passed.
- Exception QEMU reached the Buddy-backed page-table experiment and failed
  closed because an active page-table frame's HHDM alias is executable.
- The existing 16-frame Buddy NX transition hardens only the dedicated test
  zone, not the complete active page-table inventory. Do not weaken the
  RW/Supervisor/NX requirement or begin active PTE publication.
- Diagnostic follow-up records the executable-alias count, first physical
  frame, HHDM virtual address and leaf size. It performs no PTE write or TLB
  invalidation. A complete alias audit and safe 4 KiB/large-leaf remediation
  design are required before A.2.2.1 acceptance.

## Unreleased — WP05 Gate A.2.2.1 Rustfmt correction (CI #304)

- CI Run `49375746117` tested exact source commit `53a1673cf68545b7eda0f196a483847de3cdb75d` and stopped
  at `scripts/format-rust-workspaces.sh --check` after 1m02s.
- All 424 Python regressions and Project Metadata passed. Hosted Platform
  Rustfmt passed; Kernel Rustfmt identified formatting-only differences in
  `buddy_page_table.rs`, `active_apic_transaction.rs` and
  `buddy_experiment.rs`.
- The run did not reach Cargo compilation, dependency governance, Clippy,
  ELF/W^X, ISO, resource-footprint or QEMU acceptance.
- The `cargo metadata unavailable` line is an expected diagnostic emitted by
  the unit test that verifies license-audit failure reporting; the real
  dependency audit step is scheduled after Rustfmt and did not run.
- Prepared a formatting-only correction against the exact CI #304 source.
  Gate A.2.2.1 remains pending until a fresh exact-commit CI passes every
  build, resource and runtime gate. No A.2.2.2 active PTE publication is
  authorized yet.

## Unreleased — WP05 Gate A.2.1 accepted; A.2.2.1 plan candidate prepared

- GitHub Actions Run `49361261614` passed on exact source commit
  `9efdbee84a763d2a56fcccc6be3ec87cad03e063`; all nine QEMU profiles passed.
- Gate A.2.1 is accepted: the TLB snapshot reads CR3/CR4 directly and uses
  CPUID-only PCID/INVPCID queries; the serial report uses
  `software_pte_writes=0`; the preflight marker appears in all eight
  specialized profiles and is absent from Normal Boot.
- Production ELF: 480,304 B, SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B. Validation ELF:
  615,624 B; PT_LOAD memory 2,061,183 B; allocated NOBITS 1,609,728 B.
- Stack high-water 23,736 B; minimum headroom 41,544 B; PMM peak 517 frames;
  Buddy peak 15 frames / five blocks. Buddy free-block requirement remains
  64,951 of 65,536 slots, leaving 585 slots.
- CI duration rose to 8m16s because the host-tools APT installation took
  374.6s against a slow Azure Ubuntu mirror (about 60.9 KB/s). Kernel build and
  QEMU durations remained near the preceding run; no validation was removed.
- Prepared QEMU-only WP05 Gate A.2.2.1: complete active-table/HHDM audit,
  fresh PAT/zero-alias evidence, exact missing-table-frame planning, bounded
  Buddy allocation/zero/release and precomputed per-page INVLPG plans. It does
  not publish PTEs or execute TLB operations. Exact-commit CI is pending.

## Unreleased — WP05 Gate A.2.1 CI #302 passed; audit correction prepared

- GitHub Actions Run `49355523053` passed on exact source commit
  `22d4cc447683b7d50a9f9c4587ef81e35ca2cfbf` in 2m57s.
- 417 Python regressions, both Rustfmt workspaces, 86-package dependency
  governance, Memory Core host/freestanding/telemetry, Hosted Platform,
  Clippy, Kernel Release, ELF/W^X, both ISOs, resource inventories and all
  nine QEMU profiles passed.
- The active-window preflight marker appeared in all eight specialized QEMU
  profiles and remained absent from Normal Boot. Runtime evidence covered two
  APIC pages, leading/trailing guards, IF clear, unchanged CR3/CR4 and zero TLB
  invalidations.
- Production ELF is byte-identical to the previous baseline (480,328 bytes;
  SHA-256 `4df7d4f66896e5834a2f3a2062a1fdd5a77a251deeaa6ec5743943906997d85d`).
  Production PT_LOAD memory is 1,807,775 bytes and allocated NOBITS is
  1,425,408 bytes. Validation BSS remains 1,544,192 bytes.
- Stack high-water is 23,736 bytes with 41,544 bytes minimum headroom. PMM
  peak is 517 frames; Buddy peak is 15 frames. The 64,951/65,536 free-block
  requirement leaves 585 slots; no capacity reduction is authorized.
- A post-CI source audit found that the old `TlbCpuState::capture()` path
  indirectly issued `RDMSR` for EFER, contrary to ADR-049's no-MSR boundary.
  The follow-up captures CR3/CR4 directly and uses CPUID-only feature queries.
- The report field `page_table_mutations=0` is narrowed to
  `software_pte_writes=0` because hardware may set Accessed bits on HHDM
  translations, as accepted by ADR-031. Formal Gate A.2.1 acceptance awaits
  exact-commit CI for this correction. Gate A.2.2 remains blocked.

## Unreleased — WP05 Gate A.2.1 Rustfmt-only correction (CI #301)

- CI Run `49350344100` tested commit
  `637841dfe481d11a704621d51eb4dd853dd351c2` and stopped at
  `scripts/format-rust-workspaces.sh --check`.
- All 417 Python regressions and Project Metadata passed; Hosted Platform
  Rustfmt passed. Kernel workspace Rustfmt failed on formatting in
  `active_apic_mapping.rs` and canonical module ordering in `interrupts.rs`.
- No dependency-license audit, Rust compilation, Clippy, ELF/W^X, ISO,
  resource-inventory or QEMU acceptance gate ran after the formatting failure.
- Apply the exact Rustfmt diff only. This correction does not change APIC
  preflight logic or authorize active PTE mutation, TLB invalidation, MSR,
  volatile MMIO, interrupt enablement, IRQ routing or Production CR3 activation.
- Gate A.2.1 remains pending a fresh exact-commit CI run.

## Unreleased — WP05 Gate A.1 acceptance and Gate A.2.1 preflight candidate

- GitHub Actions Run `49338123368` passed on exact source commit
  `9106d521bcb634758a14c0f17290ef3313dfbbe9`.
- 411 Python regressions passed; both Rustfmt workspaces passed; dependency
  governance audited 86 packages with zero policy failures. Memory Core,
  Hosted Platform, Clippy, Kernel Release, ELF/W^X, both ISOs, resource
  inventories and all nine QEMU profiles passed.
- The corrected Local APIC Max LVT field is eight bits (23:16); the APIC
  discovery contract marker appeared in all eight specialized QEMU profiles
  and remained absent from Normal Boot.
- Production ELF remains 480,328 bytes with 1,807,775-byte PT_LOAD memory
  union and 1,425,408 allocated NOBITS bytes. Stack high-water remains
  23,736 bytes with 41,544 bytes minimum headroom.
- Begin Gate A.2.1 as a read-only preflight for fixed window
  `0xffff_fe00_0000_0000`, one leading/trailing guard, all translations absent,
  IF clear and unchanged CR3/CR4/features. The new module is QEMU-feature-only.
- The preflight performs no active PTE mutation, allocation, TLB invalidation,
  MSR or volatile MMIO access. Gate A.2.2 remains a separate transaction
  implementation and acceptance gate; Gate B remains blocked.

## Unreleased — WP05 Gate A.1 Local APIC Max LVT field-width correction

- CI Run `49332299987` passed on source commit
  `768681c438bfaab48c1ed0dd5b92ac0507c2ac93`: 410 Python regressions,
  Project Metadata, both Rustfmt workspaces, dependency governance
  (86 packages, zero policy failures), Memory Core, Hosted Platform, Clippy,
  Kernel Release, ELF/W^X, both ISOs and all nine QEMU profiles.
- The APIC discovery contract marker passed in all eight specialized QEMU
  profiles; Normal Boot correctly omitted the validation-only feature.
- A subsequent independent review of Intel SDM Vol. 3A §12.4.8, Figure 12-7,
  found a field-width defect not caught by the tests: Max LVT Entry is bits
  23:16 (eight bits), not bits 22:16 (seven bits). Bit 23 is valid field data;
  EOI-broadcast suppression is bit 24; bits 31:25 are reserved.
- Correct the decoder mask to `0x01ff_00ff`, extract `(raw >> 16) & 0xff`,
  accept bit 23, test the full 0..=255 index and 1..=256 count, and continue
  rejecting bits 25..31. The Rust and Python contracts now include the
  regression.
- Gate A.1 is not accepted yet despite the green CI: the prior contract
  encoded the same incorrect seven-bit assumption. Require a new exact-commit
  Rustfmt/build/ELF/ISO/all-nine-QEMU run before acceptance.
- The decoder remains QEMU-feature-only. No MMIO, volatile access, MSR access,
  active-root mapping, TLB/CR3 mutation, interrupt operation or permanent
  Production BSS/heap change is introduced.

## Unreleased — WP05 Gate A.1 Rustfmt-only correction (CI #298)

- CI Run `49328703192` tested exact source commit
  `d6a193017c27901d05e6e59e59194330f1222f4d`
  (`feat(apic): add pure APIC register decoders and GSI topology contracts`).
- All 410 Python repository regressions and Project Metadata passed.
- Kernel workspace Rustfmt failed only on canonical line wrapping in
  `interrupts/apic_discovery.rs` and `interrupts/apic_discovery/contract.rs`;
  Hosted Platform Rustfmt passed. No Rust compiler, ELF, ISO or QEMU step ran.
- The candidate correction applies only the exact formatting changes reported
  by Rustfmt 1.100.1. Decoder logic, supported versions, reserved-bit masks,
  GSI arithmetic, fixed capacities, feature gating and runtime behavior are
  unchanged.
- The formal dependency-license audit is downstream of Rustfmt and did not run.
  The pre-toolchain diagnostic printed during the Python regression step
  reported `cargo metadata unavailable` and zero packages; it is not a
  dependency-policy result. The uploaded governance artifact contains only
  `platform/Cargo.lock`, not a resolved license report.
- Exact-commit Rustfmt, dependency governance, Rust builds, ELF/W^X, ISO and all
  nine QEMU profiles remain required before Gate A.1 can be accepted.

## Unreleased — B2.1 WP05 Gate A.1 pure APIC decoders and GSI topology candidate

- Start WP05 only after exact-commit acceptance of WP04 in CI Run
  `49309782137` on `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`.
- Add QEMU-feature-only pure Local APIC Version, IOAPIC ID/Version and checked
  inclusive GSI-range decoders. Current support policy: integrated Local APIC
  versions `0x10..=0x15`; IOAPIC versions `0x11` and `0x20`; exact maximum
  redirection index 23 for `0x11` and 119 for `0x20`.
- Decode version-specific IOAPIC bit 15 correctly: reserved on 82093AA `0x11`,
  PCH Scratchpad in ID and PRQ in Version on `0x20`; capture but do not modify
  either PCH flag. Reject all other reserved bits, unsupported versions,
  IOAPIC/MADT ID mismatch, snapshot-count mismatch, GSI overflow and overlapping
  inclusive intervals. Adjacent intervals are accepted.
- Add an allocation-free fixed-capacity range set and QEMU boot-time contract
  tests behind `qemu-buddy-page-table-test`. Default Normal Boot and Production
  ELF do not include the new module or its contract test.
- Local validation: 410 Python repository tests and Project Metadata passed.
  Rustfmt/Cargo are unavailable locally, so exact-commit Rustfmt/build/QEMU
  acceptance remains pending.
- No MMIO, volatile access, RDMSR/WRMSR, active-root mapping, TLB invalidation,
  CR3/CR4 mutation, interrupt masking/enabling, IOAPIC selector write or
  hardware register access is introduced.

## Accepted — B2.1 WP04 detached APIC UC mapping (CI #296)

- Exact accepted source commit `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`;
  GitHub Actions Run `49309782137` passed all gates and all nine QEMU profiles.
- The detached APIC mapping marker passed in all eight applicable specialized
  profiles. No active-root MMIO or volatile APIC/IOAPIC access is authorized.

## Unreleased — WP04 APIC import-order Rustfmt correction (CI #295)

- CI Run `49306064895` tested commit
  `1ce852f88903fb92d1d8b937954255415ffc1ed1`
  (`fix(apic): resolve detached mapping architecture imports`).
- All 403 Python repository regressions passed, including the nested-module
  import-path regression, and Project Metadata passed.
- Kernel workspace Rustfmt failed only because the two valid import groups in
  `src/arch/x86_64/interrupts/apic_mapping.rs` were ordered differently from
  rustfmt's canonical output. Hosted Platform Rustfmt passed.
- Apply the exact formatting-only reorder: `use super::super::{...}` for
  x86_64 sibling modules first, followed by `use super::{...}` for
  interrupts-local APIC types. No import path, executable logic, mapping,
  permissions, rollback, CR3/TLB, allocator ownership or resource capacity
  changes.
- The supplied dependency-governance artifact contains only
  `platform/Cargo.lock`; it does not contain a resolved license report.
  Dependency governance, Memory Core, Hosted Platform tests, Clippy, Kernel
  Release, ELF/W^X, ISO and all QEMU profiles did not run because Rustfmt
  stopped the workflow.
- WP04 remains unaccepted. After formatting passes, run the complete workflow
  and require the exception build plus all eight applicable specialized QEMU
  profiles before acceptance.

## Unreleased — WP04 nested APIC module-path correction (CI #294)

- CI Run `49303399454` tested source commit
  `d148540af2bb71d7902739b6595b848983019138`
  (`fix(apic): finish canonical formatting for detached mapping`).
- Both Rustfmt workspaces, dependency governance (86 packages; zero policy
  failures), Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X,
  Normal ISO and Normal QEMU boot passed.
- The first feature-gated `qemu-exception-test` kernel build failed because
  `apic_mapping.rs` imported `cpu`, `paging_build`, `paging_inspect` and `pat`
  from its immediate parent `interrupts` instead of the sibling `x86_64`
  module. The `E0599` at `existing.is_some()` is downstream of the unresolved
  `DetachedPageTable` import and must be re-evaluated after correcting paths.
- Resolve those four architecture modules through `super::super`; keep
  `apic_base`, `ApicAliasAuditSet`, `ApicResourceRegistry`, `MmioPage` and
  `APIC_ALIAS_RECORD_CAPACITY` in the immediate `super` namespace.
- Add a repository regression for the nested-module import boundary. No
  mapping algorithm, permissions, rollback, page-table mutation, CR3/TLB,
  allocator ownership or static resource capacity is changed.
- The normal QEMU profile does not enable the Buddy experiment; it proves the
  regular boot path only. WP04 remains unaccepted until the exception build
  and all eight applicable specialized QEMU profiles pass.

## Unreleased — WP04 follow-up Rustfmt correction (CI #293)

- CI Run `49300753438` tested source commit
  `c92da568654ebc453ca2f123faadc387726a962f` and passed all 402 Python
  regressions plus Project Metadata, but Kernel workspace Rustfmt still failed.
- The exact remaining Rustfmt diff is limited to
  `src/boot/orchestrator/buddy_experiment.rs`; `apic_mapping.rs` no longer
  appears in the CI formatting diff.
- Apply only the six call-wrapping changes shown in the WP04 correction patch.
  No runtime logic, APIC/MMIO mapping, rollback, page-table, CR3, TLB, allocator
  ownership or resource-capacity behavior changes.
- Hosted Platform Rustfmt passed. Dependency governance, Memory Core,
  Hosted Platform tests, Clippy, Kernel Release, ELF/W^X, ISO and QEMU did not
  run because the Kernel Rustfmt step failed.
- Local Python regression and Project Metadata checks pass after this
  formatting-only correction. Exact-commit Rustfmt and all later CI gates
  remain pending.

## Unreleased — WP04 detached APIC mapping Rustfmt correction

- Correct the two Kernel workspace formatting mismatches reported by exact-commit
  CI Run `49296231505` in `apic_mapping.rs` and `buddy_experiment.rs`.
- No executable logic, mapping permissions, rollback behavior, allocator state,
  CR3 behavior, TLB behavior or resource capacities are changed.
- The failed run passed all 402 Python regressions and project metadata checks;
  Kernel Rustfmt stopped the workflow before dependency governance, Kernel Build, ELF/W^X, ISO or QEMU.
- Dependency governance did not run; the supplied governance artifact contains
  only `platform/Cargo.lock`, not the dependency-license report.
- The corrected candidate passes 402/402 Python regressions and Project Metadata
  locally. Exact-commit Rustfmt, Kernel Build and nine-profile QEMU acceptance
  remain pending.

## Unreleased — B2.1 WP03 accepted; WP04 detached APIC mapping candidate

- Accept WP03 from exact-commit CI Run `49281404088` on source commit
  `e1b0646aa23f17ea579a9b8846f863e4a100e74b`; all 395 Python regressions,
  Rustfmt, dependency governance (86 packages; zero policy failures), Memory
  Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO and nine QEMU
  profiles passed.
- Add a QEMU-only WP04 candidate that refreshes active table-frame inventory,
  IA32_PAT and all APIC-page aliases after the Buddy HHDM NX transaction, then
  maps/translates/unmaps actual APIC resource pages in a detached root with
  duplicate-map rollback and empty-workspace proof.
- No CR3 activation, TLB invalidation, device-register access, volatile MMIO
  dereference or permanent APIC workspace is introduced.

## Unreleased — WP03 module-path compile correction

- Fix the nested APIC snapshot module's import of `CpuFeatures` to resolve
  through the `x86_64` parent module.
- Add a source regression assertion for the module path.
- CI Run `49279378447` passed pre-build gates and dependency audit (86 packages,
  zero policy failures) but Kernel Release stopped at E0432; QEMU remains pending.

## Unreleased — WP03 APIC base field and WBS governance corrections

- Restrict IA32_APIC_BASE's APIC Base field to architectural bits 35:12;
  reject bits 36:63 as reserved regardless of MAXPHYADDR.
- Add decoder contract cases for valid bit 35 and reserved bits 36 and 51.
- Refine WBS uniqueness regression to distinguish summary-table rows from
  detailed package headings while preserving uniqueness within each form.
- WP03 remains a candidate pending exact-commit Rust/QEMU CI.

## Unreleased — B2.1 WP03 read-only IA32_APIC_BASE snapshot candidate

- Adds a CPUID.APIC-gated read-only IA32_APIC_BASE (`0x1B`) capture.
- Decodes Disabled, xAPIC and x2APIC modes and rejects the invalid EN/EXTD
  combination, unsupported x2APIC, reserved bits and non-BSP execution.
- Reconciles the physical base with the validated MADT Local APIC address.
- Adds pure decode contract tests; no WRMSR, APIC register access, MMIO,
  page-table mutation, CR3 change or interrupt enablement.
- Exact-commit CI acceptance is pending.

## Accepted — B2.1 WP02 active-root APIC alias inventory (CI Run `49262902548`)

- Exact source commit: `2c0d2572b37373f5941bac6a5b6c76935d516908`.
- Complete active-root alias inventory is performed after page-table frame
  inventory and reconciled against one read-only PAT snapshot.
- Normal QEMU found complete empty alias sets for Local APIC and IOAPIC pages;
  both received page-bound tokens using UC selector 3.
- The bounded 32-record workspace is reused per page and consumes 1,792 bytes
  of temporary stack storage, with no new permanent BSS or heap allocation.
- All 391 Python regressions, both Rustfmt workspaces, 86-package license audit,
  Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO, resource
  inventories and all nine QEMU profiles passed.

## Accepted — B2.1 WP01 APIC resource registry (CI Run `49253447815`)

- Preserve canonical alphabetical Orchestrator module order.
- Keep `CapturedBootState` and `CpuBootstrapState` at their established compact
  shapes; capture the read-only BSP CPUID identity inside the non-inlined APIC
  resource phase instead.
- Remove the duplicated machine-readable WBS identifier.
- Exact-commit CI passed repository regressions, Rustfmt, dependency governance,
  Kernel Release, ELF/W^X, resource inventory and all nine QEMU profiles.

## Accepted — B2.1 WP01 APIC candidate-resource registry

- Added a bounded, allocation-free candidate registry for the Local APIC page
  and up to eight IOAPIC pages, sourced from the validated MADT.
- Reconciles the boot processor's CPUID APIC capability and APIC ID with the
  MADT's enabled processor records; checks physical address width, 4 KiB
  alignment, normalized memory-map integrity and non-Reserved overlaps.
- Rejects duplicate IOAPIC IDs/GSI bases and overlapping APIC pages.
- Adds candidate-only boot diagnostics and a boot-executed contract test.
- Exact-commit CI Run `49253447815` passed; Normal QEMU identified the Local
  APIC and IOAPIC candidate pages. No APIC-base MSR access, MMIO, port I/O,
  CR3 transition, PIC/LINT masking or interrupt enablement was performed.

## Accepted — B2.0C PAT discovery and detached UC MMIO mapping (CI Run `49213185875`)

- Exact accepted source commit: `ae285068c3d1fa332235ec52b9c89e31d2761151`;
  stable WBS: `ZYR.02.01.01.004`; ADR-043 accepted for this staged boundary.
- Added CPUID.PAT detection, guarded read-only IA32_PAT capture, typed decoding
  of all eight PAT entries, exact-UC selection, PAT selector inspection for
  4 KiB and large leaves, complete-alias inventory API and a PAT-bound audit
  token for a separate detached 4 KiB supervisor-only NX UC MMIO mapping.
- Ordinary borrowed-RAM mapping APIs remain prohibited for MMIO/device memory.
- Python repository regressions: 378/378. Host Memory Core: 89 plus one
  compile-fail Doc Test. QEMU telemetry Memory Core: 90 plus one compile-fail
  Doc Test. Hosted Platform: 33 tests. Dependency governance: 86 packages,
  zero policy failures. Both Rustfmt workspaces, both Clippy jobs, Kernel
  Release, ELF/W^X, resource inventory and ISO passed.
- QEMU passed all nine profiles. PAT policy contract passed 9/9; the synthetic
  detached UC MMIO round-trip passed 8/8 applicable specialized profiles.
  Normal QEMU captured PAT raw `0x0000010500070406`, exact-UC index 3.
- Stack high-water: 23,752 bytes; minimum headroom: 41,528 bytes across 615
  observations. PMM peak: 517 frames; Buddy peak: 15 frames / five blocks;
  peak occupied free-block slots: 57.
- Production ELF: 461,040 bytes; PT_LOAD memory union: 1,810,711 bytes;
  allocated NOBITS: 1,425,408 bytes. The 139,264-byte Buddy test-memory and
  alias-inventory workspaces exist only in the validation build.
- **Validation boundary:** the QEMU fixture uses a synthetic audit token. It
  does not exercise a live active-root alias inventory, activate CR3,
  dereference the synthetic device address or access real hardware. No PAT
  writes, MTRR changes, APIC/IOAPIC activation, IRQ enablement, timer access or
  Production CR3 activation are authorized. The 256 MiB QEMU guest is not a
  minimum-RAM support claim.


## Accepted — B2.0B.2 modular ACPI MADT/FADT snapshots (CI Run `49159012712`)

- Exact source commit: `62c5bab0ecb6cb87e54a66773378b3601856c60c`; stable WBS: `ZYR.02.01.01.003`.
- Added bounded, allocation-free SDT, MADT and FADT parser modules and a
  pointer-free 3,008-byte BSS-backed platform snapshot.
- Captured x86 processor/APIC topology, IOAPIC descriptors, interrupt-source
  overrides, NMI metadata and legacy/extended PM-timer facts.
- Exact-commit CI passed 363 Python regressions, 89 host Memory Core tests,
  90 telemetry Memory Core tests, 33 Hosted Platform tests, 86-package
  dependency governance, both Rustfmt workspaces, both Clippy jobs,
  Kernel Release, ELF/W^X, ISO and all nine QEMU profiles.
- Normal QEMU validated one processor, one IOAPIC, five overrides and
  available 24-bit PM-timer metadata; consumed-table checksums were valid.
- Stack high-water: 23,752 bytes; minimum headroom: 41,528 bytes across
  nine profiles. PMM peak: 517 frames; Buddy peak: 15 frames / five blocks.
- No APIC, MMIO, IRQ, timer access, interrupt enablement or Production CR3
  activation is introduced. Production CR3 remains NO-GO.

## Accepted — K-04F2 test-only CR3 rollback and post-resume retention audit (CI Run `49119570605`)

- Exact source commit: `d8ca3377e953639b5480c11596c438aa84432b6a`.
- Extracted the test-only CR3 transition into `cr3_rollback.rs` with a typed
  `Cr3RollbackInputs` context. The module and call site remain gated by
  `qemu-cr3-rollback-test`.
- Kept the generic `post_allocator_pre_transition` Stack checkpoint in the
  unconditional orchestrator so Normal Boot and CR3 validation both emit it.
- Preserved the controlled candidate-root switch, #UD/IRETQ rollback, old-root
  verification, 512 retained candidate page-table frames and post-resume audit.
- Run passed 341 Python regressions, Rustfmt in both workspaces, the 86-package
  license audit with zero policy failures, Memory Core (89 + one compile-fail
  Doc Test), telemetry Memory Core (90 + one compile-fail Doc Test), the
  freestanding check, 33 Hosted Platform tests, both Clippy jobs, Kernel
  Release Build, ELF/W^X, ISO and all nine QEMU profiles.
- All four Capacity Fallback profiles restored PMM and passed real
  allocation/release probes. The CR3 post-resume audit reported `failure_mask=0`.
- Stack telemetry recorded 598 checkpoints, 16,248-byte maximum observed
  high-water and 49,032-byte minimum headroom. Production CR3 activation remains
  NO-GO with the existing `RollbackMechanismNotVerified` blocker.

## Candidate correction — K-04F3 read-only candidate-root inspection

- CI Run `49137176711` on `85cd5d2dde3d1012502a772bc1935cfe1fabfa99` passed
  349 Python regressions, metadata/whitespace, both Rustfmt workspaces,
  dependency governance, host/platform tests and Clippy.
- The production Kernel, ELF/W^X, ISO, Normal QEMU, Exception QEMU and IST QEMU
  passed. The feature-gated CR3 rollback Kernel build failed with two E0596
  errors because `DetachedPageTable::translate` requires `&mut self` while
  the K-04F3 retention phase must retain an immutable candidate borrow.
- The correction adds a feature-gated read-only `PageTableInspector::for_root`
  and uses it for candidate kernel/Stack translations. No CR3 transition,
  allocator ownership, candidate-frame retention or production activation
  policy is changed.
- Local Python regressions: 350/350; focused K-04F3 regressions: 10/10;
  metadata check passed. Rustfmt, Cargo, Clippy, ELF/W^X, ISO and all nine
  QEMU profiles require exact-commit CI and remain pending.

## Candidate — K-04F3 post-resume retention-audit extraction

- Base: accepted K-04F2 source commit
  `d8ca3377e953639b5480c11596c438aa84432b6a`, CI Run `49119570605`.
- Move the read-only post-IRETQ retention audit into a separately gated
  `cr3_retention_audit.rs` module with a typed immutable context.
- Keep the transition module responsible for preconditions, rollback arming,
  controlled #UD/IRETQ and original-root resume verification.
- Preserve all ten failure-mask predicates, per-condition diagnostics,
  candidate-frame retention, PMM/claim/interrupt checks and the final
  `post_cr3_rollback` Stack checkpoint.
- Do not reclaim candidate frames, mutate allocator ownership, write CR3, enable
  interrupts or change production activation policy. Exact-commit CI pending.

## Accepted — K-04F1 final Bootstrap Stack watermark and terminal dispatch (CI Run `49106054451`)

- Exact source commit: `f74fa73b8d601031d04470b73022cfba5b9f294c`.
- Extracted final Bootstrap Stack audit, final watermark diagnostics,
  feature-gated IST/exception dispatch, normal completion marker and terminal
  halt into `terminal_checks.rs`.
- Strict Rustfmt passed for Kernel and Hosted Platform workspaces.
- Dependency governance inspected 86 packages with zero policy failures.
- Python repository regressions: 329/329; Memory Core: 89 tests plus one
  compile-fail Doc Test; telemetry Memory Core: 90 tests plus one compile-fail
  Doc Test; Hosted Platform: 33 tests; freestanding check passed.
- Kernel release build, ELF/W^X, ISO and all nine QEMU profiles passed.
- Final Bootstrap Stack report: 16,248-byte maximum observed high-water and
  49,032-byte minimum headroom across nine profiles. Production CR3 activation
  remained NO-GO.

## Accepted — K-04E3 capacity-only PMM reconstruction and fallback (CI Run `49092878594`)

- Exact source commit: `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`.
- Resolved the E0502 claim-workspace borrow conflict by consuming and dropping
  the reversible Buddy claim set before the independent post-drop atomic-word
  audit. PMM reconstruction remains after both checks.
- Strict Rustfmt, repository metadata/whitespace, 322 Python regressions,
  host/freestanding Memory Core checks, Hosted Platform tests, both Clippy
  jobs, Kernel release build, ELF/W^X, ISO and all nine QEMU profiles passed.
- Dependency governance inspected 86 packages with zero policy failures.
- All four capacity-fallback profiles restored PMM and passed a real allocation
  and release probe with `committed=0 restored=1`.
- The CR3 rollback profile passed its post-resume retention audit while
  retaining 512 candidate frames. Production CR3 activation remains NO-GO.
- The nine-profile Bootstrap Stack report measured a 16,408-byte maximum
  high-water and 48,872-byte minimum headroom. These are observed QEMU
  bootstrap-stack values, not a worst-case guarantee for future SMP, threads,
  user stacks or other hardware.
- The normal production ELF has a 446,544-byte file size, 1,421,312 allocated
  NOBITS bytes and a 1,805,207-byte PT_LOAD memory union. The 1 MiB Buddy
  free-block metadata workspace still has a source-derived requirement of
  64,952 of 65,536 slots; this is not live occupancy.

## Accepted — R-01D5 runtime PMM/Buddy high-water telemetry (CI Run `49028232128`; revalidated `49119570605`)

- Baseline: accepted CI #245, source
  `7105d702bce882df36d9ffe6b4a3526e351ce9d2`.
- Add feature-gated PMM high-water counters on the persistent physical-domain
  owner, preserving observations across reversible PMM reconstruction.
- Add per-zone Buddy peak counters and directly tracked aggregate multi-zone
  peaks after successful allocation/release operations.
- Keep all counters and serial reporters out of the default production build;
  enable them in normal and specialized QEMU validation builds.
- Add a nine-profile collector that requires the profile-specific PMM and Buddy
  scopes, reconciles manager inventories and allocation/release event totals
  against every zone, rejects duplicate or out-of-range records, and publishes
  complete per-zone high-water tables plus separate capacity-fallback and
  CR3-rollback observations.
- Derive Buddy release-side free-block occupancy from the previous count,
  coalesced-slot count and inserted block, avoiding an extra full metadata scan
  in telemetry builds. Add coalescing and event-reconciliation regressions.
- Accepted at exact source commit
  `49d77ee7ea1101d40dbfba8665e2a8e073717e26`; GitHub Actions Run
  `49028232128` passed all nine QEMU profiles. Run `49119570605` revalidated
  the telemetry with 517 PMM peak frames, 15 Buddy peak frames, 5 peak blocks
  and 58 peak occupied free-block slots.
- The nine-profile report records a 517-frame PMM peak, a 15-frame Buddy peak,
  59 peak free-list slots, and 48,712–50,592 bytes of final Bootstrap Stack
  headroom. These are observed test-profile values, not minimum-RAM support
  claims or future interrupt/SMP/thread-stack guarantees.
- No allocator algorithm, metadata capacity, ownership, rollback, PMM fallback
  or production CR3 behavior was changed by this telemetry work.

## Accepted — K-04D5 detached lifecycle and NX transaction (CI Run `49020361480`)

- Exact source commit:
  `0bd2b5fae3ba553b0b00ebabc803e905470a07f1`.
- Extracted detached page-table ownership/reclaim/reuse and registered
  address-space destruction into `detached_lifecycle.rs`; isolated the existing
  Buddy page-table experiment orchestration in `buddy_experiment.rs`.
- Preserved all lifecycle, HHDM NX, TLB invalidation, injected rollback and
  Stack checkpoint contracts. All nine QEMU profiles passed.
- Production CR3 activation remains NO-GO.

## Accepted — K-04E1 typed final allocator handoff preflight (CI Run `49028232128`)

- Exact source commit: `49d77ee7ea1101d40dbfba8665e2a8e073717e26`.
- Extract final PMM quiescence evidence and its stable six-bit diagnostic
  reporting into `final_allocator_handoff.rs`.
- Extract exact handoff-domain parity checks and source-derived Buddy inventory
  validation, including fail-closed diagnostics.
- Preserve the caller-owned unsafe PMM-domain transfer, exclusive zone claims,
  prepared batch, one-way Buddy commit, post-commit probes and capacity-only
  fallback boundaries.
- Exact-commit CI passed 303 Python regressions; host Memory Core (89 tests
  plus one compile-fail Doc Test); telemetry Memory Core (90 tests plus one
  compile-fail Doc Test); 33 Hosted Platform tests; 86 dependency packages
  with zero policy failures; strict Rustfmt; freestanding checks; both Clippy
  jobs; Kernel build; ELF/W^X; ISO; and all nine QEMU profiles.
- Final Bootstrap Stack headroom was 48,584 bytes minimum. PMM peak was 517
  frames and Buddy peak was 15 frames. Production CR3 activation remains NO-GO.

## Accepted — K-04E2 one-way Buddy commit and post-commit runtime validation (CI Run `49066270803`)

- Base: accepted K-04E1 source commit
  `49d77ee7ea1101d40dbfba8665e2a8e073717e26`, CI Run `49028232128`.
- Exact accepted source commit:
  `e0dcf99cfa87fe8e7980e364528ba03291d10fe7`.
- Extract the infallible prepared-batch `commit()` boundary and ownership
  diagnostics into `buddy_commit.rs`.
- Move post-commit accounting, frame allocation/release probe, multi-order
  stress/coalescing and committed-zone inventory into the typed phase.
- Return the committed manager to the orchestrator; keep capacity-only PMM
  reconstruction outside this phase for K-04E3.
- Exact-commit CI passed 312 Python regressions; host Memory Core (89 tests
  plus one compile-fail Doc Test); telemetry Memory Core (90 tests plus one
  compile-fail Doc Test); 33 Hosted Platform tests; dependency governance
  (86 packages, zero policy failures); strict Rustfmt; freestanding checks;
  both Clippy jobs; Kernel build; ELF/W^X; ISO; and all nine QEMU profiles.
- The cross-profile report recorded 16,552 bytes maximum Bootstrap Stack
  high-water and 48,728 bytes minimum headroom. Runtime telemetry recorded a
  517-frame PMM peak, 15-frame Buddy peak, five peak Buddy blocks and 59 peak
  occupied free-block slots.
- Preserve the irreversible ownership boundary: PMM restoration remains
  forbidden after commit. Production CR3 activation remains NO-GO.

## Accepted — K-04E3 capacity-only PMM reconstruction and fallback extraction (CI Run `49092878594`)

- Initial implementation base: accepted K-04E2 source commit
  `e0dcf99cfa87fe8e7980e364528ba03291d10fe7`, CI Run `49066270803`.
- The first full Kernel build attempt, CI Run `49091159629` at source commit
  `4eeaaf62199ae38764d46c72fdeaa0ff0504caea`, passed 322 Python regressions,
  strict Rustfmt, the 86-package dependency-license audit, Memory Core and
  Hosted Platform tests, and both Clippy jobs, but stopped at Kernel compile
  error E0502 in the capacity-fallback claim cleanup path. QEMU and ELF/ISO
  validation did not run.
- Root cause: the caller passed `final_claim_set` and an immutable slice of
  `handoff_claim_words` in the same call. The claim set still held the exclusive
  workspace borrow created by `claim_zone_plans`, so the immutable borrow
  conflicted with it.
- Correction candidate: consume and drop `final_claim_set` in
  `release_and_audit_claim_set(final_claim_set)`, then perform the independent
  post-drop atomic-word audit in a separate
  `audit_released_claim_words_or_halt(&handoff_claim_words[..])` call, and only
  then reconstruct PMM. This preserves the required order: claim-set drop,
  post-drop audit, domain recovery.
- Preserve exact late-PMM accounting, frame-size and reservation-count parity,
  zeroed reconstructed allocator state, and the allocation/release probe.
- Keep the four existing QEMU capacity-fault profiles and their
  `committed=0 restored=1` acceptance contract. Only `WorkspaceCapacity` may
  enter recovery; layout, arithmetic, ownership, plan and claim errors remain
  fail-closed.
- Accepted at exact source commit
  `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`; Run `49092878594` passed strict
  Rustfmt, the complete test suite, Kernel/ELF/W^X/ISO and all nine QEMU
  profiles. All four capacity recovery profiles passed with
  `pmm_probe=1 committed=0 restored=1`.

## Accepted — R-01D3 compact Buddy free-block slots (ADR-039; CI Run `49020361480`)

- Baseline: exact accepted CI #242, source
  `eb7ec8ed4101945cfc195fbbf256cf6baf51a504`.
- Replace the 24-byte `Option<FreeBlock>` slot with a 16-byte `repr(C)` record
  containing `start_frame: u64`, `order: u8` and `occupied: bool`.
- Reduce the 65,536-slot static array from 1,572,864 bytes to 1,048,576 bytes,
  saving 524,288 bytes (512 KiB).
- Keep the slot capacity, source-derived required count, allocation algorithm,
  split/merge preflight, corruption checks, PMM fallback and ownership semantics
  unchanged. Current source-derived requirement is 64,952 of 65,536 slots (99.11%); 584 slots remain.
- Add a compile-time size assertion, Rust slot-layout regression and Python
  source/registry/accounting regressions. Update metadata accounting to 16-byte
  elements.
- Accepted at exact source commit
  `0bd2b5fae3ba553b0b00ebabc803e905470a07f1`; CI Run `49020361480` passed the
  compact-slot regressions, memory-core checks, strict Rustfmt, Kernel/ELF
  inventory and all nine QEMU profiles. The resource report confirms 64,952
  required slots out of 65,536 (99.11%), so capacity reduction is not proposed.

## Accepted — K-04D4 read-only activation-readiness extraction (CI #242)

- Exact accepted source commit:
  `eb7ec8ed4101945cfc195fbbf256cf6baf51a504`.
- GitHub Actions run `48826805732` / CI #242 succeeded on 2026-12-11 in
  2m 33s and passed all nine QEMU profiles.
- Extracted the existing candidate-root readiness audit into the non-inlined
  `src/boot/orchestrator/activation_readiness.rs` phase with typed borrowed
  inputs and returned readiness evidence.
- Preserved CPU/CR3 snapshot comparisons, bootstrap Stack range/headroom,
  IDT/GDT mappings and selector state, ring-0 code descriptor validation,
  exception/IST policy, HHDM reachability and allocator mapping dependencies.
- Preserved the expected normal-boot `NO-GO` decision with exactly one
  `RollbackMechanismNotVerified` blocker. The CR3 rollback test is a test-only
  post-switch rollback probe; production CR3 activation remains NO-GO.
- CI #242 passed 256 Python repository regressions, 88 host memory-core tests
  plus one compile-fail Doc Test, 33 hosted-platform tests, dependency
  governance for 86 packages with zero policy failures, strict Rustfmt,
  freestanding checks, both Clippy jobs, Kernel build, ELF/W^X, ISO and all
  nine QEMU profiles.

## Accepted — R-01D2A cross-profile runtime workspace report revalidated (CI #242)

- Exact accepted source commit:
  `eb7ec8ed4101945cfc195fbbf256cf6baf51a504`.
- GitHub Actions run `48826805732` / CI #242 succeeded in 2m 33s.
- Cross-profile maxima include 663 reservation records, 60 Buddy zones,
  64,769 source-derived free-block slots, 1,052 bitmap words, 9,600 prepared
  and committed descriptor bytes, 10 candidate table-frame tokens, 32 alias
  audit records, 653 critical mappings and 633 critical pages.
- The report distinguishes snapshots and source-derived requirements from
  temporal allocator high-water measurements. Peak-concurrent PMM/Buddy
  occupancy remains unavailable.
- Bootstrap Stack report: 16.37 KiB highest observed high-water and 47.38 KiB
  lowest headroom across the nine profiles. No stack resize or allocator
  capacity change was made by this reporting update.

## Accepted — R-01D2A cross-profile runtime workspace observations (CI #238)

- Exact accepted source commit:
  `43eb48197af3a980752e6eb17d83742efa77b4e3`.
- GitHub Actions run `48800679320` / CI #238 succeeded on 2026-12-11 in
  2m 37s and passed all nine QEMU profiles.
- The host-side report aggregates existing reservation, PMM, Buddy-plan,
  descriptor-preflight, page-table-token, physical-alias and critical-mapping
  diagnostics across all nine profiles.
- Cross-profile maxima include 663 reservation records, 59 Buddy zones,
  64,770 source-derived free-block slots, 1,051 bitmap words, 9,440 descriptor
  bytes and 653 critical-mapping records. These are profile observations and
  source-derived requirements, not allocator peak occupancy.
- Published `runtime-workspace-observations.json` and
  `runtime-workspace-observations.md` in the resource-footprint artifact and
  CI summary. No Kernel counter, allocator capacity, ownership transition or
  production CR3 activation changed.
- CI #238 passed 245 Python repository regressions, 88 host memory-core tests
  plus one compile-fail documentation test, 33 hosted-platform tests, 86
  dependency packages with zero policy failures, strict Rustfmt, freestanding
  checks, both Clippy jobs, Kernel build, ELF/W^X, ISO and all nine QEMU
  profiles.

## Accepted — R-01D1 Bootstrap Stack high-water report (CI #237)

- Exact accepted source commit:
  `ef431d0d01b49abd6bec2fcc55f1f6e35b6f60f2`.
- GitHub Actions run `48773439308` / CI #237 succeeded on 2026-12-11 in
  2m 19s and passed all nine QEMU profiles.
- The host-side report aggregates 627 validated Bootstrap Stack phase
  observations. Highest observed high-water was 16.29 KiB; lowest headroom
  was 47.46 KiB; largest phase increment was 6.83 KiB.
- `stack-high-water.json` and `stack-high-water.md` are published in the
  resource-footprint artifact and CI summary.
- Allocator peak-concurrent occupancy remains unavailable; no Kernel runtime
  counter, stack resize or allocator behavior changed.

## Accepted — R-01C physical-memory accounting (CI #236)

- Exact accepted source commit: `297a3e3f889b83a161424bd1faffdfccacef230e`
  (`test(perf): add physical memory accounting report`).
- GitHub Actions run `48767814294` / CI #236 succeeded on 2026-12-11 in 1m 40s;
  the Kernel/QEMU job completed in 1m 36s.
- Added a host-side collector that reconciles normalized memory-map
  categories, reservation records, aligned PMM frame totals, bootloader reclaim,
  active page-table ownership, HHDM coverage, Buddy metadata and committed-zone
  accounting against the static workspace registry.
- Published `physical-memory-accounting.json` and
  `physical-memory-accounting.md` in the existing resource-footprint artifact
  and CI job summary. No Kernel runtime instrumentation, allocator capacity,
  memory ownership or production boot behavior changed.
- The run produced five artifacts, including the 1.48 MB ISO, boot diagnostics,
  full source snapshot, dependency/license report and resource-footprint report.

## Accepted — R-01B static workspace inventory (CI #235)

- Exact accepted commit: `47a99f74d80e5cbf7d418b902d67923e8789158e`
  (`test(perf): inventory static kernel workspaces and tighten CI accounting`).
- CI #235 passed 208 Python repository regressions, 88 host memory-core tests
  plus one compile-fail documentation test, 33 hosted-platform tests, dependency
  governance for 86 packages with zero policy failures, strict Rustfmt,
  freestanding checks, both Clippy jobs, Kernel build, ELF/W^X, ISO and all nine
  QEMU profiles.
- Added a curated registry for 23 significant static objects and a CI check for
  exact symbol matching, declared capacity, alignment, overlap and unregistered
  large BSS/data objects.
- The 23 registered objects total 2,080,424 symbol bytes. The Buddy free-block
  workspace is 1.5 MiB; the two one-shot Buddy page-table validation objects
  total 136 KiB. These are static capacities, not live occupancy.
- No allocator capacity, page-table behavior, stack size or production boot
  behavior changed.

## Accepted — Add kernel footprint inventory and dev checks (CI #234)

- Exact accepted commit: `00279fc9d85cd194a615dd07106138a75169aa60`
  (`Add kernel footprint inventory and dev checks`).
- CI #234 passed 199 Python repository regressions, 88 host memory-core tests
  plus one compile-fail documentation test, 33 hosted-platform tests, dependency
  governance for 86 packages with zero policy failures, strict Rustfmt,
  freestanding checks, both Clippy jobs, Kernel build, ELF/W^X, ISO and all nine
  QEMU profiles.
- Added a read-only ELF/load-image inventory with exact ELF identity, PT_LOAD
  file/memory ranges, allocated sections, largest symbols and linker-map hash.
- Baseline: ELF 549,104 bytes; PT_LOAD memory union 2,522,135 bytes; `.bss`
  2,068,480 bytes; bootstrap stack 65,536 bytes. The QEMU guest remains 256 MiB;
  no minimum-RAM support claim is made.
- Added `scripts/dev-check.sh` fast/host/kernel feedback loops. No Kernel runtime
  behavior or memory capacity changed.

## Accepted — K-04D3 detached HHDM population and admission (CI #231)

- Exact accepted commit: `ff6d7d103142d3b46db93bd5d4e63832c03eb2c7`
  (`style(boot): format candidate HHDM audit diagnostic`).
- CI #231 passed 189 Python repository regressions, 88 host memory-core tests
  plus one compile-fail documentation test, 33 hosted-platform tests, 86
  dependency packages with zero policy failures, strict Rustfmt, freestanding
  checks, both Clippy jobs, Kernel build, ELF/W^X, ISO and all nine QEMU
  profiles.
- Final Bootstrap Stack headroom ranged from 48,600 to 49,784 bytes. All nine
  profiles passed detached HHDM population, 2 MiB lifecycle, complete HHDM
  audit, Buddy HHDM admission and candidate-table HHDM reachability.
- Production CR3 activation remains NO-GO.

## Proposed — ADR-038 resource efficiency and adaptive budgets

- Define measured, adaptive resource efficiency as a cross-cutting requirement
  for Kernel, memory management, system services, workloads, Intelligence,
  Device Fabric and build/release engineering.
- Require explicit hierarchical Resource Budget Contracts, per-dimension
  pressure handling, admission control, fairness/anti-starvation, bounded
  recovery and privacy-aware telemetry.
- Keep AI resource recommendations advisory: deterministic local policy
  validates proposals and Kernel mechanisms independently enforce privileged
  limits and security invariants.
- Add adaptive-control stability requirements (validated telemetry,
  hysteresis, cooldown and rate limits) and separate resource classes from
  platform capabilities.
- Add `RESOURCE_BUDGET_CONTRACT_TEMPLATE.md` as a review aid, explicitly not a
  runtime configuration or enforcement claim.
- No minimum-RAM support claim or runtime optimization is introduced by this
  documentation-only proposal. R-01 must establish the measured baseline.

## Accepted — K-04D2 typed critical mapping inventory (CI #228)

- Exact accepted commit: `ddf774b8d63179c9e7e84a96d9330f2d8c2bbd03`
  (`style(boot): format critical mapping inventory inputs`).
- CI #228 passed 178 Python repository regressions, 88 host memory-core tests
  plus one compile-fail documentation test, 33 hosted-platform tests, 86
  dependency packages with zero policy failures, strict Rustfmt, freestanding
  checks, both Clippy jobs, Kernel build, ELF/W^X, Buddy 64 KiB alignment,
  ISO and all nine QEMU profiles.
- Final Bootstrap Stack headroom was 48,616–49,784 bytes. All nine profiles
  preserved the HHDM population/audit, 2 MiB lifecycle, Buddy HHDM admission,
  candidate-table reachability, HHDM NX rollback/commit, PMM reclamation,
  capacity-only fallbacks and test-only CR3 retention audit.
- Production CR3 activation remains NO-GO.

## Candidate — K-04D3 detached HHDM population and admission

- Add `src/boot/orchestrator/candidate_hhdm.rs` and move the existing detached
  HHDM population, 2 MiB lifecycle probe, Buddy HHDM admission audit and
  candidate page-table workspace reachability audit into a non-inlined typed
  phase.
- Preserve the active-root stability precondition, detached-root ownership,
  allocatable memory-map source, reservation source, frame size, zone-plan
  summary, HHDM offset and all checked address/permission invariants.
- Preserve the exact serial/Debugcon diagnostics and the
  `post_candidate_mapping_build` / `post_hhdm_admission` Stack checkpoints.
- Return typed HHDM and candidate-table audit evidence. Do not write CR3,
  invalidate TLBs, mutate the active root, commit Buddy ownership, reclaim
  frames or allocate from the heap.
- Local validation: 189 Python repository regressions pass; project metadata,
  whitespace, patch application and source-manifest checks pass. Rustfmt,
  Cargo, Clippy, Kernel/ELF/ISO and nine-profile QEMU require exact-commit CI.


## Accepted — CI #226 K-04D1 detached page-table workspace return

- Exact accepted commit: `f410b55fcdec99f65f7db90e61b1a5573fcea563`
  (`fix(boot): return detached page-table workspaces for reclamation`).
- CI #226 passed 168 Python regressions, 88 host memory-core tests plus one
  compile-fail documentation test, 33 hosted-platform tests, 86 dependency
  packages with zero policy failures, strict Rustfmt, freestanding checks,
  both Clippy jobs, Kernel build, ELF/W^X, Buddy BSS alignment, ISO and all
  nine QEMU profiles.
- All nine QEMU profiles exited 0. Non-rollback paths zeroed and returned all
  512 candidate page-table tokens, reset the activity bitmap and preserved PMM
  accounting. Test-only CR3 rollback retained candidate frames while active
  and passed the post-resume retention audit. HHDM NX rollback and four Buddy
  capacity-fallback paths passed.
- Final Bootstrap Stack headroom: 48,616–49,784 bytes across all profiles.
- K-04D1 keeps frame zeroing, PMM release, bitmap reset and accounting in the
  orchestrator; the unsafe transfer API only returns the paired workspaces.

## Candidate follow-up — K-04D1 detached workspace return after CI #225

- Exact failed commit: `93155beb08638bf51fa01b8d24674abd2f45538a`
  (`test(boot): align regressions with candidate page-table phase`).
- CI #225 passed all 166 repository Python regressions, project metadata and
  committed-whitespace checks, Rust formatting, dependency governance
  (86 packages; zero policy failures), 88 host memory-core tests plus one
  compile-fail documentation test, freestanding memory-core checks, 33 hosted
  platform tests, and both Clippy jobs.
- Kernel compilation then stopped on two `E0425` errors in
  `src/boot/orchestrator/mod.rs`: the non-rollback reclamation path still
  referenced `critical_table_frames` at the token-return loop and the
  post-reclamation empty-slot audit. The phase extraction had moved the
  mutable token workspace inside `DetachedPageTable`, while the old caller
  still expected a separate local slice.
- The correction adds the explicitly unsafe
  `DetachedPageTable::into_detached_frame_workspaces` transfer API. It returns
  both the token workspace and activity bitmap without requiring the detached
  hierarchy to be empty; the existing orchestrator still owns frame zeroing,
  PMM release, bitmap reset and accounting checks.
- The transfer is guarded by the existing non-rollback CPU paging-state check.
  It does not activate CR3, change mappings, alter NX/TLB state, or move the
  reclamation algorithm into K-04D1.
- The full repository Python suite passes (168/168); project metadata and
  committed-whitespace checks also pass on the candidate source. Rustfmt,
  Cargo/Clippy, Kernel/ELF/ISO and all nine exact-commit QEMU profiles remain
  unverified because the local environment has no Rust toolchain. K-04D1
  remains a candidate.

## Candidate follow-up — K-04D1 regression contracts after CI #224

- Exact failed commit: `83786407629f53478ee620c4f6d194294f69c102`
  (`refactor(boot): extract detached candidate page-table initialization`).
- The initial repository regression suite ran 166 tests: 164 passed and two
  legacy source-level assertions failed.
- `test_boot_phase_split.py` still expected the BSS token-pool initializer and
  activity-bitmap reset inside `run_after_boot_info`.
- `test_critical_table_workspace.py` still expected those operations inside
  `src/boot/orchestrator/mod.rs`.
- K-04D1 intentionally moved both operations into the non-inlined
  `candidate_page_table::initialize` phase. The corrective candidate updates
  the regressions to verify that ownership and the orchestrator's forwarding
  of the paired BSS workspaces.
- Rust toolchain setup, Rustfmt, Cargo, Clippy, Kernel/ELF/ISO and all nine
  QEMU profiles were not reached at this historical point. CI #226 later
  accepted the completed K-04D1 integration.

## Historical candidate — K-04D1 detached candidate page-table workspace initialization (superseded by CI #226)

- Add `src/boot/orchestrator/candidate_page_table.rs` with a non-inlined,
  explicitly unsafe helper for the existing BSS-backed candidate page-table
  token pool and detached-root constructor.
- Preserve the 512-frame workspace, original PMM-issued frame tokens,
  allocator-bound lifetime, active-HHDM preconditions, constructor error path,
  allocation failure diagnostics and original Stack checkpoint.
- Do not build mappings, change permissions, audit aliases, activate CR3,
  invalidate TLBs, reclaim table frames or change Buddy ownership in K-04D1.
- Exact-commit Rustfmt, Rust build, Clippy and all nine QEMU profiles remain
  required before acceptance.

## Accepted — CI #223 K-04C2 Buddy planning and K-04C3 reversible rehearsal

- Exact accepted cumulative source commit:
  `98d3ece8698d10ffd1974ca984f4a0846a5a701c`
  (`style(boot): format Buddy handoff preflight imports`).
- Accept K-04C2 `buddy_planning.rs`: read-only PMM-derived zone summary,
  inventory parity, claim-word calculation and complete metadata-capacity
  preflight.
- Accept K-04C3 `buddy_rehearsal.rs`: temporary PMM-domain handoff,
  source-derived plan validation, exclusive claims, duplicate-claim rejection,
  all-zone prepared-batch preflight, claim cleanup and exact PMM restoration.
- Preserve `WorkspaceCapacity` as the only supported rehearsal skip; all other
  failures remain fail-closed after PMM restoration. The final one-way Buddy
  ownership commit and final capacity fallback remain in the orchestrator.
- CI #223 passed 158 Python regressions, 88 host memory-core tests plus one
  compile-fail Doc Test, 33 hosted-platform tests, 86 dependency packages with
  zero license-policy failures, strict Rustfmt, freestanding checks, both
  Clippy jobs, Kernel build, ELF/W^X and Buddy BSS alignment audits, ISO and
  all nine QEMU profiles.
- All nine QEMU profiles passed. Debugcon confirms batch preflight,
  construction rehearsal and PMM handoff rehearsal; normal profiles pass final
  Buddy ownership/runtime probes, and all four capacity-fallback profiles pass
  PMM restoration/late-quiescence checks. Final Stack headroom was
  48,616–49,784 bytes.
- Non-blocking warning debt remains: 53 Kernel warnings, 4 memory-core library
  warnings, 58 memory-core test-target warnings and 2 warnings each in hosted
  capabilities/device-protocol crates.

## Accepted — CI #218 K-04C1 typed reclaim-map and PMM preparation

- Exact accepted source commit:
  `12202945f9c0137e50004c5bcc29356114d3bcf0`
  (`Format PMM preparation conditions`).
- `pmm_preparation.rs` owns non-inlined `prepare_reclaim_map` and
  `initialize_allocator` operations. The first consumes the one-shot
  `BootInfoSnapshot` and verified reclaim evidence while borrowing the existing
  reservation registry; the second claims the existing one-shot domain owner
  and constructs the initial reservation-aware PMM over the existing BSS
  free-storage workspace.
- Preserve `[RECLAIM]` before exclusive-domain claim and `[PMM]` after
  successful PMM construction, original failure contexts/debug markers,
  restored-PMM construction paths, frame/reservation accounting and all
  ownership invariants.
- CI #218 passed 139 Python repository regressions, 88 host memory-core tests
  plus one compile-fail documentation test, 33 hosted-platform tests, 86
  dependency packages with zero license-policy failures, strict Rustfmt,
  freestanding memory-core checks, both Clippy jobs, Kernel build, ELF/W^X and
  Buddy BSS alignment audits, ISO generation and all nine QEMU profiles.
- Final Stack headroom ranged from 48,184 to 49,448 bytes in the nine profiles;
  all exceeded the 16 KiB engineering target. The 64 KiB Bootstrap Stack and
  256-byte canary were unchanged. K-04C1 is accepted.

## Accepted — CI #216 K-04B2B2 reservation construction extraction

- Exact accepted source commit:
  `c81ba6ba9e6ca07848ee17c5d63ceb49cd5e2be0`
  (`fix(boot): keep snapshot range only in typed reservation evidence`).
- The cumulative source includes K-04B2B1 typed reservation/reclaim audit
  evidence and K-04B2B2 extraction of the writable reservation builder into
  `src/boot/orchestrator/reservation_build.rs`.
- Preserve the existing BSS-backed registry, reservation kinds, owners,
  lifetimes, insertion order, nested same-owner overlap behavior, reporting
  counters and snapshot dependency evidence.
- CI #216 passed the complete workflow, including Kernel build, ELF/W^X,
  ISO generation and all nine QEMU profiles. K-04B2B2 is accepted.

## Accepted — CI #207 K-04B2A typed descriptor-state capture

- Exact pushed commit `a5492129345e744306ae38284d9e279e3b33a84f`
  (`Format orchestrator module declarations`) passed the full workflow in
  2m 9s.
- CI #206 had stopped only at strict Rustfmt with three formatting-only
  differences; CI #207 accepted the corrected module order and formatting.
- 113 Python repository regressions, 88 host memory-core tests plus one
  compile-fail documentation test, 33 hosted-platform tests and 86 dependency
  packages with zero policy failures passed.
- Strict Rustfmt, freestanding memory-core checks, both Clippy jobs, Kernel
  build, ELF/W^X, ISO and all nine QEMU profiles passed.
- Final Stack headroom was 48,072–49,352 bytes; all nine profiles passed the
  16 KiB engineering target. All nine debug-console logs contain the final
  Stack watermark PASS marker and no `[FAIL]` marker.
- K-04B2A is accepted. K-04B2B1/B2 were subsequently accepted in the cumulative CI #216 baseline.

## Resolved history — K-04B2A descriptor-state capture candidate

- Extract descriptor-contract validation, IDTR/GDTR capture, CS/SS/TR/LDTR
  selector reads and active TSS inspection into
  `src/boot/orchestrator/descriptor_state.rs`.
- Return typed `DescriptorStateEvidence` retaining all descriptor values used
  by later preservation, reservation and reclaim audits.
- Preserve read-only behavior, fail-closed LDT/TSS checks, serial/debug markers,
  non-inlined helper boundary and the exact
  `post_descriptor_state_capture` Stack checkpoint.
- Six new focused descriptor-state regressions and the related six
  machine-inventory plus four BootPhaseSplit regressions pass locally.
  Metadata validation and Python compileall pass.
- CI #206 initially stopped at three Rustfmt-only differences. CI #207
  accepted the corrected module formatting and passed the complete workflow;
  K-04B2A is now accepted.

## Accepted — CI #205 K-04B1 read-only machine inventory

- Exact pushed commit `f01a46ffa9e1395175d84aa5aec4e25e6e5b1346`
  (`style(boot): format read-only machine inventory phase`) passed the full
  workflow in 1m 51s.
- 107 Python repository regressions, 88 host memory-core tests plus one
  compile-fail documentation test, 33 hosted-platform tests and 86 dependency
  packages with zero policy failures passed.
- Strict Rustfmt passed with no changed Rust files; freestanding memory-core
  checks and both Clippy jobs completed.
- Kernel build, ELF/W^X, ISO and all nine QEMU profiles passed. Final Stack
  headroom was 48,168–49,448 bytes; the 16 KiB target passed in every profile.
- All nine debug-console logs contain the final Stack watermark PASS marker
  and no `[FAIL]` marker. K-04B1 is accepted; K-04B2A is the next candidate.

## Resolved history — CI #204 Rustfmt recovery for K-04B1

- Exact pushed commit `658a2c0` (`refactor(boot): extract read-only machine
  inventory phase`) passed all 107 Python repository regressions and
  project-metadata validation.
- The only failing workflow step was strict Rustfmt, which reported 11
  formatting-only differences in `src/boot/orchestrator/machine_inventory.rs`.
- The `cargo metadata unavailable` text printed during the Python step was
  emitted by the passing `test_main_writes_report_when_metadata_fails` unit
  test. It was not the real dependency-license audit; that gate had not yet
  run.
- The recovery candidate applies the exact line wrapping and match-arm
  indentation reported by CI #204. Whitespace-stripped before/after module
  contents are identical.
- Twenty-four focused Python regressions pass locally. Rustfmt is unavailable
  in the local environment; the next exact-commit CI must confirm formatting,
  then execute the real license audit, Rust/Clippy, Kernel/ELF/ISO and all
  nine QEMU profiles. K-04B1 remains unaccepted.

## Unreleased — K-04B1 read-only machine inventory extraction candidate

- Start the next bounded Typed Boot Phases step after K-04A acceptance.
- Extract direct-map setup/configuration validation, active descriptor mapping
  audit, Kernel image layout/mapping audit, active page-table enumeration and
  validation, page-table ownership classification, HHDM coverage and full
  direct-map audit into `src/boot/orchestrator/machine_inventory.rs`.
- Return compact typed evidence (`KernelImageEvidence` and
  `PageTableMappingEvidence`) and retain the active page-table records as a
  borrow of existing BSS workspace.
- Preserve both intermediate page-table Stack checkpoints, serial/debug
  markers, failure semantics, PMM/Buddy ownership and all page-table mappings.
- Six focused source regressions pass. Rust/Cargo/Clippy, Kernel/ELF/W^X/ISO
  and all nine QEMU profiles remain pending exact-commit CI; K-04B1 is not
  accepted.

## Accepted — CI #203 K-04A typed captured-boot-state handoff

- Exact pushed commit `e21edca260b7d8b99a8ed0afa0d119cf8daa1f45`
  (`test(boot): match captured-state handoff in phase split tests`) passed the
  complete workflow in 2m 41s.
- The corrected source matcher recognizes the typed
  `run_after_boot_info(captured_boot_state)` handoff. The private
  `CapturedBootState` groups `BootWorkspaces`, `BootInfoSnapshot`, early Stack
  bounds and Limine base revision. The non-inlined boundary and both BootInfo
  Stack checkpoints remain unchanged.
- 101 Python repository regressions, 88 host memory-core tests plus one
  compile-fail documentation test, 33 hosted-platform tests, 86 dependency
  packages with zero policy failures, strict Rustfmt, both Clippy jobs,
  Kernel build, ELF/W^X, ISO and all nine QEMU profiles passed.
- Final Stack headroom: 48,168–49,448 bytes; the 16 KiB engineering target
  passed in all nine profiles. K-04A is accepted; K-04B1 is the next candidate.

## Resolved history — CI #202 K-04A regression-matcher recovery

- Exact commit `4096592` failed the repository regression step because
  `tests/test_boot_phase_split.py` searched for the former multiline
  `run_after_boot_info(` call, while K-04A now passes one
  `CapturedBootState` argument.
- The three new typed-handoff tests passed in CI #202. The four legacy
  `BootPhaseSplitTests` did not run because their class setup failed before
  test execution. No Rustfmt, Cargo, Clippy, Kernel build, ELF, ISO or QEMU
  profile ran.
- Replace the brittle literal matcher with a whitespace-tolerant regex that
  requires `run_after_boot_info(captured_boot_state)`. Preserve all existing
  checks for early/late frame boundaries, capture/checkpoint order, workspace
  ownership and the non-inlined helper.
- Local focused validation passed for four BootPhaseSplit tests, three
  typed-handoff tests and 11 BootDiagnostics tests. This blocker was resolved
  by exact-commit CI #203, which accepted K-04A; K-04B1 is now the active
  candidate.

## Accepted history — K-04A typed captured-boot handoff candidate (CI #203)

- Introduce a private `CapturedBootState` carrying `BootWorkspaces`,
  `BootInfoSnapshot`, Bootstrap Stack bounds and Limine base revision.
- Replace the five-argument `run_after_boot_info()` call with one typed
  argument; destructure at function entry.
- Preserve `#[inline(never)]`, capture ordering and both existing Stack
  checkpoints. No PMM, paging, allocator or rollback logic is moved.
- Three new Python regression tests passed locally. Exact-commit CI #203 then
  passed strict Rustfmt, Rust/Kernel build, ELF/W^X, ISO and all nine QEMU
  profiles. K-04A is accepted; K-04B1 is the next candidate.

## Accepted — CI #201 K-03B linker BSS alignment

- Exact-commit CI #201 (`9d5a441ebb37ab4acf49f706346c121d2136e613`, run [48388511565](https://github.com/alimousavifard/ZyrOS/actions/runs/48388511565)) passed
  the complete workflow in 1m 58s.
- The corrected ELF audit found `BUDDY_PAGE_TABLE_TEST_MEMORY` at
  `0xffffffff80230000` and verified its 64 KiB alignment.
- All four ELF PT_LOAD segments passed the W^X audit; the Kernel built and the
  `0.0.80` bootable ISO was produced.
- Validation passed: 98 Python regressions, 88 host memory-core tests, one
  compile-fail documentation test, 33 hosted-platform tests, 86 dependency
  packages with zero license-policy failures, both Clippy jobs and all nine
  QEMU profiles.
- Final Bootstrap Stack headroom was 47,944–49,224 bytes in all nine profiles.
  The 16 KiB engineering target, 2 KiB hard minimum, 64 KiB Stack and
  256-byte canary remain intact.
- Accept K-03B. K-04 Typed Boot Phases is the next Kernel milestone.
- CI #200's demangled-symbol false negative is retained below as historical
  failure evidence; its recovery is now accepted by #201.

## Historical — CI #200 ELF audit false negative

- CI #200 (`db4b9b2`) passed the Kernel build and ELF inspection, and the
  previous rust-lld BSS alignment warning was absent.
- The audit compared only the final field of `nm -C` output with the bare
  symbol name. Rust's demangled name includes the module path, so a present
  symbol was incorrectly reported missing.
- CI #200 stopped before W^X completion, ISO packaging and QEMU. CI #201
  corrected the full-line lookup and passed all downstream gates.

## Accepted — CI #199 K-03 / K-03A; K-03B linker alignment follow-up

- Exact-commit CI #199 (`e3b12554bb9ddf8ec9f8f33c99471c391bc8048c`) passed the
  full workflow: 93 Python regressions, 88 host memory-core tests, one
  compile-fail documentation test, 33 hosted-platform tests, 86-package
  dependency governance, both Clippy jobs, Kernel build, ELF/W^X checks, ISO
  creation and all nine QEMU profiles.
- Accept K-03: all four Buddy capacity-only fault-injection profiles prove
  PMM reconstruction, exact frame/reservation accounting and a real
  allocation/release probe; no Buddy ownership commit occurs in fallback.
- Accept K-03A: move the bounded ACPI root-table catalog into the reserved
  one-shot BootInfo BSS object. `BootInfoSnapshot` is constrained to 32 bytes;
  QEMU reports valid ACPI RSDP/RSDT discovery.
- Final Bootstrap Stack headroom is 47,944–49,224 bytes in all nine profiles.
  The 16 KiB engineering target and 2 KiB hard minimum pass without changing
  the 64 KiB Stack or 256-byte canary.
- Record a linker warning for the `.bss` output section: its address is not
  64 KiB aligned although it contains a 64 KiB-aligned Buddy test pool.
  K-03B will align `.bss`, add a linker assertion and check the linked symbol.
- Clippy passes but reports existing warnings; track and review them
  incrementally rather than applying broad automated rewrites.

## Unreleased — CI #198 Rustfmt recovery candidate

- Apply the exact single-line cast formatting reported by strict Rustfmt in
  `src/boot/info.rs` for `memory_region_storage_ptr`; no intended behavior or
  ownership change.
- Record that CI #198 on `814f5da17da0d60d2b7467f7efeb113461e37bf7` passed 93
  Python repository regressions and project metadata/committed-whitespace
  checks, then stopped at Rustfmt.
- Cargo, Clippy, Kernel/ELF/ISO and all nine QEMU profiles did not run. The
  ACPI BSS storage candidate and its Stack effect remain unvalidated pending
  exact-commit CI. CI #197 remains the latest accepted baseline.

## Unreleased — K-03A ACPI catalog BSS storage candidate

- Move the bounded ACPI discovery value from the inline `BootInfoSnapshot`
  field into the already reserved BootInfo BSS backing object. This reduces
  `BootInfoSnapshot` to references/scalars (compile-time size guard: 32 bytes)
  and prevents the 2 KiB RSDT/XSDT catalog from being carried by value through
  generic PMM/reclaim/handoff allocator types.
- Extend the BootInfo snapshot reservation range to include both normalized
  memory regions and the ACPI catalog; update the ELF symbol inventory to
  `BOOT_INFO_STORAGE`.
- Preserve one-shot capture, ACPI validation/checksums, response-pointer
  clearing, immutable publication and all PMM/Buddy ownership semantics.
- Candidate based on CI #197 commit `23955c7`. Local Python/source checks only;
  Rustfmt, compilation, Clippy, ELF/ISO and all nine QEMU profiles require
  exact-commit CI. No Stack reduction is claimed until QEMU reports at least
  16 KiB final headroom in every required profile.

## Accepted functional validation — CI #197 Buddy capacity fallback harness

- CI #197 on exact commit `23955c7c8b80f22e8788dea88c7cefc6c9439c36` passed
  the complete workflow in 1m 50s: 92 Python tests, 88 host memory-core tests,
  33 Hosted Platform tests, 86-package dependency governance, both Clippy
  jobs, Kernel build, ELF/W^X inspection, ISO creation and all nine QEMU
  profiles.
- The free-block, bitmap, prepared-descriptor and committed-descriptor
  fault-injection profiles all proved PMM reconstruction, original frame and
  reservation accounting, a real allocate/release probe, `committed=0` and
  `restored=1`. Normal Buddy commit and per-zone inventory audits remain
  mandatory outside fallback profiles.
- Final Bootstrap Stack headroom is 14,328–24,248 B. The 2 KiB hard minimum
  passes in all nine profiles; the 16 KiB engineering target is missed in
  eight. Compared with CI #193, the 7,040 B non-CR3 high-water increase is
  already visible at `post_boot_info_phase_handoff`. K-03 is not accepted
  until the Stack target is restored without enlarging the Stack or weakening
  any checks.

## Unreleased — CI #196 Buddy fallback harness correction

- Require the final Buddy ownership-commit inventory only for normal committed
  Buddy profiles; capacity-fallback profiles instead prove that PMM ownership
  was restored and reject any final Buddy ownership-commit marker.
- Update the metadata guard and add regression coverage for both the fallback
  and normal commit branches.
- Record that CI #196 passed the five established QEMU profiles and the full
  build through ISO creation. The first free-block fallback reached the boot
  completion marker and passed the PMM allocation/release probe, but the test
  harness incorrectly required a Buddy commit. The other three capacity
  profiles were not run in #196; CI #197 subsequently passed all nine profiles
  after the harness correction.
- Record the separate Stack regression: 14,328–14,600 B final headroom in four
  non-CR3 profiles, below the 16 KiB engineering target but above the 2 KiB
  hard minimum. This remains an open follow-up, not a reason to relax checks.

## Unreleased — CI #195 formatting and metadata-guard recovery

- Apply the exact Rustfmt line wrapping reported by CI #195 in the memory-core
  integration tests and Kernel Buddy runtime/fallback diagnostics.
- Make the project metadata guard accept both the unformatted nested generic
  form and Rustfmt's canonical trailing-comma form.
- Add a regression test for the formatter/metadata interaction.
- Record that CI #195 passed 89 Python tests and metadata validation, then
  stopped at Rustfmt before Cargo, Clippy, Kernel build or QEMU. K-03 remains
  unaccepted until exact-commit CI validates all nine QEMU profiles.

## Unreleased — K-02B.2 Orchestrator phase-frame split candidate

## Unreleased — K-03 Buddy workspace capacity fallback candidate

- Distinguish pure Buddy workspace-capacity shortages from arithmetic/layout and
  other fail-closed errors.
- Add pre-commit PMM restoration using the exact physical domain and reservation
  source, a dedicated audited BSS workspace, and an allocation/release probe.
- Add four QEMU capacity-fault profiles and host rollback coverage. Exact-commit
  Rust build, Clippy and QEMU acceptance are still pending.


Implementation candidate: DCO-signed commit `d523255`; exact-commit CI #190 pending.

### Changed
- Keep `run()` limited to workspace acquisition, CPU initialization and
  Limine BootInfo capture, then move the existing post-capture boot sequence
  into an `#[inline(never)] run_after_boot_info` helper.
- Move the `BootWorkspaces` ownership bundle into the helper without changing
  its one-shot acquisition, workspace capacities or field ownership.
- Add the `post_boot_info_phase_handoff` stack checkpoint after the helper frame
  is established; require it in the ordered stack telemetry parser.
- Remove the unused `cpu_features` local identified by CI #189 compiler output.
- Preserve the 64 KiB stack, 256-byte canary, 2 KiB hard minimum, 512-frame
  page-table pool, ACPI/BootInfo ownership, PMM, NX, TLB and rollback behavior.

### Validation boundary
- CI #189 on `6ef8385` passed Rustfmt, Clippy, Kernel/ELF/ISO build, then the
  Normal QEMU profile failed closed at `boot_info_memory_map_validated` with
  1,576 B usable headroom (472 B below the 2,048 B minimum); four profiles did
  not run. The canary was not reported corrupted.
- The failure occurs before HHDM validation and ACPI capture. ACPI root-table
  storage is not confirmed as the cause and is not moved in this candidate.
- The 512-slot page-table token pool is a later-phase local in the monolithic
  `run()` function. Deferring the post-BootInfo frame is a hypothesis to reduce
  early-frame reservation; only exact-commit QEMU telemetry can confirm it.
- Local validation: 76 Python tests passed. Rustfmt, Clippy, Kernel/ELF/ISO and
  all five QEMU profiles remain pending exact-commit CI #190. No Stack
  reduction is claimed before that evidence.

## Unreleased — CI #188 Rustfmt recovery candidate for K-02A.7

### Fixed
- Apply the six exact line-wrapping changes reported by strict Rustfmt in
  `src/boot/acpi.rs` (one), `src/boot/info.rs` (four) and
  `src/boot/orchestrator/mod.rs` (one).
- Preserve all checkpoint names and ordering, BootInfo/ACPI ownership,
  memory-map copying, reclaim behavior, Stack accounting and Kernel behavior.

### Validation boundary
- Exact-commit CI #188 on `d70507d` completed repository inventory, project
  metadata, host-tool installation, Rust toolchain installation and hosted
  platform lockfile validation, then failed at
  `scripts/format-rust-workspaces.sh --check` on the six formatting diffs.
- Kernel/ELF/ISO build, Clippy and all five QEMU profiles did not run in CI #188;
  no conclusion about K-02A.7 runtime behavior can be drawn from that run.
- Local Python regression suite: 71 tests passed across the nine test modules;
  project metadata, Python compilation, Bash syntax, workflow YAML parsing and
  `git diff --check` passed. Rustfmt itself and Rust/Kernel/QEMU checks still
  require exact-commit CI.
- Formatting-only source correction is recorded in commit `8727541`; no Stack
  reduction or behavioral change is claimed. Exact-commit CI #189 is required.

## Unreleased — K-02A.7 early CPU, BootInfo and pre-reclaim telemetry candidate

### Changed
- Add internal bootstrap-stack checkpoints inside CPU initialization after serial setup, CPU discovery, contract tests and descriptor/IST setup.
- Split boot-information capture into checkpoints for Limine memory-map validation, HHDM validation, normalized memory-region copy, ACPI root-table capture, consumed-response pointer clearing and snapshot publication.
- Add checkpoints after active page-table inventory, ownership/HHDM audit, descriptor-state capture, kernel/runtime/allocator reservation groups, reservation-coverage audit and the bootloader-reclaim contract.
- Extend the telemetry parser and regression tests to require the complete ordered sequence in all five QEMU profiles.
- Preserve the 64 KiB stack, 256-byte canary, 2 KiB hard minimum, BootInfo/ACPI ownership, memory reservations, page-table/NX behavior and Buddy/PMM contracts.

### Validation boundary
- CI #187 accepted K-02A.6 on `b3bf598`: 2m 13s, all five QEMU profiles passed, and four artifacts were produced.
- CI #187 measured 1,832 B of additional high-water during boot-info capture and 1,696 B between kernel-image audit and pre-reclaim in every profile.
- Source inspection finds a 2,048-byte `[u64; 256]` in `AcpiRootTableSnapshot`; this is a plausible cause of the boot-info increase, not a confirmed root cause.
- Local validation: 71 Python tests, project metadata, Python compilation, Bash syntax, workflow YAML and `git diff --check` pass. Rustfmt, Clippy, Kernel/ELF/ISO and QEMU validation must run on the exact commit. No stack reduction is claimed.

## CI #187 accepted — K-02A.6 early Orchestrator Stack localization

- Add five ordered checkpoints after CPU initialization, boot-info capture, page-table inspector construction, descriptor-table setup and kernel-image audit; require them in the telemetry parser and regression tests.
- Commit `b3bf598` passed GitHub Actions #187 in 2m 13s; all five QEMU profiles passed.
- Standard profiles reported 9,728 B headroom after CPU initialization, 7,896 B after boot-info capture and 6,200 B pre-reclaim. CR3 rollback reported 12,448 B, 10,616 B and 8,920 B at the same boundaries.
- Final headroom was 4,408 B in Normal/Exception/IST1, 7,128 B in CR3 rollback and 4,136 B in HHDM NX rollback.
- The 32 B improvement over CI #185 is treated as run-to-run variation, not a new optimization.
- The early checkpoint sequence proves the first visible growth occurs during boot-info capture, followed by a second growth interval after kernel-image audit and before reclaim.

## CI #186 Rustfmt recovery — K-02A.6 accepted by CI #187

### Fixed
- Apply the two exact Rustfmt line-wrapping changes reported for
  `src/boot/orchestrator/mod.rs`: the unsafe bootstrap-stack-bounds call and
  the `post_boot_info_capture` checkpoint call.
- Preserve boot behavior, checkpoint ordering, Stack accounting, memory
  ownership, page-table and NX behavior.

### Validation boundary
- Exact-commit CI #186 passed 65 Python tests, metadata/whitespace checks and
  hosted-platform lockfile validation, then stopped at strict Rustfmt. Kernel
  build, Clippy, ELF/ISO and all five QEMU profiles did not run.
- The `cargo metadata unavailable` text is expected output from the
  license-audit diagnostics unit test, not the workflow failure.
- Commit `d7057a5` contains the formatting-only correction. Rustfmt and all
  later gates remain pending exact-commit CI; K-02A.6 is not yet accepted.

## CI #185 accepted — K-02B.1 physical-alias audit Stack reduction

- Commit `5122930` passed GitHub Actions #185 in 1m 53s; all five QEMU profiles passed and four artifacts were produced.
- Removing the 1,024-byte local `writable_table_frames` array from `audit_physical_aliases` increased final headroom by 1,056 bytes in every profile: Normal/Exception/IST1 3,320→4,376 B; CR3 rollback 6,040→7,096 B; HHDM NX rollback 3,048→4,104 B.
- The outer Buddy alias-audit checkpoint now remains at 6,168 B in the standard profiles. Inside the NX transaction, the post-alias audit still adds 792 B after the 5,168 B transaction-entry checkpoint; rollback PTE validation adds 272 B before its 792 B alias-audit increase.
- Duplicate executable leaf-slot rejection, unique table-frame counting, writable supervisor HHDM validation, the 128-record inventory capacity and fail-closed behavior remain intact.
- The 16 KiB engineering headroom target remains unmet. The next diagnostic stage adds early Orchestrator checkpoints before pre-reclaim; no further workspace or Stack-size changes are accepted without exact-commit evidence.

## CI #184 accepted — K-02A.5 HHDM NX transaction Stack-phase isolation

- Commit `3c00f1a` passed the complete workflow in 2m 07s; all five QEMU profiles passed and four artifacts were produced.
- Internal commit checkpoints remained at 5,168 bytes of headroom through Snapshot collection, TLB-plan construction, pre-write validation, PTE publication, TLB invalidation and PTE verification. Headroom then fell to 3,320 bytes at post-alias audit completion (1,848-byte high-water increase).
- The HHDM NX rollback profile showed a 272-byte increase at rollback PTE validation and the same 1,848-byte increase at restored alias-audit verification; final headroom was 3,048 bytes.
- CI #183's supplied log archive identified strict Rustfmt rejection of five match-arm wrapping differences across three diff hunks in `buddy_page_table.rs`; commit `3c00f1a` corrected the formatting. The earlier macro relocation is retained, but is not established as the root cause of CI #182/#183.


## Unreleased — HHDM NX transaction Stack isolation candidate (K-02A.5)

### Changed
- Add internal Stack checkpoints to `commit_hhdm_nx_transition` for transaction entry, PTE snapshot collection, TLB-plan construction, pre-write revalidation, PTE publication, TLB invalidation, post-write verification, post-alias audit and completion.
- Add profile-specific checkpoints to the injected HHDM NX rollback probe, including PTE-set validation, PTE restoration, TLB invalidation, translation verification and restored alias-audit verification.
- Extend the Stack telemetry parser to require the successful commit checkpoint sequence and to require the complete rollback-probe sequence only in the HHDM NX rollback profile.
- Extend the QEMU profile result record and CI summary with dedicated commit and rollback-probe checkpoint tables; use explicit `—` fields so tab-separated records cannot shift when a profile-specific value is absent.
- Keep the 64 KiB bootstrap stack, 256-byte canary, 2 KiB hard minimum, 16-frame NX test zone, existing PTE snapshots, TLB plans, ownership rules and production CR3 NO-GO policy unchanged.

### Validation boundary
- Local validation: targeted Python tests, including parser and summary-renderer regression tests, pass; Bash syntax, metadata, workflow YAML and `git diff --check` remain required before commit.
- Checkpoints use the same stack-audit/report path; compare deltas within each transaction and treat the reporting frame as a constant measurement cost.
- Rustfmt, Clippy, Kernel build, ELF/ISO and all five QEMU profiles require exact-commit CI. No Stack reduction is claimed.

## CI #181 accepted — Buddy experiment internal Stack localization (K-02A.4, `60a7f86`)

### Changed
- Add named Stack checkpoints inside `buddy_page_table::run` to distinguish the function-entry frame, backing/HHDM validation, reservation validation, physical-alias audit, NX preflight/rollback/transition, Buddy domain and allocator setup, table-frame lifecycle, detached mapping lifecycle, workspace release and final accounting.
- Pass the bootstrap-stack bounds and a monomorphized checkpoint callback into the Buddy experiment; keep the architecture module independent of the boot diagnostics module.
- Require the new internal checkpoints in the telemetry parser for both ordinary and CR3-rollback profiles; keep the HHDM rollback checkpoint profile-specific and optional.
- Add selected internal checkpoint headroom columns to the consolidated QEMU summary and require those measurements in every profile that executes the Buddy experiment, including CR3 rollback.
- Preserve the 64 KiB stack, 256-byte canary, 2 KiB hard minimum, 512-frame candidate page-table workspace, Buddy ownership rules and production CR3 NO-GO policy.

### Validation boundary
- Local validation on the K-02A.4 candidate: all 50 Python tests pass; Bash syntax, Python compilation, workflow YAML parsing and `git diff --check` pass.
- The internal checkpoints use the same stack-audit/report frame; compare deltas from `buddy_run_entry` and between phases rather than treating reporter overhead as application stack reduction.
- Rustfmt, Clippy, Kernel build, ELF/ISO and all five QEMU profiles require exact-commit CI; Cargo/Rust/QEMU are not installed in this editing environment.
- Commit `60a7f86` passed GitHub Actions #181 in 2m 06s with all five QEMU profiles.
- Final 64 KiB bootstrap-stack headroom ranged from 3,112 to 6,056 bytes; the 16 KiB engineering target remains unmet.
- The first internal increase is 432 bytes from Buddy entry to alias-audit completion. The normal HHDM NX transaction adds another 2,400 bytes after preflight; the rollback profile reaches 3,112 bytes of final headroom, 224 bytes below the normal transaction profiles.
- Four artifacts were produced: ISO, boot diagnostics, full-source snapshot with platform lockfile, and platform lock/license report.
- K-02A.5 adds finer checkpoints inside the HHDM NX transaction and its injected rollback path. Do not alter array capacities or ownership/storage strategy until the new exact-commit evidence identifies the responsible frame or operation.

This is an instrumentation-only change; it does not claim reduced Stack usage or a changed memory ownership contract.

## CI #180 accepted — Buddy experiment boundary isolation (K-02A.3)

### Accepted evidence
- Commit `9fb59a9` passed GitHub Actions #180 in 1m 50s with all five QEMU profiles.
- Final 64 KiB bootstrap-stack headroom ranged from 3,128 to 6,072 bytes; the 16 KiB engineering target remains unmet.
- Serial diagnostics show the first 2,816-byte high-water increase inside the outer `buddy_page_table::run` call boundary in four profiles; HHDM NX rollback adds 224 bytes.
- The evidence narrows the suspect region but does not yet identify a specific inner function or variable.
- Four CI artifacts were produced: ISO, boot diagnostics, full-source snapshot with platform lockfile, and platform lock/license report.

### Next
- K-02A.4 adds internal checkpoints inside `buddy_page_table::run`.
- Do not resize the stack or alter fixed workspace capacities until the inner source of high-water growth is isolated and accepted by exact-commit CI.

# Changelog

## Unreleased — page-table experiment Stack isolation candidate (K-02A.3)

### Changed
- Add checkpoints after the owned page-table lifecycle test and registered address-space destruction test.
- Add immediately-before and immediately-after checkpoints around the Buddy-backed page-table experiment.
- Require the new boundaries in the telemetry parser and test their ordering, presence and missing-phase rejection.
- Preserve the 64 KiB bootstrap stack, 256-byte canary, 2 KiB hard minimum, 512-frame page-table workspace, allocator ownership and CR3 NO-GO policy.

### Validation boundary
- Local validation: 45 Python tests passed; project metadata, Bash syntax, workflow YAML and whitespace checks passed.
- Rustfmt, Clippy, Kernel build, ELF/ISO and all five QEMU profiles remain pending exact-commit CI.
- This change is diagnostic-only; it does not claim a stack-usage reduction.

## CI #179 accepted — stage-local Bootstrap Stack high-water localization (K-02A.2)

### Accepted evidence
- Commit `f025163` passed GitHub Actions #179 in 1m 29s with all five QEMU profiles.
- The logs show a 2,816-byte high-water increase between `post_activation_readiness` and `post_page_table_experiments` in Normal, Exception, IST1 and CR3 rollback profiles.
- HHDM NX rollback shows a 3,040-byte increase over the same interval, 224 bytes above the other profiles.
- The reported `current_rsp` remains unchanged across those checkpoints; later Buddy ownership/runtime checkpoints show no additional increase.
- The 64 KiB stack, 512-frame table workspace and allocator ownership behavior remain unchanged.

### Next
- K-02A.3 adds sub-phase checkpoints to distinguish the owned page-table lifecycle test, registered address-space destruction test and Buddy-backed page-table experiment.
- Do not change workspace sizes, array capacities or stack reservation until the responsible operation is isolated and validated.

## Unreleased — CI #178 accepted Bootstrap Stack telemetry baseline

### Accepted evidence
- Commit `1d57065` passed GitHub Actions #178 in 1m 23s with all five QEMU profiles.
- Final bootstrap-stack headroom ranged from 3,144 to 6,056 bytes; the 16 KiB engineering target remains unmet.
- Four artifacts were produced: ISO, boot diagnostics, full-source snapshot with hosted lockfile, and platform lock/license report.
- Production CR3 activation remains NO-GO.

### Next
- Add stage-local Stack checkpoints before attempting to reduce stack usage.
- Do not reduce the 512-frame page-table workspace or resize the 64 KiB stack without measured evidence and full ownership/mapping audits.

## Unreleased — phase-specific bootstrap stack telemetry candidate

### Changed
- Name the pre-reclaim and pre-CR3 checkpoints and add a final runtime-ready stack watermark audit after allocator and transition checks.
- Validate stack accounting, canary size, monotonic high-water usage and minimum headroom at all three phases.
- Include per-phase stack headroom in the QEMU profile summary; do not resize the 64 KiB stack or claim reduced usage before exact CI evidence.

### Validation boundary
- Local validation: 30 Python tests passed; Bash syntax, workflow YAML parsing, metadata and whitespace checks passed. Rustfmt, Clippy, Kernel build, ELF/ISO and QEMU remain pending in this editing environment.
- This is a measurement and acceptance change, not a proven reduction in stack usage.

## Unreleased — PR-01 CI summary correction

### Changed
- Buffer each QEMU profile outcome in a shared `RUNNER_TEMP` TSV from an EXIT trap, including early failures, QMP shutdown status, QEMU exit code and acceptance result.
- Render one consolidated QEMU profile table in the always-run finalizer, with explicit rows for failed and skipped profiles.
- Extract rendering into `scripts/render-qemu-summary.sh` and add regression tests for early failure, failed/skipped rows, unknown profiles and missing summary configuration.
- Label `cache-hit=false` as `non-exact-or-miss`, and record the exact Rust and Cargo versions without prematurely pinning the moving `stable` channel.

### Validation boundary
- Local validation: 25 Python tests passed; Bash syntax, workflow YAML parsing, metadata and whitespace checks passed.
- Cargo, Rustfmt, Clippy, Kernel build, ELF/ISO and QEMU are not available in this editing environment. Exact-commit GitHub Actions remains required.
- No Kernel behavior, QEMU acceptance profile, timeout policy, release profile or memory/security behavior is changed.

## Unreleased — product and Device Model architecture baseline

### Changed
- Add a product-vision document that separates product intent and non-goals from technical architecture.
- Add a proposed Device/Node model defining identity, ownership, execution mode, deployment environment, capabilities and independent state dimensions.
- Add proposed ADR-036 to complement ADR-014 without replacing the existing authenticated Node protocol decision.
- Clarify that Native/Managed execution mode and Bare Metal/VM/Container deployment form are orthogonal.
- Expand the roadmap into parallel Kernel, hosted Intelligence, Device Fabric and Managed Node tracks with explicit integration dependencies.
- Correct the stale platform lockfile status: both workspace lockfiles are tracked and the hosted workspace is checked with `--locked`.

### Validation boundary
- Documentation-only architecture baseline based on source commit `cc241d9056dfd7dbebe5602525cdff389ad701cc`.
- No Kernel, boot, memory, protocol implementation or runtime behavior is changed.
- ADR-036 remains proposed; the Device Model and Managed Agent are not implemented by this documentation change.
- The source baseline passed exact-commit CI #176. This documentation update itself still requires its own CI run.

## Unreleased — CI #176 accepted telemetry baseline

### Accepted CI evidence
- GitHub Actions #176 (`cc241d9056dfd7dbebe5602525cdff389ad701cc`) completed successfully in 1m 35s; the kernel/QEMU job completed in 1m 31s.
- The workflow retained the five QEMU acceptance profiles and produced four artifacts: ISO, boot diagnostics, full-source snapshot with platform lockfile, and platform lock/license report.
- The run includes the `actions/cache@v6` upgrade and cache/QEMU timing telemetry.

### Validation boundary
- CI #176 validates the source commit shown above, not the documentation-only changes in this working copy.
- The QEMU profile rows still need a summary-layout correction; do not infer table correctness from workflow success.
- Production CR3 activation remains NO-GO.

## Unreleased — CI #175 accepted performance baseline

### Accepted CI evidence
- GitHub Actions #175 (`5518319691fe8651b01a402c178f2360d9b676ec`) completed successfully in 1m 46s.
- All quality gates passed, including Rust formatting, repository metadata, dependency license audit, memory-core tests, freestanding target check, hosted platform tests, both Clippy jobs, kernel build, ELF/W^X audit, ISO generation, and all five QEMU profiles.
- The five QEMU diagnostic sets contain the expected terminal markers and no kernel failure markers. The successful workflow also establishes that each test runner completed its QMP shutdown and post-exit acceptance checks.
- Dependency governance inspected 86 packages with zero policy failures.
- Total wall-clock time was 89.7% lower than CI #174 (17m 16s). The #175 artifact does not record cache-hit state or per-step timing, so the exact contribution of cache restoration, QMP shutdown, runner variability, and other factors is not known.
- CI #175 emitted a non-fatal Node.js 20 deprecation warning for `actions/cache@v4`; migration to the Node.js 24 cache action is tracked separately.

### Validation boundary
- CI #175 was the latest accepted baseline at that point; it was superseded by CI #176 on commit `cc241d9`.
- Production CR3 activation remains NO-GO.
- No QEMU profile or acceptance gate was removed to achieve the shorter run.

## Unreleased — CI #174 accepted baseline

### Accepted CI evidence
- GitHub Actions #174 (`43ef85871578c16c27c1ac178b74d94b49890cc6`) completed successfully in 17m 16s.
- Rust formatting, memory-core tests, platform contracts, Clippy, kernel build, ELF/W^X audit, ISO generation, dependency license audit, and all five QEMU profiles passed.
- Dependency governance inspected 86 packages with zero policy failures.
- The five QEMU diagnostic sets show that each emulator was stopped by the 30-second timeout after its terminal profile output; this is the performance issue addressed by the next CI-only candidate.

### Validation boundary
- CI #174 is the accepted baseline. Its success does not validate the subsequent CI cache or QMP runner changes.
- Production CR3 activation remains NO-GO.

## Unreleased — PMM frame smoke-test phase extraction candidate

### Changed
- Extract the real-PMM allocation, release, reuse, accounting, zero-fill, HHDM direct-map and frame-provider smoke tests into `src/boot/orchestrator/frame_smoke_test.rs`.
- Give the extracted phase an explicit generic allocator boundary and return the three still-owned `PhysicalFrame` tokens with the original physical-memory-domain lifetime.
- Keep all existing serial/debug diagnostics and QEMU acceptance markers in the extracted phase.
- Add a project-metadata regression guard for the module registration, call boundary, typed token return and key diagnostics.

### Validation boundary
- Based on the exact CI #171 source plus the prior boot-orchestrator boundary candidate. The 278-line inline phase is moved without intentionally changing its operations or marker text.
- The orchestrator falls from 7,409 to 7,135 lines. Project metadata, 20 Python tests, shell/Python/TOML syntax checks, manifest hashes and exact-base patch application pass locally. This does not establish a lower stack watermark; the exact candidate must be measured by the full QEMU matrix.
- Rustfmt, Clippy, freestanding kernel build, ELF audit, ISO generation and all five QEMU profiles remain pending exact-commit CI.

## Unreleased — CI #171 baseline and boot-orchestrator boundary

### Accepted CI evidence
- CI #171 (`c7f18b4420d3045eb1a5de650d7035638ea16bb1`) completed successfully.
- All five QEMU profiles passed: Normal, controlled CPU Exception, IST1, CR3 rollback, and HHDM NX partial-commit rollback.
- CR3 rollback restored the previous root after the controlled #UD, returned through IRETQ, and passed the post-resume candidate-retention audit.
- HHDM NX rollback restored all 16 published PTEs after the injected partial-commit failure; the separate commit path retained zero executable and W+X aliases.
- Dependency governance inspected 86 packages with zero policy failures.

### Changed
- Move the kernel boot body and its one-shot physical-memory owner into `src/boot/orchestrator/mod.rs`.
- Keep `src/main.rs` as the small assembly ABI entry, module root, and panic handler.
- Preserve the exported `zyros_kernel_main` symbol and delegate it to `boot::orchestrator::run()`.
- Retarget repository metadata invariants to the orchestrator and add a thin-crate-root regression check.

### Validation boundary
- This is a source-structure refactor based on the exact successful CI #171 source snapshot. No boot logic, QEMU feature behavior, linker symbol, or serial/debug marker is intentionally changed.
- The orchestrator is not yet decomposed into smaller phase modules. Rustfmt, Clippy, kernel build, ELF audit and all QEMU profiles must pass again on the next exact commit.

## Unreleased — CI #170 feature-gated inline-assembly path

### Fixed
- Fully qualify both feature-gated INT3 probes in `src/main.rs` as `core::arch::asm!`, so the exception-test and IST-test build configurations do not depend on an unimported macro name.
- Add a repository metadata regression guard requiring both explicit macro paths and rejecting bare `asm!` invocations in the kernel entry source.

### CI #170 evidence and validation boundary
- Based on the exact source artifact for commit `1d8b261ee48044ee14ad44fa178689a5ed37cc26`.
- The uploaded Normal-profile serial and debug-console logs reach `[ OK ] ZyrOS is alive. CPU halted safely.` and `[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE`. The 64 KiB bootstrap stack reports `high_water_bytes=59256`, `headroom_bytes=6024`, and `canary_bytes=256`; all Normal-profile post-boot checks pass when replayed against the captured logs.
- The artifact contains only `qemu-normal-*` logs, not exception/IST/rollback profile logs. The failure is after Normal boot and before the first exception-profile QEMU diagnostics. Source review finds two feature-gated bare `asm!("int3")` calls with no `core::arch::asm` import; this candidate fixes that likely feature-build issue. The exact `rustc` diagnostic for the failing step was not included in the supplied artifacts, so the feature-build fix remains to be confirmed by the next CI run.
- Rustfmt, feature builds, ELF audit, ISO creation and all QEMU profiles remain CI acceptance gates; this environment has no Rust/Cargo/QEMU toolchain.

## Unreleased — CI #169 Rustfmt correction

### Fixed
- Wrap the `kernel_entry_address()` call assigned to `kernel_virtual_address` in `src/main.rs` according to canonical Rustfmt line breaking.
- Keep the `_start` assembly symbol private to `arch::x86_64::entry`; the three call sites continue to use the public address accessor.
- Preserve the permanent strict Rust formatting gate in both Cargo workspaces; no formatter bootstrap or check bypass is reintroduced.

### Validation boundary
- Based on the exact full-source artifact for commit `a03e2a9e7cb3e31a8fb7048b9aa93d0c7f0d42f8` (GitHub Actions #169).
- The failed job annotation points to workflow step 9. Counting the implicit job setup step, this is `Verify Rust formatting in both workspaces`, before dependency-license audit, tests, Clippy, Kernel Build, ELF, ISO and QEMU.
- The uploaded #169 source is byte-for-byte the prior candidate apart from its generated manifest. The over-width line at `src/main.rs` is the newly introduced Rust expression that did not follow Rustfmt's default 100-column wrapping.
- Rustfmt, Clippy, kernel build, ELF audit and QEMU remain pending the next exact-commit CI run because this editing environment has no Rust toolchain.

## Unreleased — CI #168 x86-64 entry-symbol encapsulation

### Fixed
- Keep the assembly `_start` symbol private to `arch::x86_64::entry` and expose its linked virtual address through `kernel_entry_address()`.
- Replace all three direct `_start` references in `src/main.rs` with the owning module's accessor.
- Add a project-metadata regression guard requiring the three call sites and rejecting direct `_start` references from the kernel orchestrator.
- Commit the three Rustfmt-normalized boot source files produced by the one-time #168 formatting bootstrap, then remove that temporary bootstrap step from CI. The permanent strict formatting check remains enabled.

### Validation boundary
- Based on GitHub Actions #168, commit `de579ce22c611fcf9601bcb6137d32fe85b83baa`, and its exact full-source artifact.
- Formatting, host tests, metadata, platform tests, Clippy and dependency-license checks passed in #168. Kernel Build then failed at three `E0425` references to the private `_start` declaration; ELF, ISO and QEMU stages were not reached.
- The source-level fix and repository checks are validated locally. Rustfmt, Clippy, freestanding kernel build, ELF audit and QEMU profiles remain acceptance gates for the next exact-commit CI run.

## Unreleased — CI #167 canonical Rustfmt recovery

### Changed
- Add a one-time CI bootstrap step that runs the repository's existing formatting script in both independent Cargo workspaces using the stable Rust toolchain installed by CI.
- Preserve the strict `--check` step immediately after bootstrap. The recovery does not skip formatting validation or use `continue-on-error`.
- Keep the source-package workflow so the artifact captures any canonical Rustfmt changes and its manifest lists the modified paths.

### Validation boundary
- Based on the exact full-source artifact for commit `87909e81df2f7020cbb31bb4d5e9ba82d01ec5ef` (GitHub Actions #167).
- The supplied run annotation points to step 9; the current workflow's formatting gate is the failing gate before dependency audit, tests, Clippy, kernel build and QEMU.
- The editing environment does not contain Rust/Cargo/rustfmt. The exact pinned CI formatter will normalize both workspaces and then immediately run the strict checks. Build, ELF and QEMU results remain pending the next GitHub Actions run.

## Unreleased — CI #166 Rustfmt and module-registry correction

### Fixed
- Canonicalized Rust import and module declaration ordering in the boot refactor according to the default Rustfmt ordering rules.
- Removed duplicate `debugcon` and `entry` module declarations from the x86-64 module registry. These duplicates were latent compile-time namespace errors that the failed formatting gate had prevented CI from reaching.
- Added metadata regression checks requiring the x86-64 and boot module registries to be unique and alphabetically ordered.

### Validation boundary
- Based on the exact full-source artifact for commit `0966c4ab6f89eea82b1cbf99546c7f990a0be82f` and GitHub Actions run `48052267282`.
- The actual failing job annotation identifies `Verify Rust formatting in both workspaces`; Kernel Build and QEMU were not reached.
- The candidate has passed local source-package, manifest, Python repository, metadata, shell syntax, and patch-applicability checks. Rustfmt, Clippy, kernel build, ELF audit, and QEMU remain pending exact-commit CI.

## Unreleased — boot architecture modularization (Phase 1)

### Changed
- Moved the x86-64 `_start` trampoline and linker-owned bootstrap-stack storage into `arch::x86_64::entry`; the stack watermark module now imports its fill pattern from that architecture boundary.
- Moved QEMU debug-console I/O into `arch::x86_64::debugcon`, keeping early diagnostics separate from COM1 serial output.
- Moved Limine base-revision request markers and volatile revision validation into the Limine protocol adapter.
- Added `boot::workspaces::BootWorkspaces`, a non-Copy ownership bundle protected by an atomic one-shot acquisition gate. The underlying linker sections and capacities are preserved.
- Extracted CPU discovery/descriptor-table initialization, Limine boot-info/ACPI capture, physical reservation translation, Buddy batch preflight, activation candidate checks, and fail-closed frame/stack diagnostics into focused boot modules.
- Updated metadata regression checks to enforce the new module boundaries and preserve the existing boot contracts.

### Compatibility and safety boundaries
- This is a source-organization refactor. It does not enable interrupts, change CR3, alter physical-memory ownership, change BSS capacities, increase the 64 KiB bootstrap stack, or relax stack/ELF/RW-NX checks.
- `zyros_kernel_main` remains the top-level boot orchestrator in this phase. Its remaining long memory, page-table, and rollback sequences are intentionally deferred for typed phase-state extraction rather than split mechanically by line count.

### Validation boundary
- Based on the exact CI #165 full-source artifact at commit `7f09dd567ec46c10cfcd33aa3e957f15e63e1e60`.
- GitHub Actions #165 failed at `Verify Rust formatting in both workspaces`; the kernel build and QEMU tests did not run. The candidate also normalizes the obvious formatter mismatch in the newly moved BSS array initializer.
- The editing environment has no Rust toolchain or QEMU. Python repository tests, metadata checks, shell syntax, ZIP/manifest integrity, and patch applicability are checked locally; exact-commit Rustfmt, Clippy, kernel build, ELF audit, and all QEMU profiles remain pending.

## Unreleased — bootstrap-stack overflow remediation

### Added
- Preserve the exact RSP, linker-defined bootstrap-stack start/end, and canary boundary when the runtime stack audit rejects the active pointer.
- Emit stack relation (`below_start`, `inside_canary`, or `above_end`), byte distance from the violated boundary, total stack size, and depth from stack top in the QEMU serial log.
- Route both pre-reclaim and pre-activation stack-audit failures through one fail-closed diagnostic path.
- Extend the stack contract test to verify that the diagnostic payload preserves all captured addresses.

### Fixed
- Moved the two 640-word PMM free/rollback workspaces, the 128-entry active page-table inventory, and the 1024-word critical-page workspace from the Rust function stack into dedicated writable kernel-image BSS sections.
- Kept the bootstrap stack at 64 KiB and preserved its watermark, canary, minimum-headroom, and fail-closed checks.
- Added an explicit supervisor RW/NX image-segment audit for the PMM BSS workspaces; the complete writable image remains covered by the existing kernel-image audit.
- Updated repository metadata checks to reject regression to stack-local PMM workspaces.

### Validation boundary
- Based on the exact full-source artifact for commit `26817c42b1ae384e71110529f59c1ea15d2fb74b` and QEMU diagnostics from run `48024261458`.
- The Normal profile reached the pre-reclaim watermark audit after CPU, descriptor tables, ACPI root catalog, memory-map, image-mapping, reservation, and bootloader-reclaim checks passed.
- The serial log measured `RSP=0xffffffff80247e38`, stack start `0xffffffff80249000`, and stack end `0xffffffff80259000`: RSP was 4,552 bytes below the lower bound and 70,088 bytes below the stack top. This confirms actual bootstrap-stack exhaustion, not merely a missing diagnostic or an unsupported bounds assumption.
- The candidate moves large fixed workspaces out of the stack without increasing its size or weakening checks. Exact-commit Rustfmt, build, and QEMU validation remain pending.

All notable project changes are recorded here. This file tracks source changes
and validation evidence; it does not imply that an experimental candidate is
a stable release.

## Unreleased — C1.3.18 bounded ACPI root-table catalog

### Added
- Added byte-oriented RSDT/XSDT parsing for the selected ACPI root table.
- Validate the selected signature, 36-byte minimum header, declared length, entry-array width, whole-table checksum, nonzero addresses and a fixed 256-entry snapshot capacity.
- Read the potentially unaligned root table through Limine's HHDM only after checked address arithmetic and complete ACPI-memory range validation.
- Copy only scalar root-header facts and physical child-table addresses into the ZyrOS-owned snapshot; no firmware pointer is retained.
- Add synthetic RSDT/XSDT tests covering 32-bit and 64-bit entries, unaligned addresses, invalid signatures, lengths, entry arrays, checksums, null entries and capacity overflow.
- Require the parser input slice to match the SDT's declared length exactly, including a regression test for trailing bytes; expose the fixed-capacity catalog by reference so the 2 KiB snapshot is not copied through the boot-info accessor.
- Extend the QEMU acceptance gate to require the synthetic root-parser contract on every profile and the actual root-table snapshot on the Normal profile.

### Validation boundary
- This is a candidate pending exact-commit CI. The editing environment does not provide Rust, rustfmt, Clippy or QEMU.
- B2.0B.1 does not dereference child tables or parse MADT/FADT. It does not inspect PAT, map MMIO, access APIC registers or enable interrupts.
- ACPI absence remains non-fatal; IF remains disabled and production CR3 activation remains NO-GO.

## C1.3.17 — ACPI root-table byte-address validation

### Fixed
- Removed the unsupported 4-byte/8-byte alignment requirement for RSDT/XSDT physical addresses.
- Kept overflow-safe validation that the complete 36-byte root-table header is covered by ACPI-reclaimable, ACPI-NVS or reserved-mapped memory.
- Documented that ACPI system-description tables are byte-addressed firmware data and future parsers must use bounded byte reads rather than aligned references.
- Added a synthetic regression case for an unaligned XSDT address while preserving rejection of ranges outside ACPI-mapped memory.

### Validation boundary
- Diagnosed from CI #155 (`92be4d2`): Limine base revision 5 supplied an RSDP; the kernel rejected the selected root-table address solely because of an alignment assumption. The normal boot then completed its memory/Buddy tests, but the CI ACPI snapshot assertion failed.
- Exact-commit GitHub Actions #157 accepted the correction. All five QEMU profiles passed; the Normal profile discovered the unaligned RSDT at `0x0ffe230e` and emitted the validated RSDP snapshot marker.
- No ACPI table is dereferenced by this correction; APIC/IRQ setup remains disabled, IF remains disabled, and production CR3 activation remains NO-GO.

## Unreleased — C1.3.11 commercial licensing and platform governance

### Added
- Explicit commercial-use policy for the existing permissive `MIT OR Apache-2.0` dual license.
- Contributor DCO and a non-active CLA template to preserve a future proprietary relicensing option when contributor rights are obtained.
- Fail-closed SPDX expression audit for resolved packages in both Cargo workspaces.
- CI formatting checks, Clippy baseline runs, hosted platform lockfile bootstrap, and dependency governance artifacts.

### Changed
- Hosted platform tests now use `--locked` after CI bootstrap generates or validates `platform/Cargo.lock`.
- Documentation and repository status now identify exact-commit CI #147 (`9050443`) as the latest passing workflow.
- Commercial, trademark, RHELMA provenance, and third-party dependency boundaries are documented separately.

### Validation boundary
- This source package is based on the C1.3.10 full-source snapshot corresponding to the changes accepted by CI #147.
- CI #147 passed on `905044332dfa15ea3229cb32557a98ed7707a985` in 3m 42s and produced a 1.46 MB ISO and 40.5 KB diagnostics artifact.
- The C1.3.11 changes have not yet run on GitHub Actions. Rust formatting, Clippy, Cargo dependency resolution, license audit, Kernel build and QEMU remain pending exact-commit CI.
- `platform/Cargo.lock` is generated during CI and uploaded as an artifact; it must be reviewed and committed before declaring the hosted workspace fully reproducible.

## C1.3.10 — Git-index metadata inventory

- Enumerate repository content from `git ls-files --cached -z` in a Git checkout.
- Exclude Git's internal `.git` directory by construction while continuing to reject tracked generated files.
- Add regression tests for Git metadata, tracked generated paths, untracked artifacts and source-ZIP fallback.

## C1.3.8 baseline — validated by exact-commit CI #143 and retained by CI #147

- Accept only the x86-64 hardware-managed Accessed bit when validating intermediate page-table entries.
- Preserve rejection of unrelated flags and pass the post-`IRETQ` retention audit with a zero failure mask.
- Preserve the test-only CR3 rollback boundary and keep production CR3 activation at `NO-GO`.
- Establish canonical docs, `MIT OR Apache-2.0` licensing, SPDX identifiers and RHELMA provenance notice.

## Unreleased — C1.3.12 CI bootstrap

- Added a one-time Rust formatting bootstrap for the independent Kernel and Hosted Platform workspaces. CI formats, verifies, tests, and packages the resulting working-tree snapshot.
- Made dependency-license auditing preserve a report even when Cargo metadata resolution fails; failures are isolated and labeled by workspace.
- Source package manifests now disclose tracked working-tree modifications captured after formatting.
- Added regression tests for license-audit diagnostics.


## Unreleased — C1.3.13 exact dependency-license review

### Fixed
- Added exact package/version/registry/declaration/Cargo.lock-checksum-bound reviews for the two legacy `MIT/Apache-2.0` Cargo declarations found by CI #149.
- Kept the SPDX parser strict: slash-form declarations remain rejected globally and unknown packages remain fail-closed.
- Added regression tests for both exact overrides, checksum/version/source mismatches, and audit-report evidence.
- Changed CI from the one-time rustfmt bootstrap to strict `cargo fmt --check` mode because the formatted source snapshot is now included in the full-source artifact.
- Renamed source and governance artifacts from the stale C1.3.11 label to C1.3.13.

### Validation boundary
- CI #149 (`e0a108caf55a884cb4606284c944b810e14a5989`) stopped at dependency-license audit after identifying exactly two legacy declarations. Kernel build and QEMU did not run.
- C1.3.13 remains a candidate until exact-commit CI validates the audit, both workspaces, Kernel build, ELF, ISO and QEMU profiles.


## Unreleased — C1.3.14 physical-frame allocator Clippy fix

### Fixed
- Replaced the inner `while candidate < end` in the physical-frame allocator with a single-pass `if` after `skip_reserved_candidate`, removing the `clippy::never_loop` error without changing the outer memory-region iteration.
- Preserved checked address arithmetic and checked `issued_frames` / `allocated_frames` updates before committing allocator state.
- Strengthened the reservation integration test to assert that the reserved `0x4000` frame is skipped and allocation resumes at `0x5000`.
- Updated the full-source CI artifact identity and metadata expectation to C1.3.14.

### Validation boundary
- CI #151 (`d0a5b04ee6ae5fc610d77fd90e02f8dc2d9d1028`) passed repository checks, formatting, dependency audit, host memory tests, freestanding memory checks, platform tests, and memory-core Clippy prerequisites, then failed at `clippy::never_loop` in `crates/zyros-memory-core/src/frame.rs`.
- C1.3.14 is a candidate only. Rustfmt, both Clippy jobs, Kernel build, ELF inspection, ISO creation and the QEMU matrix must pass on the exact resulting commit before acceptance.


## Unreleased — C1.3.15 CI #152 closeout and interrupt/timer architecture plan

### Documentation and governance
- Recorded exact-commit acceptance of C1.3.14 after CI #152.
- Accepted ADR-033 for the exact locked dependency set after the 86-package audit reported zero policy failures.
- Consolidated the C1.3.14 roadmap acceptance gate and corrected the Hosted Platform lockfile wording so artifact inclusion is not confused with Git-index membership.
- Added proposed ADR-034 for staged x86-64 interrupt-controller and hardware-timer bring-up.
- Updated the next full-source artifact identity to C1.3.15.

### Validation boundary
- This is a documentation/architecture-planning candidate based on the exact CI #152 source artifact. It does not add an IRQ driver, APIC code, MMIO mapping implementation, timer, scheduler or production CR3 activation.
- The next implementation must first provide validated ACPI/MADT discovery and audited Uncacheable MMIO mappings. Normal boot continues to keep IF disabled.


## C1.3.16 / C1.3.17 — B2.0A ACPI RSDP discovery (accepted by CI #157)

### Added
- Added the Limine RSDP request using the protocol-defined request identifier.
- Added a fail-closed, read-only ACPI RSDP capture path for Limine base revision 4+.
- Converted the returned HHDM virtual address to a physical address and checked the RSDP/root-header ranges against ACPI-reclaimable, ACPI-NVS and reserved-mapped memory.
- Validated RSDP signature, v1 checksum, extended revision/length/checksum and root-table selection; root-table header coverage is range-checked without imposing an unsupported alignment requirement.
- Added a pointer-free ACPI RSDP summary to `BootInfoSnapshot` and cleared the Limine RSDP response pointer with the existing boot responses.
- Added synthetic ACPI 1.0/2.0+ parser and ACPI memory-region contract tests, including unaligned root-table address coverage.
- Updated the QEMU harness to require the synthetic parser marker in every profile and a real Limine RSDP snapshot in the normal q35 profile.
- Updated CI packaging and metadata expectations to C1.3.16.

### Validation boundary
- CI #155 compiled and packaged this candidate, then failed in the Normal QEMU profile because the selected root-table address was rejected for an unsupported alignment assumption.
- C1.3.17 removed that assumption. Exact-commit CI #157 passed Rustfmt, dependency governance, host/freestanding/platform checks, both Clippy jobs, Kernel/ELF/ISO and all five QEMU profiles; the Normal profile validated the unaligned RSDT address `0x0ffe230e`.
- At the accepted C1.3.17 baseline, RSDT/XSDT contents, MADT/FADT parsing, PAT inspection, UC MMIO mappings, APIC, IRQ dispatch and timer remained unimplemented. C1.3.18 adds the separate B2.0B.1 root-table parser candidate. Production CR3 remains NO-GO and IF remains disabled.

## Unreleased — CI #190 bootstrap Stack follow-up

### Changed
- Recorded the exact CI #190 failure point: the Normal guest halts at the
  `post_reclaim_contract` Stack watermark audit after the synthetic reclaim
  contract test; QEMU exit 124 is the host timeout wrapper's consequence.
- Moved the 512-slot critical page-table frame-token pool and activity bitmap
  into the one-shot BSS workspace inventory, with a typed view tied to the live
  allocator lifetime rather than a widened `'static` token lifetime.
- Added a pre-reclaim-contract Stack checkpoint and parser regression coverage
  to isolate the synthetic test's additional transient Stack use.

### Validation boundary
- The source-level Python regression suite passes. Rustfmt, Clippy, Kernel
  build, ELF/ISO and QEMU have not yet validated this candidate; it must not be
  treated as accepted until exact-commit CI passes all five profiles.
