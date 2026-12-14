# ZyrOS engineering status

**Snapshot date:** 2026-12-14
**Kernel package version:** `0.0.80`
**Status:** experimental development; no stable or generally usable OS release.

## 1. Validation snapshot

| Evidence | Commit / run | Result |
|---|---|---|
| Latest accepted exact-commit CI | **GitHub Actions Run `49309782137`** · `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc` | **Passed** · B2.1 WP04 detached APIC UC mapping |
| Previous accepted B2.0C baseline | Run `49213185875` · `ae285068c3d1fa332235ec52b9c89e31d2761151` | **Passed** · PAT discovery and detached UC MMIO |
| Latest WP05 candidate CI #299 | Run `49332299987` · `768681c438bfaab48c1ed0dd5b92ac0507c2ac93` | **All CI passed**; Gate A.1 acceptance withheld pending Intel SDM field-width correction |
| Current WP05 implementation candidate | Correction based on CI #299 commit `768681c438bfaab48c1ed0dd5b92ac0507c2ac93` | **8-bit Local APIC Max-LVT correction prepared**; 411 local tests pass; exact-commit Rust CI pending |
| Latest Python repository regressions | Run `49332299987` | **410 passed**; Project Metadata passed |\n| Corrected WP05 candidate local regressions | Local candidate based on CI #299 | **411 passed**; Project Metadata passed; Rust toolchain unavailable locally |
| Latest accepted Python repository regressions | Run `49309782137` | **403 passed**; Project Metadata passed |
| Python repository regressions | Run `49213185875` | **378 passed** |
| Host Memory Core | Run `49309782137` | **89 tests passed + 1 compile-fail documentation test** |
| QEMU-only memory telemetry build | Run `49309782137` | **90 tests passed + 1 compile-fail documentation test** |
| Hosted platform contracts | Run `49309782137` | **33 tests passed** across four crates |
| Dependency governance | Run `49309782137` | **86 packages audited; zero policy failures** |
| Rustfmt / Clippy | Run `49309782137` | Both Rust workspaces formatted; both Clippy jobs passed with non-blocking warnings |
| Kernel / ELF / W^X / ISO | Run `49309782137` | Release Kernel, both ISOs and ELF/W^X passed; four PT_LOAD segments checked; no writable+executable segment |
| QEMU profiles | Run `49309782137` | **9/9 passed**; WP04 detached APIC marker passed in all eight applicable specialized profiles |
| PAT / detached MMIO | Run `49309782137` | PAT contract and WP04 detached APIC mapping passed; eight specialized profiles reported live-evidence round-trip and rollback |
| ACPI platform snapshots | Run `49213185875` | RSDT, MADT and FADT checksums valid; one processor, one IOAPIC, five overrides; PM-timer metadata captured |
| Bootstrap Stack | Run `49309782137` | Peak high-water **23,736 B**; minimum headroom **41,544 B** across 615 observations and nine profiles |
| Runtime allocator telemetry | Run `49213185875` | PMM peak **517 frames**; Buddy peak **15 frames / 5 blocks**; 57 occupied free-block slots |
| Production CR3 activation | Current | **NO-GO** · candidate-root activation remains test-only |
| Stable OS release | Current | **Not released** |

B2.0A through B2.0C are accepted at their exact-commit CI baselines. Run
`49159012712` accepted the bounded MADT/FADT parser and its pointer-free
3,008-byte BSS snapshot. Run `49213185875` accepted the read-only PAT discovery
and detached UC MMIO mapping implementation boundary. Neither acceptance
authorizes real APIC/IOAPIC access or Production CR3 activation.

## Accepted B2.1 WP04 — exact-commit CI #49309782137

- Exact accepted source commit: `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`.
- 403 Python regressions, Project Metadata, both Rustfmt workspaces,
  dependency governance (86 packages, zero policy failures), Memory Core,
  Hosted Platform (33 tests), Clippy, Kernel Release, ELF/W^X, both ISOs,
  resource inventories and all nine QEMU profiles passed.
- The WP04 APIC detached-mapping marker passed in all eight applicable
  specialized profiles. Normal Boot intentionally excludes the Buddy/APIC test.
- Production ELF: 480,328 B; PT_LOAD memory union: 1,807,775 B; allocated
  NOBITS: 1,425,408 B. QEMU validation-only static storage: 139,264 B; excluded
  from the default Production ELF.
- Stack high-water: 23,736 B; minimum headroom: 41,544 B. PMM peak: 517 frames;
  Buddy peak: 15 frames / five blocks; maximum occupied free-block slots: 58.
- This accepts detached map/translate/rollback/unmap only. No active-root MMIO,
  volatile register access, Production CR3 activation or interrupt enablement.

## WP05 Gate A.1 — CI #299 passed; specification correction required

- Exact tested commit: `768681c438bfaab48c1ed0dd5b92ac0507c2ac93`;
  Run `49332299987` completed successfully in 2m32s.
- 410 Python regressions, both Rustfmt workspaces, dependency governance
  (86 packages, zero policy failures), Memory Core, Hosted Platform (33 tests),
  Clippy, Kernel Release, ELF/W^X, both ISOs and all nine QEMU profiles passed.
- `ZYROS_APIC_DISCOVERY_CONTRACT_PASSED` was observed in all eight specialized
  profiles; Normal Boot correctly omitted the feature-gated decoder contract.
- Production ELF remains 480,328 B, PT_LOAD memory union 1,807,775 B and
  allocated NOBITS 1,425,408 B, matching the accepted WP04 baseline.
- Validation ELF: 615,320 B; PT_LOAD memory union 2,058,407 B; NOBITS
  1,609,728 B; validation-only static storage 139,264 B.
- Stack high-water 23,736 B; minimum headroom 41,544 B; PMM peak 517 frames;
  Buddy peak 15 frames / five blocks; maximum occupied free-block slots 56.
- Independent Intel SDM review found that Local APIC Max LVT Entry is bits
  23:16 (eight bits), not bits 22:16 (seven bits). The candidate decoder
  incorrectly rejected bit 23; its contract test shared the same assumption.
  Therefore Gate A.1 is not accepted yet. Correct the decoder and tests, then
  rerun exact-commit CI before starting Gate A.2.
- No MMIO/volatile access, active-root mapping, TLB invalidation, CR3/CR4
  mutation or interrupt enablement was introduced.

## Latest WP05 candidate CI #298 — Run 49328703192

- Exact tested commit: `d6a193017c27901d05e6e59e59194330f1222f4d`.
- All 410 Python repository regressions and Project Metadata passed.
- Kernel Rustfmt failed only on canonical line wrapping in the two new
  `apic_discovery` Rust files. Hosted Platform Rustfmt passed.
- The exact formatting-only correction is prepared; no executable logic,
  feature gating, resource capacity, MMIO, CR3/TLB or interrupt behavior changes.
- Formal dependency governance and all later steps did not run. The early
  `cargo metadata unavailable` diagnostic occurred before toolchain installation
  and inspected zero packages; it is not a policy failure or successful audit.
- Rust build, Memory Core, Hosted Platform tests, Clippy, ELF/W^X, ISO,
  resource inventory and all nine QEMU profiles remain pending.

## Current WP05 candidate — Gate A.1 pure decoders and GSI topology

- Candidate source is based on the exact accepted WP04 commit above.
- New QEMU-only module `interrupts::apic_discovery` implements pure Local APIC
  Version and IOAPIC ID/Version decoding, ID/MADT reconciliation and checked
  inclusive GSI ranges. The strict policy supports Local APIC versions
  `0x10..=0x15`, IOAPIC versions `0x11`/`0x20`, version-aware PCH bit-15
  Scratchpad/PRQ flags, and version-specific maximum index (23 for `0x11`, 119 for `0x20`).
- Tests cover reserved bits, unsupported versions, ID mismatch, count mismatch,
  inclusive adjacency/overlap, overflow and index boundaries. The contract is
  wired only into the eight specialized QEMU profiles.
- Local candidate checks: 410 Python tests passed; Project Metadata passed.
  Rustfmt/Cargo are unavailable locally, so exact-commit CI remains pending.
- No MMIO, volatile access, active-root mapping, TLB invalidation, CR3/CR4
  mutation or hardware register access is introduced.

## Historical WP04 failure — CI #49303399454

- Exact tested commit: `d148540af2bb71d7902739b6595b848983019138`.
- Both Rustfmt workspaces passed; dependency governance audited 86 packages
  with zero policy failures. Memory Core, Hosted Platform and both Clippy
  jobs passed.
- Production Kernel Release, ELF inspection, W^X validation, normal ISO and
  Normal QEMU boot passed.
- The `qemu-exception-test` build failed because nested `apic_mapping.rs`
  resolved `cpu`, `paging_build`, `paging_inspect` and `pat` through the
  immediate `interrupts` module instead of the parent `x86_64` module.
- The normal boot profile intentionally does not compile or execute the
  WP04 Buddy/APIC detached-mapping experiment. The exception build and eight
  specialized QEMU profiles remain unaccepted.
- Proposed correction is limited to import paths and a Python regression test.
  No runtime mapping, rollback, permissions, allocator, CR3/TLB or RAM-capacity
  behavior changes.
- Normal-profile metrics: ELF 480,328 B; PT_LOAD memory union 1,807,775 B;
  NOBITS 1,425,408 B; stack high-water 23,736 B; minimum headroom 41,544 B.
- Production CR3 remains NO-GO.

## Accepted B2.0C PAT/MMIO — CI #49213185875

- Stable WBS: `ZYR.02.01.01.004`; ADR-043 is Accepted for this staged boundary.
- Exact accepted source commit:
  `ae285068c3d1fa332235ec52b9c89e31d2761151`.
- CPUID.PAT is detected; IA32_PAT is captured read-only after the feature check.
  Normal QEMU reported `available=1`, raw `0x0000010500070406`, exact-UC index
  `3`. No `WRMSR` or MTRR change is introduced.
- PAT selectors are decoded for 4 KiB and large leaves. The detached mapper
  requires a matching PAT snapshot and physical-page-bound UC audit token;
  ordinary borrowed-RAM mapping APIs remain prohibited for MMIO.
- Exact-commit CI passed 378 Python regressions, Host Memory Core (89 plus one
  compile-fail Doc Test), QEMU telemetry Memory Core (90 plus one compile-fail
  Doc Test), 33 Hosted Platform tests, 86-package dependency governance,
  both Rustfmt workspaces, both Clippy jobs, Kernel Release, ELF/W^X, resource
  inventory, ISO and all nine QEMU profiles.
- PAT policy contract passed in 9/9 profiles. The synthetic detached UC MMIO
  map/translate/unmap round-trip passed in all eight applicable specialized
  profiles. The Normal profile intentionally omits the Buddy experiment.
- Stack high-water was 23,752 B with 41,528 B minimum headroom across 615
  observations. PMM peak was 517 frames; Buddy peak was 15 frames / five
  blocks; peak occupied free-block slots were 57.
- Production ELF: 461,040 bytes; PT_LOAD memory union: 1,810,711 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 registered production objects;
  99.61% named-BSS coverage; zero workspace overlap.
- **Validation boundary:** the QEMU round-trip uses a synthetic audit token.
  It does not exercise a live active-root alias inventory, activate CR3,
  dereference the synthetic device address or access real hardware. The alias
  collector's `PhysicalAliasStorageFull` result must be treated as an
  incomplete inventory by every future caller.
- No IA32_PAT writes, MTRR changes, active device mappings, APIC/IOAPIC
  register access, interrupt enablement, SMP startup or Production CR3
  activation are authorized. The 256 MiB QEMU guest is not a minimum-RAM
  support claim.

## B2.1 WP01 — APIC candidate-resource registry (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP01`; parent package `ZYR.02.01.02.001`.
- Exact accepted source commit: `c86157c3d39fa257b4497f7309a04935e60fc057`.
- Exact-commit GitHub Actions Run: `49253447815`.
- Acceptance: repository regressions, project metadata, both Rustfmt workspaces,
  dependency-license audit, host and QEMU Memory Core tests, hosted-platform
  tests, both Clippy jobs, Kernel Release, ELF/W^X, ISO, resource inventory and
  all nine QEMU profiles passed.
- Dependency governance inspected 86 packages with zero policy failures.
- Normal QEMU verified the candidate-only registry against the live MADT and
  BSP snapshot: Local APIC `0xFEE00000`, one IOAPIC at `0xFEC00000`, ID 0,
  GSI base 0. The APIC resource contract marker passed.
- No IA32_APIC_BASE access, APIC register access, MMIO, port I/O, page-table
  mutation, PIC/LINT masking, CR3 transition or interrupt enablement occurred.
- Production ELF: 466,552 bytes; PT_LOAD memory union: 1,811,975 bytes;
  allocated NOBITS: 1,425,408 bytes. The separate QEMU validation ELF is
  larger because it includes validation-only Buddy page-table test workspaces.
- Bootstrap Stack: peak observed high-water 23,736 bytes; minimum headroom
  41,544 bytes across 615 observations and nine QEMU profiles.
- Runtime allocator telemetry: PMM peak 517 frames; Buddy peak 15 frames,
  five blocks and 60 occupied free-block slots. The Buddy free-block
  workspace still requires 64,951 of 65,536 slots; its 585-slot source-derived
  margin does not authorize a capacity reduction.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim.

## B2.1 WP02 — active-root APIC alias inventory (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP02`; parent package
  `ZYR.02.01.02.001`; ADR-045.
- Exact accepted source commit:
  `2c0d2572b37373f5941bac6a5b6c76935d516908`.
- Exact-commit GitHub Actions Run: `49262902548`.
- Acceptance: 391 repository Python regressions, both Rustfmt workspaces,
  dependency governance (86 packages; zero policy failures), host and QEMU
  Memory Core, Hosted Platform, both Clippy jobs, Kernel Release, ELF/W^X,
  ISO, resource inventories and all nine QEMU profiles passed.
- The complete active page-table frame inventory precedes physical-alias
  collection. The Local APIC and each IOAPIC page are independently audited
  against one read-only IA32_PAT snapshot.
- Normal QEMU reports Local APIC `0xFEE00000` and IOAPIC `0xFEC00000`, each
  with `aliases=0`, `pat_uc_index=3`, and `audit=passed`. A complete empty
  alias set is valid; it is not a truncated inventory and does not imply that
  the device is mapped or safe to dereference.
- The per-page collector uses 32 fixed records of 56 bytes, reusing the same
  storage sequentially. Temporary stack storage is 1,792 bytes; no permanent
  BSS workspace or heap allocation is added.
- The resulting `ApicAliasAuditSet` binds page-specific audit tokens to one
  PAT snapshot. It does not authorize APIC register access or MMIO by itself.
- Production ELF: 471,752 bytes; PT_LOAD memory union: 1,813,975 bytes;
  allocated NOBITS: 1,425,408 bytes. Static inventory: 22 registered objects,
  1,419,888 tracked symbol bytes, with 99.61% named BSS coverage.
- Bootstrap Stack: peak observed high-water 23,736 bytes; minimum headroom
  41,544 bytes across 615 observations and nine QEMU profiles.
- Runtime allocator telemetry: PMM peak 517 frames; Buddy peak 15 frames.
  The 64,951-slot Buddy free-block requirement still leaves only 585 slots
  in its 65,536-slot capacity; no capacity reduction is authorized.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim. Normal boot remains interrupt-disabled; no APIC-base read, APIC
  register access, MMIO mapping, page-table mutation or CR3 change occurred
  in WP02.

## B2.1 WP03 — read-only IA32_APIC_BASE mode snapshot (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP03`; ADR-046.
- Exact accepted source commit: `e1b0646aa23f17ea579a9b8846f863e4a100e74b`.
- Exact-commit GitHub Actions Run: `49281404088`.
- All 395 Python regressions, both Rustfmt workspaces, dependency governance
  (86 packages; zero policy failures), Memory Core, Hosted Platform, Clippy,
  Kernel Release, ELF/W^X, ISO, resource inventories and all nine QEMU profiles
  passed.
- Every QEMU profile reported `mode=xapic`,
  `raw=0x00000000fee00900`, `physical_base=0x00000000fee00000`, `bsp=1` and
  `madt_reconciliation=match`. The APIC base snapshot is read-only.
- Production ELF: 480,328 bytes; PT_LOAD memory union: 1,807,775 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 registered static objects and
  1,419,888 tracked static-symbol bytes. WP03 adds no permanent APIC workspace.
- Bootstrap Stack high-water: 23,736 bytes; minimum headroom: 41,544 bytes
  across 615 observations and nine QEMU profiles.
- Runtime allocator telemetry: PMM peak 517 frames; Buddy peak 15 frames.
  The 64,951-slot Buddy free-block requirement still leaves 585 slots of
  source-derived margin; no capacity reduction is authorized.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim. WP03 does not map MMIO, access APIC registers, change CR3 or enable
  interrupts.

## B2.1 WP04 — detached test-only APIC UC mapping transaction (Accepted)

- Exact accepted source commit: `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`;
  GitHub Actions Run `49309782137` passed all nine QEMU profiles.
- The eight applicable specialized profiles proved two-page detached mapping,
  translation, duplicate rejection, rollback, full teardown and empty workspace.
  Each reported ten active table frames, zero aliases, 1,792 bytes of bounded
  alias storage, UC PAT selector 3, fresh alias audit and zero TLB invalidations.
- Production ELF remains 480,328 bytes; no permanent APIC BSS/heap workspace
  was added. The candidate root was never loaded into CR3.
- WP04 does not prove active-root mapping, local TLB invalidation for active
  mappings, volatile MMIO access or APIC register operation.

## B2.1 WP05 — Gate A.1 pure APIC decoders and GSI topology (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP05`; ADR-048.
- Exact accepted source commit: `9106d521bcb634758a14c0f17290ef3313dfbbe9`.
- Exact-commit GitHub Actions Run: `49338123368`; result: **SUCCESS**.
- 411 Python regressions passed; both Rustfmt workspaces passed; dependency
  governance audited 86 packages with zero policy failures. Memory Core host,
  freestanding and telemetry checks, Hosted Platform (33 tests), Clippy,
  Kernel Release, ELF/W^X, both ISOs, resource inventories and all nine QEMU
  profiles passed.
- The corrected Local APIC Version decoder uses the full eight-bit Max LVT
  field (bits 23:16), EOI-broadcast suppression bit 24 and reserved bits 31:25.
  The discovery contract marker passed in all eight specialized QEMU profiles
  and was absent from Normal Boot.
- Production ELF: 480,328 bytes; PT_LOAD memory union: 1,807,775 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 registered static objects.
- Validation ELF: 615,304 bytes; PT_LOAD memory union: 2,058,343 bytes;
  allocated NOBITS: 1,609,728 bytes; validation-only storage: 139,264 bytes.
  The production ELF/BSS baseline is unchanged.
- Bootstrap Stack high-water: 23,736 bytes; minimum headroom: 41,544 bytes.
  PMM peak: 517 frames; Buddy peak: 15 frames. The 64,951-slot free-block
  requirement leaves 585 slots; no capacity reduction is authorized.
- Gate A.1 proves pure register decoding and checked GSI topology only. It does
  not map the active root, execute TLB invalidation, access volatile MMIO or
  enable interrupts.

## WP05 Gate A.2.1 — fixed active-root APIC window preflight (CI passed; audit correction pending)

- Stable ID: `ZYR.02.01.02.001-WP05-A2.1`; ADR-049.
- Exact CI Run: `49355523053` on commit
  `22d4cc447683b7d50a9f9c4587ef81e35ca2cfbf`; Workflow **SUCCESS**.
- Fixed base: `0xffff_fe00_0000_0000`, 2 MiB aligned and canonical in 4-/5-level
  paging. The reserved interval has one leading guard, up to nine APIC pages,
  and one trailing guard.
- The active-root preflight passed in all eight specialized QEMU profiles;
  Normal Boot contained none of the validation markers. Runtime evidence
  reported two APIC pages, both guards, unchanged CR3/CR4 state, IF=0 and zero
  TLB invalidations.
- Production ELF is byte-identical to the prior accepted baseline:
  480,328 bytes, SHA-256
  `4df7d4f66896e5834a2f3a2062a1fdd5a77a251deeaa6ec5743943906997d85d`.
  Production PT_LOAD memory is 1,807,775 bytes; allocated NOBITS is
  1,425,408 bytes. Validation ELF grew by 2,856 PT_LOAD bytes, with BSS
  unchanged at 1,544,192 bytes.
- Stack high-water remains 23,736 bytes and minimum headroom 41,544 bytes.
  PMM peak is 517 frames; Buddy peak is 15 frames. The 64,951-slot free-block
  requirement leaves 585 slots; no capacity reduction is authorized.
- Post-CI audit found `TlbCpuState::capture()` indirectly executes `RDMSR`
  through `PagingCpuState::capture()`, contrary to ADR-049's no-MSR rule.
  The follow-up uses direct CR3/CR4 reads plus CPUID-only feature queries.
- The serial claim `page_table_mutations=0` is also too broad because hardware
  may set Accessed bits on HHDM translations used by the inspector (ADR-031).
  The follow-up candidate replaces it with `software_pte_writes=0`; no software PTE write is issued.
- The full CI passed, but formal Gate A.2.1 acceptance is held until this
  narrow audit correction passes a fresh exact-commit CI.

## WP05 gates still blocked

- Gate A.2.2 active-root MMIO mapping, local `INVLPG`, rollback, table-frame
  reclamation and post-unmap alias proof have not started. The intended design
  reuses at most `levels - 1` frames from the existing 16-frame QEMU-only Buddy
  test zone, with no permanent workspace.
- Gate B Local APIC/IOAPIC volatile register discovery and fail-closed masking
  remain blocked until Gate A.2.2 is accepted and a separate first-volatile-
  access review approves the accessors.
- External route enablement, IRQ dispatch, timers, IPI and SMP remain out of
  scope. Production CR3 remains NO-GO.

### 1.1 Cross-cutting resource-efficiency policy

ADR-038 and [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md) define the
proposed cross-cutting resource policy across Kernel, services, workloads,
Intelligence, Device Fabric and the build pipeline. The expanded proposal
specifies hierarchical Resource Budget Contracts, per-dimension pressure
handling, fairness/anti-starvation, deterministic enforcement, an advisory-only
AI boundary, adaptive-control stability and privacy-bounded telemetry. ADR-038
remains Proposed for review; none of these future runtime controls is claimed
as implemented.

R-01A ELF/load-image inventory was accepted by exact-commit CI #234 and
revalidated by Run `49119570605`. The default production ELF is 446,720 bytes,
with a 1,805,775-byte PT_LOAD memory union, 1,355,776 bytes of `.bss`, and
1,421,312 allocated NOBITS bytes. The separate QEMU validation ELF is 563,720
bytes with a 2,062,991-byte PT_LOAD memory union and 1,609,728 NOBITS bytes.
The QEMU guest is configured with 256 MiB; this does **not** establish a
minimum-RAM support target.

R-01B static-workspace inventory was accepted by exact-commit CI #235 and
revalidated by Run `49119570605`. The validation ELF retains the 23-object registry and
1,556,136 tracked symbol bytes. The default production ELF has 21 registered
objects and 1,416,872 tracked symbol bytes; the 136 KiB Buddy page-table test
pool and alias inventory are excluded. The inventory validates exact symbols,
capacities, alignment, non-overlap and unregistered large static objects. It
does not claim live occupancy.

R-01C physical-memory accounting was accepted by exact-commit CI #236 on
`297a3e3f889b83a161424bd1faffdfccacef230e` and revalidated by Run
`49119570605`. The normal 256 MiB QEMU profile contains 64,952 allocatable PMM
frames and 58 Buddy zones. The host-side collector reconciles memory-map ranges, reservation
records, PMM frames, page-table ownership, HHDM coverage, Buddy metadata and
committed zones. It adds no Kernel runtime instrumentation. See
[RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md](RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md).

R-01D1 was accepted by exact-commit CI #237 and revalidated by Run
`49119570605`. The report aggregates 598 Bootstrap Stack phase observations
across all nine QEMU profiles. The latest maximum observed high-water is
15.87 KiB and the minimum headroom is 47.88 KiB. This remains observed
bootstrap-stack telemetry, not a worst-case proof for future SMP, threads or
user-mode paths.

R-01D2A was accepted by exact-commit CI #238 and revalidated by CI #245 on
`7105d702bce882df36d9ffe6b4a3526e351ce9d2` and revalidated by Run
`49119570605`. The latest read-only cross-profile
workspace matrix records up to 534 reservation records, 58 Buddy zones,
64,952 source-derived free-block slots in the normal profile, 1,053 bitmap
words, 13,456 prepared and committed descriptor bytes, 9 candidate table-frame
tokens, 32 alias records, 525 critical mappings and 505 critical pages. These are profile observations
and source-derived requirements, not allocator peak occupancy. Allocator
QEMU-only PMM/Buddy peak counters are available through R-01D5. Static
workspace live occupancy and steady-state workload memory remain unavailable;
source-derived capacities and cumulative issued-frame counts are not live or
peak occupancy measurements.

K-04D4 was accepted by exact-commit CI #242. The typed Activation Readiness
phase retains the expected normal-boot `NO-GO` decision with exactly one
`RollbackMechanismNotVerified` blocker. The CR3 rollback profile passed its
post-resume verification, but production CR3 activation remains **NO-GO**.
See [RESOURCE_STACK_HIGH_WATER.md](RESOURCE_STACK_HIGH_WATER.md) and
[RESOURCE_CROSS_PROFILE_WORKSPACES.md](RESOURCE_CROSS_PROFILE_WORKSPACES.md).

R-01D3 ([ADR-039](decisions/ADR-039-compact-buddy-free-block-slots.md)) was
accepted by exact-commit CI #243. `BuddyFreeBlockSlot` is now 16 bytes with an
explicit occupancy flag. The static array fell from 1.5 MiB to 1 MiB, saving
512 KiB without changing the 65,536-slot capacity, split/merge behavior or PMM
fallback. The CI #245 normal 256 MiB QEMU profile requires 64,952 slots,
leaving 584 (99.11% utilization), revalidated by Run `49119570605`. The higher
requirement than CI #243 reflects
additional PMM frames made available by excluding the Buddy validation-only
workspaces from the production image; it is not live occupancy.

R-01D4 ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md)) was
accepted by exact-commit CI #245 (`7105d702bce882df36d9ffe6b4a3526e351ce9d2`)
and revalidated by Run `49119570605`.
The default production ELF excludes the 128 KiB Buddy test pool and 8 KiB alias
inventory; all eight specialized QEMU profiles retain the full experiment.
The default ELF is 446,720 bytes with 1,421,312 NOBITS bytes, compared with
563,720 bytes and 1,609,728 NOBITS bytes for the validation ELF. The 136 KiB
named workspace removal is not conflated with the 184 KiB NOBITS delta.

R-01D5 ([ADR-041](decisions/ADR-041-runtime-allocator-high-water-telemetry.md))
was accepted at exact source commit
`49d77ee7ea1101d40dbfba8665e2a8e073717e26`, CI Run `49028232128`, and was
revalidated by exact-commit Run `49119570605`. It adds feature-gated PMM and
Buddy high-water counters and a nine-profile collector
without changing allocator capacity, ownership, fallback or production build
behavior. The nine-profile report measured a 517-frame PMM peak, a 15-frame
Buddy peak, and 58 peak occupied Buddy free-block slots. The CR3 rollback
profile retained 512 PMM frames at its final snapshot; this is a final retained
count, not an additional peak. These measurements use a 256 MiB QEMU test
configuration and do not establish a minimum-RAM support claim.

## 2. Accepted K-02B.3 — BSS-backed critical page-table token workspace

GitHub Actions #193 on commit `df0333d` passed all five QEMU profiles. The
512-slot critical page-table frame-token workspace and activity bitmap use the
reserved kernel BSS workspace. Typed token views remain tied to the live PMM
allocator lifetime; no `PhysicalFrame<'static>` ownership token is created.

The 16 KiB engineering target was met in all five profiles; the existing 2 KiB
hard minimum remained unchanged. This acceptance covers measured bootstrap
Stack and tested rollback paths only. It does not authorize production CR3
activation, SMP, user-mode isolation or a stable release.

## 3. Accepted K-03 and K-03A — PMM fallback and ACPI BSS storage

CI #197 on exact commit `23955c7c8b80f22e8788dea88c7cefc6c9439c36`
passed all nine QEMU profiles and proved the four Buddy capacity-only fallback
paths. Each fallback reconstructed PMM, preserved frame/reservation accounting,
performed a real allocation/release probe and reported
`pmm_probe=1 committed=0 restored=1`. Non-capacity errors remain fail-closed;
normal Buddy profiles still require the one-way ownership commit and per-zone
inventory audit.

CI #199 on exact commit
`e3b12554bb9ddf8ec9f8f33c99471c391bc8048c` accepted K-03A. The bounded ACPI
root-table catalog is stored in the one-shot `BootInfoStorage` BSS object
alongside normalized memory regions. `BootInfoSnapshot` now holds only
references/scalars and has a compile-time 32-byte size guard. The snapshot
reservation covers the complete combined backing range; one-shot publication,
ACPI validation/checksums, Limine response-pointer clearing and immutable
access semantics remain in place.

CI #199 passed 93 Python repository regressions, 88 host memory-core tests,
one compile-fail documentation test, 33 hosted-platform tests, dependency
governance (86 packages, zero policy failures), both Clippy jobs, Kernel build,
ELF/W^X checks, ISO creation and all nine QEMU profiles. All four Buddy
capacity-fault profiles again proved PMM restoration with a real
allocation/release probe. QEMU diagnostics also report an available ACPI RSDP
and a valid-checksum RSDT catalog with five entries.

| QEMU profile | Final Stack headroom |
|---|---:|
| Normal | 48,216 B |
| Exception | 48,216 B |
| IST1 | 48,216 B |
| CR3 rollback | 49,224 B |
| HHDM NX rollback | 47,944 B |
| Buddy free-block fallback | 48,232 B |
| Buddy bitmap fallback | 48,232 B |
| Buddy prepared-descriptor fallback | 48,232 B |
| Buddy committed-descriptor fallback | 48,232 B |

All nine profiles retain the 256-byte canary, 2 KiB hard minimum and at least
47,944 bytes final headroom. The 16 KiB engineering target is met in every
profile without enlarging the 64 KiB bootstrap Stack or weakening checks.
K-03 and K-03A are accepted.

## 4. Accepted K-03B — linker BSS output alignment

CI #199 exposed a linker warning because the output `.bss` section was only
4 KiB aligned while `BuddyPageTableTestMemory` requires 64 KiB. K-03B aligned
the output section to 64 KiB and added a linker assertion. CI #200 then
confirmed the linker warning was gone but exposed a false negative in the ELF
audit: `nm -C` emitted the fully qualified Rust symbol while the audit matched
only the final whitespace-delimited field.

**Accepted by exact-commit CI #201** (`9d5a441ebb37ab4acf49f706346c121d2136e613`, run
[48388511565](https://github.com/alimousavifard/ZyrOS/actions/runs/48388511565)). The corrected audit found the actual Buddy pool at
`0xffffffff80230000`, proved 64 KiB alignment, and confirmed that none of the
four ELF PT_LOAD segments is writable and executable. Kernel build and ISO
creation passed; all nine QEMU profiles passed, including exception, IST,
test-only CR3 rollback, HHDM NX rollback and all four Buddy capacity-fallback
profiles.

CI #201 passed 98 Python repository regressions, 88 host memory-core tests,
one compile-fail documentation test, 33 hosted-platform tests, dependency
governance (86 packages, zero policy failures), both Clippy jobs, Kernel build,
ELF/W^X checks, ISO creation and all nine QEMU profiles. Final Bootstrap Stack
headroom was 47,944–49,224 bytes; the 16 KiB engineering target and 2 KiB hard
minimum passed in every profile. The 64 KiB bootstrap Stack, 256-byte canary,
BSS reservations, ownership contracts, PMM fallback, NX, TLB and rollback
behavior remain intact. **K-03B is accepted.**

Clippy/build warnings remain as engineering debt: 58 memory-core Clippy
warnings, 51 Kernel build warnings and hosted-platform warnings. Do not apply
broad `cargo clippy --fix` changes without reviewing semantics and exact diffs.

The next architectural milestone is **K-04 Typed Boot Phases**. Production
CR3 activation remains **NO-GO**.

## 5. Accepted K-04A through K-04D3

### K-04A — Typed captured-boot-state handoff (Accepted — CI #203)

The private `CapturedBootState` groups `BootWorkspaces`, the validated
`BootInfoSnapshot`, early Bootstrap Stack bounds and Limine base revision.
`run_after_boot_info()` accepts this single typed value and destructures it at
entry. The existing `#[inline(never)]` boundary and both
`post_boot_info_capture` / `post_boot_info_phase_handoff` Stack checkpoints
remain unchanged. No PMM, paging, allocator or rollback logic moved.

CI #202 (`4096592`) exposed a stale source-level matcher in
`tests/test_boot_phase_split.py`; it still searched for the old multiline
five-argument call. CI #203 (`e21edca260b7d8b99a8ed0afa0d119cf8daa1f45`)
fixed the matcher and passed the full exact-commit workflow:
101 Python repository regressions; 88 host memory-core tests plus one
compile-fail documentation test; 33 hosted-platform tests; 86 dependency
packages with zero policy failures; strict Rustfmt; both Clippy jobs; Kernel
build; ELF/W^X; ISO; and all nine QEMU profiles.

Final Bootstrap Stack headroom was 48,168–49,448 bytes across all nine
profiles. The 16 KiB engineering target and 2 KiB hard minimum passed in every
profile; the 64 KiB Stack and 256-byte canary are unchanged. K-04A is accepted.

### K-04B1 — Read-only machine inventory extraction (Accepted — CI #205)

The read-only machine-inventory operations now live in
`src/boot/orchestrator/machine_inventory.rs`:

- Direct-map view creation and HHDM/frame-size configuration validation.
- Active IDT/GDT/TSS/IST1 mapping audit.
- Linker-defined Kernel image layout and active mapping audit.
- Active page-table frame enumeration, zero-capacity rejection, root identity,
  record validity and duplicate-frame checks.
- Active page-table memory-ownership classification, per-frame HHDM audit and
  full boot direct-map coverage audit.

The helpers return compact typed `KernelImageEvidence` and
`PageTableMappingEvidence` values. Active page-table records remain borrowed
from the caller-owned BSS workspace. Both intermediate page-table Stack
checkpoints remain at their original boundaries. No reservation records,
reclaim evidence, PMM state, page-table mappings or allocator ownership were
changed.

CI #204 (`658a2c0`) stopped only at strict Rustfmt after 107 Python regressions
and metadata validation. CI #205 (`f01a46ffa9e1395175d84aa5aec4e25e6e5b1346`)
accepted the formatting recovery and the complete workflow:

- 107 Python repository regressions passed.
- 88 host memory-core tests and one compile-fail documentation test passed.
- 33 hosted-platform tests passed across four crates.
- 86 resolved dependency packages passed governance with zero policy failures.
- Strict Rustfmt passed with no changed Rust files.
- Freestanding memory-core checks and both Clippy jobs completed.
- Kernel build, ELF inspection, 64 KiB Buddy BSS alignment and W^X audit passed.
- ISO creation succeeded and all nine QEMU profiles passed.

The nine QEMU profiles retained final Stack headroom from 48,168 to 49,448
bytes. Each profile passed the 16 KiB engineering target, 2 KiB hard minimum,
256-byte canary and final watermark audit. All nine debug-console logs contain
the final Stack watermark PASS marker and no `[FAIL]` marker. K-04B1 is
accepted.

### K-04B2A — Typed descriptor-state capture (Accepted — CI #207)

CI #207 accepted exact commit
`a5492129345e744306ae38284d9e279e3b33a84f`
(`Format orchestrator module declarations`). The descriptor contract test,
IDTR/GDTR capture, CS/SS/TR/LDTR selector reads and active TSS inspection now
live in `src/boot/orchestrator/descriptor_state.rs`. `DescriptorStateEvidence`
retains all values used by later descriptor-preservation and reclaim audits.

The helper remains read-only, non-inlined and fail-closed for active LDT,
invalid TSS and missing kernel-owned TSS backing. The
`post_descriptor_state_capture` Stack checkpoint remains immediately after
the typed handoff. CI #207 passed 113 Python regressions, 88 host memory-core
tests plus one compile-fail documentation test, 33 hosted-platform tests,
86 dependency packages with zero policy failures, strict Rustfmt, freestanding
memory-core checks, both Clippy jobs, Kernel build, ELF/W^X, ISO and all nine
QEMU profiles. Final Stack headroom was 48,072–49,352 bytes; all nine profiles
passed the 16 KiB engineering target. All nine debug-console logs contain the
final Stack watermark PASS marker and no `[FAIL]` marker.

### K-04B2B1 — Typed reservation and reclaim audit evidence (accepted)

`src/boot/orchestrator/reservation_state.rs` wraps the read-only reservation
coverage audit in `ReservationCoverageEvidence` and groups the complete
bootloader-reclaim readiness inputs in `ReclaimReadinessInputs`. The one-shot
`BootInfoSnapshot` is consumed by the readiness audit and returned together
with the verified `BootloaderReclaimEvidence`. Reservation construction remains
separate in `reservation_build.rs`; the existing BSS registry is borrowed, not
copied or recreated. The reservation-coverage, pre-reclaim and post-reclaim
Stack checkpoints remain at their original boundaries.

### K-04B2B2 — Reservation construction extraction (Accepted — CI #216)

The writable Kernel image, bootstrap Stack, BootInfo snapshot, active
page-table, descriptor/TSS and allocator-workspace reservation construction
now lives in `src/boot/orchestrator/reservation_build.rs`. The builder consumes
the existing one-shot BSS slot workspace and returns the constructed registry,
reporting counters and snapshot dependency range as typed evidence. Reservation
kinds, owners, lifetimes, insertion order, nested same-owner overlap behavior,
registry capacity and all existing audit boundaries remain unchanged.

Exact-commit CI #216 accepted the cumulative source at
`c81ba6ba9e6ca07848ee17c5d63ceb49cd5e2be0`. The full workflow passed, including
Kernel build, ELF/W^X inspection, ISO generation and all nine QEMU profiles.
The follow-up snapshot-range correction keeps that dependency range only in
the typed reservation evidence. K-04B2B1 and K-04B2B2 are accepted in this
validated source baseline.

### K-04C1 — Typed reclaim-map and initial PMM preparation (Accepted — CI #218)

The accepted source adds `src/boot/orchestrator/pmm_preparation.rs` with two
non-inlined operations:

- `prepare_reclaim_map` consumes the unique `BootInfoSnapshot` and verified
  `BootloaderReclaimEvidence`, borrows the existing reservation registry, and
  returns the reclaim map together with its original report.
- `initialize_allocator` consumes that evidence, claims the existing
  one-shot `PhysicalMemoryDomainOwner`, and constructs the initial
  reservation-aware `PhysicalFrameAllocator` over the existing BSS free-storage
  workspace. It returns the live allocator and a typed PMM report.

CI #218 accepted the exact source commit
`12202945f9c0137e50004c5bcc29356114d3bcf0`
(`Format PMM preparation conditions`). The complete workflow passed in 2m 24s:
139 Python repository regressions; 88 host memory-core tests plus one
compile-fail documentation test; 33 hosted-platform tests; 86 dependency
packages with zero license-policy failures; strict Rustfmt; freestanding
memory-core checks; both Clippy jobs; Kernel build; ELF/W^X and Buddy BSS
alignment audits; ISO generation; and all nine QEMU profiles.

All nine QEMU profiles exited successfully and contain the final Stack
watermark PASS marker with no `[FAIL]` marker. Final Stack headroom ranged from
48,184 to 49,448 bytes, above the 16 KiB engineering target in every profile.
The 64 KiB Bootstrap Stack and 256-byte canary are unchanged.

The `[RECLAIM]` report remains before the exclusive domain claim, and the
`[PMM]` report remains after successful allocator construction. Original error
contexts and debug markers remain fail-closed. Restored-PMM construction used
by later Buddy rehearsal and final capacity fallback remains in the
orchestrator. K-04C1 did not change Buddy planning, exclusive zone claims,
prepared-batch construction, ownership commit, page tables, Workspace
capacities or Stack size.

### Accepted K-04C2 — Buddy zone planning and metadata preflight (CI #223)

`src/boot/orchestrator/buddy_planning.rs` owns the read-only PMM-derived
`MemoryMapZonePlanner::summarize` operation, PMM/zone inventory parity checks,
claim-word calculation and complete fixed-workspace metadata preflight.

`BuddyPlanningEvidence` carries the validated zone summary, required claim
words and raw metadata byte budget. The phase borrows the active PMM and
existing reservation registry read-only. It does not allocate, construct Buddy,
issue exclusive claims, detach the physical-memory domain or change fixed BSS
workspace capacities.

The orchestrator retains the original `[BUDDY-PLAN]` and `[BUDDY-METADATA]`
diagnostic order, failure contexts and debug markers.

### Accepted K-04C3 — Reversible Buddy rehearsal (CI #223)

`src/boot/orchestrator/buddy_rehearsal.rs` owns the temporary transition from
the quiescent PMM into the physical-memory handoff domain, source-derived plan
regeneration/validation, exclusive zone-plan claims, duplicate-claim rejection,
all-zone prepared-batch preflight, claim cleanup, domain restoration and exact
PMM reconstruction over the distinct restored-PMM BSS workspace.

`BuddyRehearsalEvidence` returns the restored allocator, validated handoff
summary, plan count, reservation count and typed batch outcome. Only
`WorkspaceCapacity` is a supported batch-preflight skip; other failures remain
fail-closed after PMM reconstruction. The phase does not commit Buddy ownership
or move the later final ownership-commit point.

The complete `prepare_buddy_batch_preflight(..., false)` path validates the
whole prepared set before releasing all temporary claims. The final
`prepare_buddy_batch_preflight(..., true)` and one-way Buddy ownership commit
remain in the orchestrator.

### Integrated acceptance — exact-commit CI #223

The cumulative source at commit
`98d3ece8698d10ffd1974ca984f4a0846a5a701c` passed GitHub Actions #223 in
2 minutes. CI passed 158 Python repository regressions, 88 host memory-core
tests plus one compile-fail documentation test, 33 hosted-platform tests,
86 dependency packages with zero license-policy failures, strict Rustfmt,
freestanding memory-core checks, both Clippy jobs, Kernel build, ELF/W^X and
Buddy BSS alignment audits, ISO generation and all nine QEMU profiles.

All nine QEMU profiles exited successfully. The Debugcon logs contain the
Buddy batch-preflight, reversible-construction and PMM-handoff rehearsal
success markers; normal profiles also prove the final Buddy ownership commit
and runtime allocation/stress tests. The four capacity-fallback profiles
prove the PMM late-quiescence audit with zero allocated frames, exact frame
count parity, cleared claims and disabled interrupts. Final Bootstrap Stack
headroom ranged from 48,616 to 49,784 bytes, above the 16,384-byte engineering
target in every profile.

Clippy and compiler warnings remain non-blocking technical debt: 53 Kernel
warnings, 4 memory-core library warnings, 58 memory-core test-target warnings,
and 2 warnings each in the hosted capabilities and device-protocol crates.
Do not combine broad warning cleanup with the next paging refactor.

### Accepted K-04D1 — detached candidate page-table workspace initialization (CI #226)

`src/boot/orchestrator/candidate_page_table.rs` owns the non-inlined,
explicitly unsafe initialization of the existing BSS-backed 512-frame candidate
table pool, activity bitmap and detached root. The paired workspace size,
alignment, active-HHDM and exclusive-frame preconditions remain explicit.

The accepted integration adds `DetachedPageTable::into_detached_frame_workspaces`,
which consumes the detached hierarchy and returns both its frame-token slice
and activity bitmap. The API is unsafe because the caller must establish that
the root has never been activated and no CPU or external code retains or uses
the hierarchy. It does not require an empty mapping set and does not free
frames. The orchestrator retains frame zeroing, PMM release, bitmap reset and
accounting in the original non-rollback reclamation path.

Exact-commit CI #226 accepted commit
`f410b55fcdec99f65f7db90e61b1a5573fcea563` in 2m 18s. It passed 168 Python
repository regressions, 88 host memory-core tests plus one compile-fail
documentation test, 33 hosted-platform tests, 86 dependency packages with zero
policy failures, strict Rustfmt, freestanding memory-core checks, both Clippy
jobs, Kernel build, ELF/W^X and Buddy BSS alignment audits, ISO creation and
all nine QEMU profiles. Every QEMU profile exited 0. The normal, exception,
IST and four Buddy capacity-fallback profiles completed their expected paths;
CR3 rollback passed its post-resume retention audit; HHDM NX rollback passed
its fault-injected transaction rollback. Final Stack headroom ranged from
48,616 to 49,784 bytes, above the 16,384-byte target in every profile.

The CI Debugcon evidence confirms that the detached table workspace is
reclaimed safely: the non-rollback profiles zeroed and returned all 512 frame
tokens, reset the activity bitmap and preserved PMM accounting. The CR3
rollback profile intentionally retained its candidate frames while the test
root was active, then passed the post-resume retention audit.

CI #224's two stale source-level assertions and CI #225's two stale
`critical_table_frames` references are resolved by the accepted #226 source.
They are historical failures, not open blockers.

### K-04D2 — typed critical mapping inventory (Accepted — CI #228)

The accepted `src/boot/orchestrator/critical_mapping_inventory.rs` phase builds
the bounded `CriticalMapping` inventory from the existing fixed workspace,
validated linker-image layout, active page-table records, BootInfo memory-map
snapshot, descriptor ranges and allocator-workspace ranges.

It preserves the original ordering and role policy: linker image pages,
page-deduplicated runtime sentinels, non-allocatable active page-table HHDM
dependencies, IDT/GDT/TSS, BootInfo snapshot, allocator object and all three
allocator metadata workspaces. The result is borrowed evidence plus the
planned kernel-image page count. Mapping population, HHDM alias-policy audit,
permissions, CR3/TLB, reclamation and allocator ownership remain outside D2.

CI #228 accepted exact commit
`ddf774b8d63179c9e7e84a96d9330f2d8c2bbd03` after 178 Python repository
regressions, 88 host memory-core tests plus one compile-fail documentation test,
33 hosted-platform tests, 86 dependency packages with zero policy failures,
strict Rustfmt, freestanding checks, both Clippy jobs, Kernel build, ELF/W^X,
Buddy 64 KiB alignment, ISO and all nine QEMU profiles. Final Bootstrap Stack
headroom was 48,616–49,784 bytes. The 64 KiB Stack, 256-byte canary, existing
2 KiB hard minimum and 16 KiB engineering target remain satisfied.

The nine QEMU profiles preserved the complete HHDM population and audit,
2 MiB unmap/remap lifecycle, Buddy HHDM admission, candidate-table workspace
reachability, HHDM NX commit/rollback, PMM reclamation, four capacity-fallback
paths and test-only CR3 rollback/retention audit. Production CR3 activation
remains NO-GO.

### Accepted K-04D3 — detached HHDM population and admission (CI #231)

`src/boot/orchestrator/candidate_hhdm.rs` owns the existing detached-HHDM
sequence as one non-inlined typed phase:

- Populate allocatable HHDM ranges in the detached candidate root, retaining
  the existing 2 MiB and 4 KiB mapping policy and reused-page accounting.
- Run the 2 MiB unmap/remap lifecycle probe against the detached root.
- Recompute Buddy-zone admission from the same memory-map and reservation
  sources and compare it with the previously accepted PMM-derived summary.
- Audit every candidate page-table workspace frame through the candidate HHDM,
  including unused reserve frames, for exact physical translation and RW/NX,
  supervisor-only permissions.

The phase borrows the active inspector, detached root, immutable allocatable
memory-region snapshot, original Buddy memory-map/reservation sources, frame
size, zone summary and HHDM offset. It returns the HHDM audit and candidate
table reachability reports as typed evidence.

Exact-commit CI #231 accepted commit
`ff6d7d103142d3b46db93bd5d4e63832c03eb2c7`. The complete workflow passed 189
Python regressions, 88 host memory-core tests plus one compile-fail
documentation test, 33 hosted-platform tests, 86 dependency packages with zero
policy failures, strict Rustfmt, freestanding checks, both Clippy jobs, Kernel
build, ELF/W^X, ISO and all nine QEMU profiles. Final Stack headroom was
48,600–49,784 bytes. All nine profiles reported successful HHDM population,
2 MiB lifecycle, complete HHDM audit, Buddy HHDM admission and candidate-table
HHDM audit.

K-04D3 does not activate the candidate root, write CR3, invalidate TLBs, change
the active page table, claim Buddy zones, commit allocator ownership, reclaim
frames or introduce heap allocation. The HHDM alias-policy audit remains
before this phase. Production CR3 activation remains NO-GO.

### Accepted K-04D4 — read-only activation readiness (CI #242)

Exact-commit CI #242 accepted source commit
`eb7ec8ed4101945cfc195fbbf256cf6baf51a504` (run `48826805732`). The phase
extracts the existing activation-readiness audit into
`src/boot/orchestrator/activation_readiness.rs`. Its typed inputs borrow the
active page-table inspector, detached candidate root, critical mapping
inventory and active page-table records, while carrying the previously
validated CPU, descriptor, TSS, HHDM and candidate-table evidence.

The non-inlined phase re-captures CPU and descriptor state, validates the
bootstrap Stack range and transition headroom, checks candidate preservation of
the Stack/IDT/GDT, audits the active ring-0 long-mode code descriptor and
exception/IST path, verifies candidate and rollback-root HHDM reachability, and
checks allocator mapping dependencies. It returns typed readiness evidence
and retains the explicit expected NO-GO rule: exactly one blocker,
`RollbackMechanismNotVerified`.

CI #242 passed 256 Python repository regressions, 88 host memory-core tests
plus one compile-fail Doc Test, 33 hosted-platform tests, dependency governance
for 86 packages with zero policy failures, strict Rustfmt, freestanding checks,
both Clippy jobs, Kernel build, ELF/W^X, ISO and all nine QEMU profiles. The
orchestrator retains the original serial/debug diagnostics and
`post_activation_readiness` Stack checkpoint. The phase does not write CR3,
invalidate TLBs, activate the candidate root, change page permissions, commit
Buddy ownership or reclaim frames. Production CR3 activation remains NO-GO.

### K-04 sequence and current acceptance

1. **K-04D1–K-04D4:** accepted by exact-commit CI #226, #228, #231 and #242.
2. **K-04D5 — Detached lifecycle and NX transaction:** accepted at exact
   commit `0bd2b5fae3ba553b0b00ebabc803e905470a07f1`, CI Run `49020361480`.
3. **K-04E1 — Typed final handoff preflight:** accepted at exact commit
   `49d77ee7ea1101d40dbfba8665e2a8e073717e26`, CI Run `49028232128`.
4. **K-04E2 — One-way Buddy commit and post-commit runtime probes:** accepted
   at exact commit `e0dcf99cfa87fe8e7980e364528ba03291d10fe7`, CI Run
   `49066270803`.
5. **K-04E3 — Capacity-only PMM reconstruction and fallback:** accepted at
   exact commit `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`, CI Run
   `49092878594`. All four capacity-fallback profiles restored PMM and passed
   real allocation/release probes.
6. **K-04F1 — Final Stack watermark and terminal dispatch:** accepted at exact
   commit `f74fa73b8d601031d04470b73022cfba5b9f294c`, CI Run `49106054451`.
   All nine QEMU profiles passed; maximum observed Stack high-water was
   16,248 bytes and minimum headroom was 49,032 bytes.
7. **K-04F2 — Test-only CR3 rollback and post-resume retention audit:** accepted
   at exact commit `d8ca3377e953639b5480c11596c438aa84432b6a`, CI Run
   `49119570605`. All nine QEMU profiles passed; the post-resume retention
   audit reported `failure_mask=0`; production CR3 remains NO-GO.
8. **K-04F3 — Post-resume retention-audit extraction:** accepted by exact-commit
   CI Run `49147003699`, commit `74d9eb8ffcb7497d8f3e4f59b3454fb0b4a81341`.
   The read-only inspector path passed the CR3 rollback feature build and all
   nine QEMU profiles with `failure_mask=0`; production CR3 remains NO-GO.

K-04E3 separates consuming and dropping the claim set from the post-drop
atomic-word audit, ending the exclusive borrow before the independent audit.
Only then is the still-untransferred domain consumed for PMM reconstruction.
Run `49092878594` verified the four fallback profiles, all nine QEMU profiles,
and the exact-commit Kernel build. Production CR3 activation remains NO-GO.

## 6. Project completion boundary

ZyrOS is an experimental x86-64 kernel and hosted-platform foundation, not yet
a general-purpose operating system or usable desktop. The kernel has boot,
CPU exception/IST, PMM/Buddy, paging, DMA/shared-frame contracts, tested HHDM
NX rollback, ACPI RSDP/root-table discovery and PMM capacity fallback.
Hardware interrupt controllers/timers, scheduler, processes, user mode,
syscall/IPC, filesystem, networking, native services, Intelligence runtime,
Device Fabric runtime, shell, desktop and applications remain incomplete. See
[PROJECT_COMPLETION.md](PROJECT_COMPLETION.md) for the workstream-by-workstream
assessment and dependency-aware next milestones.

---

## CI #189 diagnosis — early BootInfo Stack watermark failure

Exact-commit CI #189 on `6ef8385` passed repository tests, metadata, hosted
platform lock validation, strict Rustfmt, Clippy, Kernel build, ELF checks and
ISO creation. The first Normal QEMU profile then failed closed at
`boot_info_memory_map_validated`; Exception, IST1, CR3 rollback and HHDM NX
rollback were not run.

The serial log records a 65,536-byte stack, 256-byte canary and 2,048-byte
minimum headroom. At `boot_info_capture_entry`, current depth was 55,304 B and
high-water was 56,736 B (8,544 B headroom). At the failing audit, RSP was
1,832 B above stack start, giving 1,576 B usable headroom after the canary —
472 B below the hard minimum. The canary was not reported corrupted; this is
an insufficient-headroom rejection, not evidence of a canary overwrite.

The failing checkpoint occurs immediately after `LimineMemoryMap::from_handoff`
returns, before HHDM validation, normalized-region copying and ACPI capture.
Therefore the 2,048-byte ACPI root-table catalog is not established as the
cause of this first failure. Do not move ACPI storage based on this run alone.

Source inspection shows that the monolithic `orchestrator::run()` contains
large later-phase locals, including the 512-slot `critical_table_frames` pool
and its activity array, even though those values are first used much later.
This is a plausible contributor to the early function frame, but the log does
not independently quantify each local's stack contribution. The K-02B.2
candidate moves all post-BootInfo orchestration into an `#[inline(never)]`
helper so its large frame is not entered until after BootInfo capture. A new
`post_boot_info_phase_handoff` checkpoint measures the helper after that frame
is established. The 64 KiB stack, 256-byte canary, 2 KiB hard minimum, page
frame capacity, ownership rules, NX and rollback semantics remain unchanged.

Implementation candidate `d523255` is DCO-signed. Local validation: 76 Python
tests passed; project metadata, Python compilation, Bash syntax, workflow YAML
and `git diff --check` passed. Rustfmt, Clippy, Kernel/ELF/ISO and all five QEMU
profiles remain pending exact-commit CI #190. No Stack reduction is claimed yet.

CI #188 on `d70507d` stopped at strict Rustfmt after hosted-platform lockfile
validation. The formatter reported six line-wrapping differences: one in
`src/boot/acpi.rs`, four in `src/boot/info.rs` and one in
`src/boot/orchestrator/mod.rs`. Kernel build, Clippy, ELF/ISO and QEMU were not
run. Commit `8727541` applies exactly those formatter-requested changes; it does
not alter BootInfo/ACPI ownership or boot behavior. CI #189 passed formatting;
its QEMU failure is recorded above and CI #190 is the next runtime acceptance gate.

CI #187 completed in 2m 13s for commit `b3bf598`. It produced a 1.48 MB
bootable ISO, 44.3 KB boot diagnostics archive, 660 KB full-source snapshot
with hosted lockfile, and 6.66 KB platform lock/license report. The recorded
cache state was `non-exact-or-miss` with `Exact cache hit=false`; the report
lists a 57 MB Cargo registry, 21 MB root target and 357 MB `platform/target`
after restore. This single run is not a controlled performance benchmark.

The CI #187 QEMU acceptance matrix reports these 64 KiB bootstrap-stack
measurements (bytes):

| Profile | Pre-reclaim | Pre-CR3 | Final | Final high-water |
|---|---:|---:|---:|---:|
| Normal | 6,200 | 6,200 | 4,408 | 60,872 |
| Exception | 6,200 | 6,200 | 4,408 | 60,872 |
| IST1 | 6,200 | 6,200 | 4,408 | 60,872 |
| CR3 rollback | 8,920 | 8,920 | 7,128 | 58,152 |
| HHDM NX rollback | 6,200 | 6,200 | 4,136 | 61,144 |

All five profiles passed and remain above the 2 KiB hard minimum. The 16 KiB
engineering target remains unmet. Final headroom is 4,136–7,128 bytes, 32 bytes
higher than CI #185 in each profile; this small difference is not treated as
a material optimization.

The CI #185 internal checkpoints confirm that the outer Buddy alias audit no
longer increases high-water: `buddy_run_entry` and
`buddy_alias_audit_complete` both retain 6,168 bytes in the three standard
profiles. Entering the NX commit frame reduces headroom to 5,168 bytes. The
Snapshot, TLB-plan, pre-write validation, PTE publication, TLB invalidation and
PTE verification checkpoints remain flat. The post-NX alias audit then adds
792 bytes, leaving 4,376 bytes. In the rollback profile, rollback PTE
validation adds 272 bytes and restored alias-audit verification adds a further
792 bytes, leaving 4,104 bytes.

K-02B.1 is accepted by exact-commit CI #185: the 1,024-byte
`writable_table_frames` scratch array was removed from `audit_physical_aliases`
by reusing the existing alias inventory scan. Duplicate executable leaf-slot
rejection, unique table-frame counting, writable supervisor HHDM validation,
128-record capacity and fail-closed behavior remain intact. The measured
headroom gain is 1,056 bytes, not an assumed one-to-one 1,024-byte reduction.

K-02A.6 is accepted by exact-commit CI #187. In the standard profiles,
`post_cpu_init` reports 9,728 B headroom; `post_boot_info_capture` reports
7,896 B, an 1,832-byte high-water increase. Page-table inspector,
descriptor-table setup and kernel-image audit checkpoints remain at 7,896 B.
The pre-reclaim checkpoint falls to 6,200 B, a further 1,696-byte increase
after kernel-image audit. The CR3 rollback profile has the same deltas with a
2,720-byte higher baseline.

Source inspection identifies a strong but unproven boot-info candidate:
`AcpiRootTableSnapshot` embeds `[u64; 256]` (2,048 bytes), and
`BootInfoSnapshot` retains `AcpiDiscovery` by value. Do not move this storage
or alter its ownership until the new ACPI sub-phase checkpoints confirm where
the watermark rises. The 1,696-byte post-image-audit interval also needs
phase-local checkpoints before any refactor.

K-02A.7's telemetry reached the first BootInfo memory-map checkpoint in CI #189
and correctly rejected the 1,576 B headroom value. The next candidate is a
phase-boundary refactor: `run()` now ends its large early frame after BootInfo
capture and calls a non-inlined `run_after_boot_info` helper for the later boot
sequence. The helper emits `post_boot_info_phase_handoff` so CI can compare the
small early frame with the later orchestration frame. ACPI storage is not moved
until a successful run reaches its ACPI checkpoints and measures that interval.

## CI #187 accepted — K-02A.6 early Orchestrator Stack localization

- Commit `b3bf598` passed GitHub Actions #187 in 2m 13s; all five QEMU profiles passed and four artifacts were produced.
- Standard profiles report 9,728 B headroom after CPU initialization, 7,896 B after boot-info capture, 7,896 B after page-table inspector/descriptor/kernel-image audit, and 6,200 B pre-reclaim.
- CR3 rollback reports 12,448 B after CPU initialization, 10,616 B after boot-info capture and 8,920 B pre-reclaim. The same 1,832 B boot-info and 1,696 B post-image-audit increases are present.
- Final headroom is 4,408 B in Normal/Exception/IST1, 7,128 B in CR3 rollback and 4,136 B in HHDM NX rollback.
- The 32 B increase over CI #185 is within run-to-run variation and is not claimed as a new optimization.
- Source inspection finds a 2,048-byte `[u64; 256]` inside `AcpiRootTableSnapshot`, retained by value in `BootInfoSnapshot`. This is a plausible explanation for the 1,832 B boot-info high-water increase, not yet a proven root cause.
- A further 1,696 B is added between `post_kernel_image_audit` and `pre_reclaim`; K-02A.7 adds checkpoints to localize both intervals before any behavior change.

## Unreleased — K-02A.7 CPU, BootInfo and pre-reclaim sub-phase telemetry

- Add internal CPU initialization checkpoints after serial setup, CPU discovery, CPU contract tests and descriptor/IST setup.
- Add BootInfo capture checkpoints around Limine memory-map/HHDM validation, normalized region copy, ACPI root-table capture, response-pointer clearing and snapshot publication.
- Add pre-reclaim checkpoints after active page-table inventory, ownership/HHDM audit, descriptor-state capture, kernel reservation groups, allocator metadata reservations, reservation-coverage audit and reclaim-contract validation.
- Extend the parser and regression tests to require the complete ordered phase sequence.
- This is measurement-only: no Stack size, BSS workspace capacity, ACPI ownership, page-table, NX, PMM or Buddy behavior changes.
- Rustfmt, Clippy, Kernel Build, ELF/ISO and all five QEMU profiles require exact-commit CI #188. No Stack reduction is claimed.

Production CR3 activation remains **NO-GO**; the test-only rollback probe is
not production transition-safety proof. Keep the single-job workflow until
measured stage timings justify a change in job topology.

CI #184 completed in 2m 07s for commit `3c00f1a`. It produced a 1.47 MB
bootable ISO, 43.9 KB boot diagnostics archive, 655 KB full-source snapshot
with hosted lockfile, and 6.66 KB platform lock/license report. The recorded
cache state was `non-exact-or-miss` with `Exact cache hit=false`; the report
lists 57 MB Cargo registry, 21 MB root target, and 357 MB `platform/target`
after restore. This single run is not a controlled performance benchmark.

The CI #184 QEMU acceptance matrix reports these 64 KiB bootstrap-stack
measurements (bytes):

| Profile | Pre-reclaim | Pre-CR3 | Final | Final high-water |
|---|---:|---:|---:|---:|
| Normal | 6,168 | 6,168 | 3,320 | 61,960 |
| Exception | 6,168 | 6,168 | 3,320 | 61,960 |
| IST1 | 6,168 | 6,168 | 3,320 | 61,960 |
| CR3 rollback | 8,888 | 8,888 | 6,040 | 59,240 |
| HHDM NX rollback | 6,168 | 6,168 | 3,048 | 62,232 |

All five profiles passed and remain above the 2 KiB hard minimum. The 16 KiB
engineering target remains unmet. The final headroom is 3,048–6,040 bytes.

The CI #184 internal checkpoints refine the earlier K-02A.4 observation. In
Normal, Exception and IST1, the high-water rises 432 bytes from
`buddy_run_entry` to `buddy_alias_audit_complete`, then another 568 bytes from
`buddy_nx_preflight_complete` to `buddy_nx_commit_entry`. Within the NX commit,
Snapshot collection, TLB-plan construction, pre-write validation, PTE
publication, TLB invalidation and PTE verification do not increase the recorded
high-water. The next increase is 1,848 bytes at
`buddy_nx_commit_alias_audit_complete`. The CR3 rollback profile shows the
same 1,848-byte alias-audit increase. The HHDM NX rollback profile adds 272
bytes at rollback PTE-set validation and then 1,848 bytes at
`buddy_nx_probe_rollback_alias_audit_verified`.

Source inspection of `audit_physical_aliases` identifies a local
`[u64; MAX_PHYSICAL_ALIAS_RECORDS]` array. With 128 records, this reserves
1,024 bytes on the audit stack. The function already scans the complete alias
inventory to reject duplicate executable leaf-table slots. The current K-02B.1
candidate reuses that scan to detect previously validated executable aliases
that reference the same table frame, removing the second scratch array while
preserving duplicate-slot rejection, HHDM writability validation, capacity
bounds and fail-closed behavior. The expected stack benefit is not accepted
until the exact candidate's CI reports the new headroom.

K-02A.5 is accepted by exact-commit CI #184. K-02B is now active, beginning
with the narrowly scoped K-02B.1 alias-audit scratch-buffer removal. The 64 KiB
stack, 512-frame page-table workspace, 128-record alias inventory capacity,
PTE/TLB transaction semantics, ownership rules and production CR3 NO-GO policy
remain unchanged. The local candidate `3099af7` has passed 62 Python tests,
metadata validation, Bash syntax, Python compilation, YAML parsing and Git
whitespace checks. Rustfmt, Clippy, Cargo builds, ELF/ISO and QEMU remain
pending exact-commit CI because those toolchains are not installed in this
editing environment.

Production CR3 activation remains **NO-GO**; the test-only rollback probe is
not production transition-safety proof. Keep the single-job workflow until
measured stage timings justify a change in job topology.

## CI #175 — accepted deterministic QEMU shutdown and Cargo cache

GitHub Actions #175 (`5518319691fe8651b01a402c178f2360d9b676ec`) passed the
complete workflow. The five profiles remain enabled:
- Normal boot reaches `[ OK ] ZyrOS is alive. CPU halted safely.` and
  `[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE`.
- Exception profile dispatches vector 3, reports the exception frame, and
  halts through the expected CPU-exception path.
- IST1 profile reports `vector=3 frame_on_ist1=1` and verifies the dedicated
  IST1 stack switch.
- CR3 rollback restores the old root, resumes through IRETQ, and passes the
  post-resume root/workspace/kernel/stack/PMM retention audit.
- HHDM NX rollback completes the normal boot path after the profile-specific
  rollback checks; the script's full serial/debug-console acceptance remains
  authoritative.

The QEMU runner now requests graceful shutdown through host-side QMP after
observing the profile-specific terminal marker. A marker only triggers
shutdown; it does not replace the acceptance audit. The 30-second watchdog
remains fail-closed. The workflow also restores Cargo registries, Git
dependencies and workspace target directories through a Rust-version- and
lockfile-aware cache.

Subsequent CI #176 upgrades `actions/cache` to v6 and adds cache-state,
directory-size, QEMU profile runtime and overall-duration reporting. The QEMU summary row
placement remains a small follow-up; the successful workflow does not imply
that the generated Markdown tables are grouped as intended.

Parallel job decomposition is deliberately deferred. At 1m 35s, the current
single-job workflow is already short; additional runners, toolchain setup,
artifact transfer and cache duplication may cost more than they save. Use
measured stage timings before changing job topology.

The previous all-profile passing baseline remains GitHub Actions #153
(`f92488b53e6ae694016f3d5a63d529f8b6240402`); CI #152
(`28d1daf118f310ebd8a9751f6d7e1582cdd02d20`) remains part of the accepted
platform/quality-gate history. Those baseline results are retained as historical
evidence and are not presented as validation of the C1.3.17 correction.

CI #155 reached the normal QEMU boot test and produced the 0.0.80 ISO plus boot diagnostics. Limine base revision 5 supplied an RSDP, and the kernel completed its memory and Buddy runtime checks, but B2.0A rejected the selected root-table address because the candidate imposed a 4-byte/8-byte alignment rule not required by the ACPI table format. C1.3.17 removed that alignment assumption. Exact-commit CI #157 then passed the complete workflow and all five QEMU profiles. The Normal profile reports ACPI revision 0, an RSDT at physical address `0x0ffe230e`, and a validated pointer-free RSDP snapshot. The root table contents/checksum are not yet parsed by the accepted baseline.

## CI #171 — all five QEMU profiles passed

GitHub Actions #171 (`c7f18b4420d3045eb1a5de650d7035638ea16bb1`)
completed successfully. Rust formatting, repository metadata, dependency
license audit, memory-core tests, freestanding target check, hosted platform
tests, both Clippy jobs, kernel build, ELF inspection, W^X segment audit,
normal ISO creation, and all five QEMU profiles passed.

The boot diagnostics artifact contains Normal, Exception, IST1, CR3 rollback,
and HHDM NX rollback serial/debug-console logs:
- Normal boot reaches `[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE`.
- Exception profile dispatches vector 3, reports the saved frame, and halts
  through the expected CPU-exception path.
- IST1 profile reports `vector=3 frame_on_ist1=1` and verifies the dedicated
  16 KiB IST1 stack switch.
- CR3 rollback restores the old root after the controlled #UD, resumes through
  IRETQ, and passes the post-resume root/workspace/kernel/stack/PMM retention
  audit. Candidate frames are intentionally retained in this test profile.
- HHDM NX rollback restores all 16 PTEs after failure injection following five
  TLB invalidations, then the normal commit path reports zero executable and
  W+X aliases.

The normal stack watermark remains a risk to address: the 64 KiB bootstrap
stack reports `high_water_bytes=59256`, `headroom_bytes=6024`, and
`canary_bytes=256`. Production CR3 activation remains **NO-GO** because the
normal boot's readiness decision intentionally has one blocker: the
test-only rollback probe is not production transition-safety proof.

The current candidate moves the kernel lifecycle out of the crate root.
The next structural step is to decompose the large orchestrator into typed
phases. Every extraction must rerun the complete CI profile matrix.

## CI #170 — normal boot complete; feature-gated build follow-up

GitHub Actions #170 (`1d8b261`) passed the ordinary kernel build, ELF
inspection, W^X segment audit, normal ISO creation and the Normal QEMU boot
path far enough to emit both:
- `[ OK ] ZyrOS is alive. CPU halted safely.`
- `[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE`

The captured Normal QEMU log also reports a 64 KiB bootstrap stack with
`high_water_bytes=59256`, `headroom_bytes=6024`, and `canary_bytes=256`.
The repository's `scripts/test-qemu.sh` normal-profile acceptance checks were
replayed against the exact uploaded serial/debugcon logs and passed when the
expected timeout status was simulated.

The boot-diagnostics artifact contains only `qemu-normal-*` files. It does
not contain exception, IST, CR3 rollback or HHDM NX rollback logs. The
failure is therefore after Normal boot and before the first exception-profile
QEMU diagnostics. The Actions step index places the failure at the first
feature-specific exception-test build boundary. The exact rustc stderr was
not present in the uploaded artifacts.

Source review found two `asm!("int3")` invocations in feature-gated code in
`src/main.rs`, with no `core::arch::asm` import in that module. The candidate
fully qualifies both as `core::arch::asm!` and adds a metadata regression
guard. This is a source-supported likely correction, not yet a confirmed
compiler diagnosis.

The next exact-commit CI run must confirm Rustfmt, the exception-test kernel
build, exception/IST/CR3/HHDM rollback builds and QEMU profiles. Production
CR3 activation remains **NO-GO**.

## CI #168 — x86-64 entry-symbol visibility

GitHub Actions #168 (`de579ce`) successfully ran the one-time Rustfmt
bootstrap and then passed the strict formatting check in both Cargo
workspaces. The source artifact records canonical formatting changes in
`src/boot/capture.rs`, `src/boot/limine.rs`, and `src/boot/workspaces.rs`.
Host tests, project metadata, platform checks, Clippy and the dependency
license audit also passed.

Kernel Build then reported three `E0425` errors because `src/main.rs`
referenced `_start` directly after the assembly declaration had been moved
into the private scope of `arch::x86_64::entry`. The linker symbol exists;
the Rust declaration is simply not accessible from the parent module.

The candidate:
- exposes `kernel_entry_address()` from the owning `entry` module while
  keeping the extern `_start` declaration private;
- replaces all three direct references in `main.rs` with that accessor;
- adds a metadata regression guard for this module boundary;
- commits the three Rustfmt-normalized files and removes the temporary
  formatter bootstrap from CI, retaining the strict `--check` gate.

The editing environment has no Rust toolchain or QEMU. Local Python tests,
metadata, shell syntax, patch applicability, source-manifest hashes and
archive integrity are checked; exact-commit Rustfmt, Clippy, kernel build,
ELF audit and all QEMU profiles remain pending.

## CI #166 Rustfmt and module-registry correction

GitHub Actions #166 (`0966c4a`) failed at `Verify Rust formatting in both
workspaces`. The job page does not expose the detailed per-file rustfmt diff
without an authenticated GitHub session, but the uploaded exact-commit source
shows non-canonical module/import ordering in the newly split boot modules and
duplicate `debugcon` and `entry` declarations in the x86-64 module registry.

The recovery candidate:
- sorts both boot and x86-64 module registries;
- removes the duplicate declarations;
- orders imports in the affected boot files and `main.rs`;
- adds a metadata guard against duplicate or unsorted module declarations.

The duplicate module declarations are a separate latent compile error, not
merely a formatting issue. CI #166 stopped before Build, so no new evidence
about kernel compilation or QEMU boot is available. Exact-commit Rustfmt,
Clippy, Build, ELF and QEMU acceptance remain pending.

## 1.1 Bootstrap-stack QEMU regression — run 48024261458

The Normal QEMU serial log reaches the pre-reclaim bootstrap-stack watermark
audit after the CPU, GDT/IDT/TSS/IST1, ACPI root catalog, kernel-image mapping,
reservation, and bootloader-reclaim checks pass. The new numeric diagnostics
prove that the active RSP has crossed the lower stack bound:

- RSP: `0xffffffff80247e38`
- Stack start: `0xffffffff80249000`
- Stack end: `0xffffffff80259000`
- Distance below stack start: 4,552 bytes
- Depth from stack top: 70,088 bytes, versus a 65,536-byte stack

This is an actual stack-frame exhaustion condition, not a linker-boundary
mismatch. The 64 KiB stack remains unchanged.

The CI #165 candidate moves the two 640-word PMM workspaces, the 128-entry
active page-table inventory, and the 1024-word critical-page workspace into
dedicated writable kernel-image BSS sections. PMM workspaces are explicitly
audited as supervisor RW/NX objects in the writable image segment; the
existing whole-image audit covers all new BSS storage. The bootstrap stack
watermark and canary checks remain fail-closed. Exact-commit Rustfmt, kernel
build, and QEMU validation are pending.

## 1.2 Boot modularization candidate

The latest CI #165 run stopped at strict Rust formatting before the kernel build
and QEMU stages. It therefore provides no new evidence about the BSS workspace
move. The current source candidate is based on the exact #165 artifact and
organizes the entry trampoline, debug console, Limine revision request, boot
workspaces, CPU/descriptor bring-up, boot-info/ACPI capture, reservation
translation, Buddy preflight, and activation checks into dedicated modules.

The candidate deliberately keeps `zyros_kernel_main` as the orchestrator for
now. The next refactor should introduce typed phase-state structures around
memory inventory/reclaim, PMM ownership, detached page-table construction, and
CR3 activation. No phase is to be extracted until its inputs, borrowed storage,
ownership transitions, failure behavior, and rollback obligations are explicit.

The local editing environment has no Rust toolchain or QEMU. Python repository
tests, metadata checks, shell syntax, source-manifest integrity, and patch
applicability can be checked locally; exact-commit Rustfmt, Clippy, kernel
build, ELF audit, and all QEMU profiles remain CI acceptance requirements.

## 2. Resolution of CI #142

CI #142 (`7dbbc59905425c8023a5eddeacb41aae2714578e`) built the kernel and passed Normal, Exception and IST1, but failed the dedicated post-`IRETQ` retention audit:

```text
failure_mask=0x0000000000000014
kernel_translation=0
stack_translation=0
```

Root identity, workspace integrity, stack range, PMM accounting, Buddy claims and interrupt-state checks passed. The candidate walker rejected the hardware-managed Accessed bit on intermediate page-table entries after the candidate root had been loaded into CR3.

CI #143 validates the narrow correction: the walker ignores only the architectural Accessed bit when validating intermediate entries. It continues to reject unrelated flags, including User, NX, Huge, cache-control, Dirty, Global and software-available bits. The boot contract test for this policy passed, and the full exact-commit CI passed.

## 3. Post-IRETQ retention audit — CI #143

The dedicated CR3 rollback profile now reports:

```text
[CR3-POST-RESUME-CHECKS]
root=1
workspace=1
kernel_translation=1
stack_in_range=1
stack_translation=1
pmm=1
failure_mask=0x0000000000000000
```

### Root and workspace

- Candidate root: `0x0000000000012000`.
- Restored active/old root: `0x000000000ff7e000`.
- Candidate root remains distinct; root slot and raw CR3 checks passed.
- Workspace capacity: 512 frame slots; 10 used; 502 available.
- Mapping count: 1516; all 512 frame addresses were unique and aligned.

### Kernel mapping

- Kernel VA: `0xffffffff80000000`.
- Candidate and active physical address: `0x000000000fc80000`.
- Page size: 4096 bytes.
- Effective permissions: read-only, executable, supervisor.
- Candidate and active translation checks passed.

### Resumed stack mapping

- Post-resume RSP: `0xffffffff8023e220`.
- Bootstrap stack range: `0xffffffff80239000..0xffffffff80249000`.
- Candidate and active physical address for RSP: `0x000000000febe220`.
- Page size: 4096 bytes.
- Effective permissions: writable, NX, supervisor.
- Range, translation and permission checks passed.

### PMM retention

```text
[CR3-POST-RESUME-PMM]
consistent=1
allocated=512
expected_allocated=512
total=64795
expected_total=64795
issued=517
reusable=5
never_issued=64278
claims_clear=1
interrupts_disabled=1
verified=1
```

The 512 candidate page-table frames remain retained. `quiescence=deferred` is intentional: this test does not authorize candidate-frame reclamation.

## 4. HHDM NX transaction evidence

The dedicated rollback profile injected a failure after five local TLB invalidations, restored all 16 PTEs, executed 16 rollback invalidations, and verified the original alias inventory. It then repeated the NX transaction successfully.

The post-commit audit reported zero executable aliases and zero W+X aliases in the reserved 16-page test zone. This is bounded test-zone evidence, not a claim of whole-system W^X compliance.

## 5. Production activation boundary

The boot-time readiness record continues to report:

```text
[ACTIVATION-READINESS]
decision=NO-GO
blockers=1
passed_checks=20
rollback_mechanism_verified=0
```

This is deliberately separate from the later test-only CR3 rollback probe. The probe demonstrates a controlled rollback and `IRETQ` continuation in its dedicated QEMU profile; it does not set production activation evidence or prove SMP TLB shootdown, interrupt-controller integration, scheduler safety, device quiescence, or safe reclamation.

Production CR3 activation must remain disabled until those requirements have independent designs, implementation and exact-commit acceptance tests.

## 6. Implemented foundations

| Area | Current state |
|---|---|
| Boot | Limine-based x86-64 entry, validated boot responses, owned boot snapshot and bootstrap stack |
| CPU | CPUID identity, feature and topology discovery |
| Exceptions | CPU exception IDT for vectors 0–31, serial diagnostics and controlled exception tests; no general IRQ dispatch |
| Descriptor tables | Kernel-owned GDT, TSS and dedicated Double Fault IST1 |
| Physical memory | Reservation-aware PMM, ownership tokens, explicit zeroing and reuse |
| Buddy allocator | Multi-zone planning, ownership transfer, bounded allocation/free and stress tests |
| Virtual memory | Active page-table inspection and detached construction, mapping, protection, guard and teardown contracts |
| HHDM hardening | Reserved-zone physical alias inventory, transactional NX update and injected rollback test |
| CR3 | Test-only candidate-root switch, controlled `#UD`, old-root restoration, `IRETQ` continuation and post-resume retention audit |
| Hosted platform | Capability, device-protocol, intelligence-profile and model-routing contracts |

These are bounded implementations and test results, not evidence of a complete general-purpose operating system.

## 7. Not implemented or not production-ready

- Production Address Space activation and teardown
- SMP, AP startup, remote TLB shootdown and per-CPU state
- Hardware interrupt controller and production timer subsystem
- General kernel heap service
- Kernel threads, scheduler and process lifecycle
- User mode, privilege separation and system-call ABI
- Production IPC
- PCI/device discovery and a general driver framework
- Persistent filesystem, block storage and networking stack
- Graphics, desktop shell and native application runtime
- Intelligence Core runtime, durable memory/context, planner and Agent execution
- Canonical Node/Device Model crate, production Device Registry and Managed Agent
- Device Fabric discovery, production transport, persistent replay protection and distributed execution

## 8. Repository and platform hygiene

The C1.3.8 baseline establishes a canonical documentation set, dual MIT OR Apache-2.0 licensing for project-authored materials, RHELMA provenance notice, SPDX identifiers, consistent Cargo license metadata, editor/line-ending rules, and removal of generated per-run guides and duplicate notices.

The following repository-level items remain open before calling the repository fully release-ready:

1. **Resolved in source baseline `cc241d9`:** both `Cargo.lock` and `platform/Cargo.lock` are tracked by Git. The workflow validates hosted platform metadata, tests and Clippy with `--locked`; exact-commit CI #176 passed.
2. Complete a vulnerability/advisory review of the locked transitive dependency set before distribution. The SPDX policy audit itself passed for all 86 packages with zero policy failures in CI #152.
3. Review the Clippy warning baseline; both Clippy commands passed, but warnings are not yet denied with `-D warnings`.
4. Define a supported hardware matrix, release-tag policy, artifact-signing process and reproducible release procedure.

The root Kernel workspace and hosted `platform/` workspace each have a tracked `Cargo.lock` and are validated independently with `--locked`. The hosted workspace is not a Kernel dependency. CI #176 produced the full-source artifact with the hosted lockfile and the platform lock/license report.

## 9. Historical repository metadata-checker regression — run 47821744693

A failed validation on commit `54d60dedadef0e2914e695bb0d32fccbeb7132ff` stopped in `scripts/check-project-metadata.py` with:

```text
metadata check: generated/local directory must not be committed: .git
```

The checker used `ROOT.rglob("*")`, so it traversed Git's private administrative directory even though `.git` is not a tracked project path. The workflow stopped before host tests, freestanding compilation, ELF validation, ISO generation or QEMU. No Kernel or CR3 regression can be inferred from this run.

The C1.3.10 correction obtains the source inventory from `git ls-files --cached -z` when running in the repository root. This checks staged/tracked paths only, excludes Git's internal metadata by construction, and still detects tracked generated paths such as `build/` or `target/`. Source-only ZIPs use a filesystem fallback that prunes known local/generated directories. Dedicated regression tests cover both behaviors and run before the metadata checker in CI.

CI #147 on `9050443` accepted the metadata-checker correction and completed the full build and QEMU matrix. The checker now uses the Git index in a checkout, excludes `.git` by construction, and retains regression coverage for tracked generated artifacts and source-ZIP fallback.

## 10. C1.3.11 repository and commercial governance work

The next source candidate keeps the existing `MIT OR Apache-2.0` dual license.
Both options permit commercial use, modification, redistribution and sale,
subject to notice conditions. The license is non-exclusive: third parties may
also commercialize covered code. A draft CLA is included only to preserve a
future relicensing option for contributions; it is not active until the
rights-holder identity and legal process are finalized.

C1.3.11 adds a fail-closed SPDX dependency-license audit, a platform lockfile
bootstrap-and-upload step, formatting checks, and Clippy baseline runs. These
new checks await exact-commit CI. `platform/Cargo.lock` is still not committed;
CI will generate and upload it for review. The repository must not be called
fully reproducible until the reviewed lockfile is committed.

## 11. Release status

- Package version `0.0.80` is experimental; no stable release is declared.
- No desktop, mobile, server or production device-fabric readiness claim is made.
- AI/Agent components do not receive privileged Kernel authority.
- Production CR3 activation remains `NO-GO`.


## C1.3.12 — CI formatting and license-audit diagnostics

CI #148 (commit `405223a48cc2844680332948c541d76a32d74674`) generated the hosted
platform lockfile and source snapshot, but the workflow failed before a
dependency-license report was uploaded. The available artifact does not contain
the failing job's console log, so it does not prove whether the combined
formatting gate or the license-audit command was the first failing command.

The C1.3.12 recovery separates those gates. It performs a one-time rustfmt
bootstrap for both independent Cargo workspaces, verifies the formatted result,
and packages the formatted working tree. The license auditor now writes a
durable report before invoking Cargo and records per-workspace metadata errors,
so a future failure cannot silently omit its diagnostic report.

The formatting bootstrap is temporary: after the formatted full-source artifact
is committed back to the repository, switch the workflow to the script's
`--check` mode so future commits are rejected if they are not rustfmt-clean.
No Kernel runtime behavior or Production CR3 readiness decision is changed.


## 12. CI #149 dependency-license audit failure

CI #149 (`e0a108caf55a884cb4606284c944b810e14a5989`) generated
`platform/Cargo.lock` and the full-source artifact after the Rustfmt bootstrap.
It then stopped at the dependency-license audit before host tests, freestanding
compilation, ELF inspection, ISO generation or QEMU.

The report inspected 86 packages and recorded exactly two policy failures:
`curve25519-dalek-derive` 0.1.1 and `version_check` 0.9.5, both declaring the
legacy non-SPDX Cargo string `MIT/Apache-2.0`. Exact-version upstream evidence
identifies both `LICENSE-MIT` and `LICENSE-APACHE` for these packages.

C1.3.13 adds exact overrides bound to package name, version, crates.io source,
original declaration and Cargo.lock checksum. It does not globally normalize
slash syntax; any mismatch remains denied. The corresponding audit tests and
strict Rustfmt check await exact-commit CI. The Kernel build and QEMU status
must not be inferred from CI #149.


## 13. C1.3.13 dependency-license review — accepted by CI #152

The exact overrides for `curve25519-dalek-derive` 0.1.1 and `version_check`
0.9.5 remain bound to package name, version, crates.io source, original
`MIT/Apache-2.0` declaration and Cargo.lock checksum. The generic SPDX parser
does not accept slash syntax globally.

CI #152 inspected 86 resolved packages and reported zero policy failures.
Both exact legacy overrides matched their lockfile checksums and the report
retained the upstream license-file evidence. ADR-033 is accepted for this
exact locked dependency set; any version, source, declaration or checksum
change requires renewed review. This is not a relicensing of upstream crates.

## 14. C1.3.14 physical-frame allocator Clippy fix — accepted by CI #152

CI #151 (`d0a5b04ee6ae5fc610d77fd90e02f8dc2d9d1028`) passed repository
metadata/whitespace checks, formatting, dependency-license audit, host memory
tests, freestanding memory checks and Hosted Platform tests, then failed at
`clippy::never_loop` in `crates/zyros-memory-core/src/frame.rs`.

The correction replaces the inner non-iterating `while candidate < end` with
one call to `skip_reserved_candidate` followed by `if candidate < end`. The
outer memory-region loop, checked arithmetic, allocator counter ordering and
region advancement remain intact. The reservation integration test asserts
that the reserved `0x4000` frame is skipped and `0x5000` is issued next.

**Accepted by exact-commit GitHub Actions #152** on
`28d1daf118f310ebd8a9751f6d7e1582cdd02d20`. Both Clippy commands, both
workspace formatting checks, host/freestanding/platform checks, Kernel build,
ELF validation, ISO creation and all five QEMU profiles passed.

The CR3 test profile reports:
- `root=1`, `workspace=1`, `kernel_translation=1`,
  `stack_in_range=1`, `stack_translation=1`, `pmm=1`;
- `failure_mask=0x0000000000000000`;
- 512 candidate frames retained, with 10 used and 502 available;
- the old CR3 restored and the candidate root retained for audit.

The HHDM NX rollback profile reports 16 PTEs published, fault injection after
five TLB invalidations, all 16 PTEs restored, 16 rollback invalidations and a
restored alias audit.

The normal boot still deliberately reports `decision=NO-GO` because it did not
execute the test-only rollback probe. Production CR3 activation, ordinary
interrupt enablement, SMP and scheduling remain disabled/unimplemented.

## 15. B2 interrupt-controller and timer design boundary

The current kernel installs CPU exception gates for vectors 0–31 only. It has
no general IRQ dispatcher, Local APIC/IOAPIC driver or production timer.
CI #152's QEMU CPU reports `apic=1`, `x2apic=0`, `tsc_deadline=0` and
`invariant_tsc=0`. The current HHDM top is `0x40000000`; the conventional
xAPIC MMIO region is outside that range and must not be assumed mapped.

The detached page-table builder explicitly says its borrowed mapping APIs do
not preserve PAT/PCD/PWT and must not be used for MMIO. The kernel also lacks a
validated RSDP/MADT snapshot. Therefore B2 must begin with ACPI discovery and
audited Uncacheable MMIO mapping, then xAPIC/IOAPIC setup and a bounded
test-only timer interrupt. See proposed ADR-034. Normal boot must keep IF
disabled until that work has its own acceptance evidence.


## 16. B2.0A ACPI RSDP discovery — C1.3.16 / C1.3.17 correction

C1.3.16 added a read-only Limine RSDP request. It converts the base-revision-4+
HHDM virtual address to a physical address, validates the RSDP signature,
checksums, revision and length, verifies the RSDP and selected root-table header
ranges against ACPI-reclaimable, ACPI-NVS or reserved-mapped memory, and stores
only scalar values in `BootInfoSnapshot`. The Limine response pointer is
cleared with the existing memory-map and HHDM response pointers.

CI #155 confirmed that the RSDP response is present under Limine base revision
5. The candidate then rejected the root-table address because it required
4-byte RSDT or 8-byte XSDT alignment. That alignment assumption is not part of
the ACPI root-table pointer contract. C1.3.17 removes the alignment check and
adds a regression case for an unaligned XSDT address. The complete 36-byte
header must still be covered by an ACPI-mapped region, with overflow-safe range
validation.

The boot path treats missing or malformed ACPI as an explicit unavailable
state; it does not halt the memory-only kernel. This stage still does not parse
XSDT/RSDT contents, MADT or FADT, inspect PAT, map MMIO, touch APIC registers
or enable interrupts.

**Accepted by exact-commit CI #157** on
`43679d16e90dd195226d8db9395ed06dd918238e`. Rustfmt, both Clippy jobs,
host/freestanding/platform checks, Kernel/ELF/ISO, and all five QEMU profiles
passed. The Normal profile emitted `ZYROS_ACPI_RSDP_PARSER_TEST_PASSED` and
`ZYROS_ACPI_RSDP_SNAPSHOT_VALIDATED`; its selected RSDT physical address is
`0x0ffe230e`, which is intentionally not naturally aligned. ACPI absence
remains non-fatal and APIC/IRQ setup remains disabled.

## 17. B2.0B.1 bounded RSDT/XSDT parser — C1.3.18 accepted

The accepted implementation extends the RSDP handoff boundary without enabling
hardware. It reads the selected root table through the Limine HHDM as a byte
slice, after checked HHDM arithmetic and complete-range coverage by
ACPI-reclaimable, ACPI-NVS or reserved-mapped memory.

The parser validates:
- `RSDT`/`XSDT` signature against the selected root kind;
- the 36-byte minimum header, declared length and a 256-entry capacity bound;
- the entry-array width (4 bytes for RSDT, 8 bytes for XSDT);
- the whole-table checksum and nonzero physical entry addresses;
- unaligned root and child table addresses without creating aligned firmware
  references.

Only a bounded array of physical table addresses and scalar root-header facts
is copied into the ZyrOS-owned snapshot. The large catalog is exposed through
borrowed accessors rather than copied out of `BootInfoSnapshot`, and the parser
requires the input byte slice to match the declared SDT length exactly. The
parser does not dereference child
tables, parse MADT/FADT, map MMIO, touch APIC registers or enable interrupts.
The QEMU acceptance script now requires the synthetic root-parser marker on
every profile and the real root-table snapshot on the Normal profile.

**Accepted by exact-commit CI #176** on commit
`cc241d9056dfd7dbebe5602525cdff389ad701cc`. Rustfmt, Clippy, host and
freestanding checks, Kernel/ELF/ISO and all five QEMU profiles passed. The
Normal profile reported `ZYROS_ACPI_ROOT_TABLE_SNAPSHOT_VALIDATED` with a valid
RSDT/XSDT signature, length, entry count and checksum. This describes the
accepted B2.0B.1 baseline only. The current B2.0B.2 candidate adds separate
`acpi::sdt`, `acpi::madt` and `acpi::fadt` parser modules plus a dedicated BSS
snapshot workspace; it is not accepted until exact-commit CI passes.

## 18. K-02A.6 early Orchestrator Stack localization — CI #186 recovery and CI #187 acceptance

Commit `020bed1` triggered GitHub Actions #186. The 65 Python regression tests,
project metadata/whitespace checks, host-tool installation, Rust toolchain
installation and hosted-platform lockfile validation completed before strict
Rustfmt rejected two line-wrapping differences in
`src/boot/orchestrator/mod.rs`. Commit `d7057a5` corrected those exact
formatting differences; it changed no boot behavior, checkpoint order, Stack
accounting, workspace, page-table, NX, TLB or ownership contract.

The corrected candidate passed exact-commit CI #187 on `b3bf598` in 2m 13s.
Rustfmt, Clippy, Kernel/ELF/ISO build and all five QEMU profiles passed. The
first early checkpoint reports 9,728 B headroom in the standard profiles;
boot-info capture lowers this to 7,896 B. Page-table inspector, descriptor
setup and kernel-image audit do not add further high-water in the current
checkpoint set. The pre-reclaim checkpoint is 6,200 B. The same 1,832 B and
1,696 B increases are present in CR3 rollback, with a 2,720 B higher baseline.
K-02A.6 is accepted as a diagnostic milestone; it does not reduce Stack usage.

The `cargo metadata unavailable` text in the CI #186 log is emitted by the
intentional unit test `test_main_writes_report_when_metadata_fails`; it is not
the workflow failure. The dedicated hosted-platform lockfile validation step
completed and the workflow advanced to Rustfmt.

## 19. CI #190 stack-frame diagnosis and K-02B.3 candidate

Exact-commit CI #190 on `6e30853` completed Rust formatting, Clippy,
freestanding/platform checks, Kernel/ELF inspection and ISO creation. The first
Normal QEMU profile then halted at the fail-closed bootstrap Stack watermark
audit immediately after `memory::reclaim::test_bootloader_reclaim_contract()`.
The host-side 30-second wrapper subsequently terminated QEMU with exit 124; the
serial/debugcon evidence identifies a guest watermark failure, not a QEMU
transport hang or an unexplained CPU deadlock. The other four profiles were
not run.

The uploaded serial log gives the following exact checkpoints:

- `post_boot_info_capture`: high-water 17,848 B; headroom 47,432 B.
- `post_boot_info_phase_handoff`: current depth 60,664 B; high-water 60,688 B;
  headroom 4,592 B.
- `post_descriptor_tables_init`: high-water 60,960 B; headroom 4,320 B.
- `post_kernel_image_audit`: high-water 61,096 B; headroom 4,184 B.
- The synthetic bootloader-reclaim contract test reports success. The following
  `post_reclaim_contract` watermark audit fails the 2,048 B minimum.

The phase split introduced by `d523255` successfully keeps the large
post-BootInfo frame out of the earlier Limine-capture phase, but it does not
reduce the later frame's size: entering `run_after_boot_info()` moves RSP from
7,336 B current depth after BootInfo to 60,664 B. The split is therefore a
phase-ordering boundary, not yet a Stack-footprint optimization. CI #190 does
not print the exact failing high-water value after the reclaim test, so no
exact post-test headroom is inferred here.

The next candidate moves the 512-slot critical page-table frame-token pool and
its activity bitmap from local arrays into the existing one-shot BSS
`BootWorkspaces` inventory. The token backing is raw aligned `MaybeUninit<u64>`
storage; the typed `Option<PhysicalFrame<'allocator>>` view is created only
when the PMM exists and is tied to that allocator lifetime. This avoids
extending ownership-token lifetimes to `'static`. The BSS pages remain covered
by the existing kernel-image reservation audit. A new checkpoint immediately
before the synthetic reclaim contract test brackets its additional Stack use.

This is a candidate implementation only. Python source/regression tests pass,
but Rustfmt, Clippy, Kernel build, ELF/ISO and all five QEMU profiles must pass
on the exact next commit before this change is accepted. The 16 KiB engineering
target remains separate from the 2 KiB hard minimum.
