# ZyrOS implementation and commit plan

This document defines the proposed commit boundaries for the next engineering
stages. It is a planning artifact, not evidence that any listed change has been
implemented or accepted. Each commit must be signed off with `git commit -s`
under the repository DCO and validated on its exact pushed commit.

## Commit rules

- One commit should represent one coherent behavior or architecture change.
- Do not combine Kernel behavior changes with hosted Device Fabric or AI work.
- Keep `platform/` independent from the freestanding Kernel workspace.
- Add focused tests and failure-path evidence with the implementation.
- Update `STATUS.md`, `ROADMAP.md`, the relevant ADR and `CHANGELOG.md` when
  implementation state or an accepted boundary changes.
- A commit subject is a proposed Conventional Commit title. The body below is
  the suggested commit body; adapt only when the final diff requires it.
- Do not call a stage accepted until the exact-commit CI and its required
  runtime/diagnostic evidence pass.

## Architecture baseline

### ARCH-00 — Product and Device Model documentation

**Proposed subject**

```text
docs(architecture): define product vision and device model boundaries
```

**Suggested body**

```text
Define ZyrOS product scope and non-goals independently from implementation
status. Specify the proposed Node/Device ownership model, orthogonal execution
and deployment dimensions, identity and trust separation, capability
boundaries, independent health/availability/trust/lifecycle states, and
schema-evolution rules. Add ADR-036 and align the architecture, security,
roadmap, status, and documentation index. No Kernel or runtime behavior changes.
```

**Primary files**: `docs/PRODUCT_VISION.md`, `docs/DEVICE_MODEL.md`,
`docs/ARCHITECTURE.md`, `docs/SECURITY_MODEL.md`, `docs/ROADMAP.md`,
`docs/STATUS.md`, `docs/decisions/ADR-036-device-and-node-resource-model.md`,
`docs/decisions/README.md`, root `README.md`, `CHANGELOG.md`.

**Acceptance**: link/reference checks, metadata checks, review against ADR-014
and all existing hosted crates, explicit Proposed status for ADR-036, and exact-
commit CI. The documentation must not claim a Device Registry, Managed Agent,
remote management or production Fabric exists.

## Cross-cutting resource efficiency

### R-00 — Resource-efficiency principles and security guardrails

**Proposed subject**

```text
docs(architecture): define resource efficiency principles and budgets
```

**Suggested body**

```text
Define resource efficiency as a cross-cutting requirement for the Kernel,
system platform, services, workloads, Intelligence Core and Device Fabric.
Specify measurement-led optimization, adaptive per-device budgets, bounded and
reclaimable resources, resource-aware model placement, and explicit security
and recovery invariants. Add RESOURCE_EFFICIENCY.md and ADR-038; align product,
architecture, development, security, roadmap, status and completion documents.
Do not claim a minimum-RAM target or implement runtime optimizations in this
documentation-only change.
```

**Primary files**: `README.md`, `CHANGELOG.md`, `docs/RESOURCE_EFFICIENCY.md`,
`docs/ARCHITECTURE.md`, `docs/PRODUCT_VISION.md`, `docs/DEVELOPMENT.md`,
`docs/SECURITY_MODEL.md`, `docs/ROADMAP.md`, `docs/STATUS.md`,
`docs/PROJECT_COMPLETION.md`, `docs/IMPLEMENTATION_COMMIT_PLAN.md`,
`docs/RESOURCE_BUDGET_CONTRACT_TEMPLATE.md`,
`docs/decisions/ADR-038-resource-efficiency-and-adaptive-budgets.md`,
`docs/decisions/README.md`.

**Acceptance**: consistent terminology and cross-links; exact CI #231 evidence
recorded without overstating low-memory support; Resource Budget Contracts,
pressure/recovery, fairness, deterministic AI authority boundaries, adaptive
stability and platform-capability distinctions are explicit; Python regressions,
metadata, whitespace and exact-commit CI pass.

### R-01 — Establish the resource-footprint baseline (in progress)

**Proposed subject**

```text
test(perf): measure kernel and boot resource footprint
```

**Scope**

- Record ELF file size, `PT_LOAD` file/memory sizes and section-level
  `.text`, `.rodata`, `.data`, `.bss` and dedicated-stack sizes.
- Attribute large static objects and fixed workspaces by symbol, capacity,
  occupancy and lifetime.
- Report reserved, usable, allocated, free and reclaimable physical memory;
  allocator metadata, page-table frames and Stack high-water separately.
- Establish boot-peak and boot-complete/quiescent memory measurements before
  changing workspace capacities, Stack sizes, allocator layout or page-size
  policy. Report steady-state workload memory only where a sustained runtime
  exists; mark it unavailable for the current boot-only Kernel.
- Keep the current 256 MiB QEMU baseline and add lower-memory profiles only
  after their required reservations and fallback behavior are specified.

**Sub-phases**

- **R-01A — ELF/load-image inventory (accepted by CI #234):** capture exact ELF
  identity, program headers, section sizes, linker map and sorted symbol sizes.
  Reconcile section totals with PT_LOAD file/memory sizes without double-counting.
- **R-01B — Static workspace inventory (accepted by CI #235):** the curated
  23-object registry and CI symbol-accounting check validate exact symbols,
  capacity, alignment and non-overlap. Static capacity remains distinct from
  live occupancy.
- **R-01C — Physical-memory accounting (accepted by CI #236):** consume
  existing normal-QEMU diagnostics and reconcile firmware/bootloader map
  categories, reservation records, PMM frame totals, HHDM coverage, active
  page-table frames, Buddy metadata and committed-zone accounting. Compare
  available runtime requirements with the static workspace registry. The
  host-side collector is published in the resource-footprint artifact.
- **R-01D1 — Cross-profile Bootstrap Stack high-water report (accepted by CI #237):**
  reuse the existing validated Stack watermarks from all nine QEMU profiles;
  report peak high-water, minimum headroom, largest phase increment and
  per-phase observations with exact provenance. Keep static workspace live
  occupancy explicitly unknown; do not infer it from cumulative issued frames.
- **R-01D2A — Cross-profile runtime workspace observations (accepted by CI #243;
  revalidated by Run `49119570605`):** aggregate existing reservation, PMM, Buddy-plan,
  descriptor-preflight, page-table-token, alias-audit and critical-mapping
  diagnostics from all nine QEMU profiles. Preserve lifecycle-specific
  semantics and do not infer temporal allocator peaks from snapshots.
- **R-01D5 — QEMU-only runtime allocator high-water telemetry (accepted):**
  add allocation-free PMM/Buddy counters behind an explicit feature, preserve
  PMM observations across reversible reconstruction, track per-zone and
  aggregate Buddy peaks, and validate all nine QEMU profiles with a fail-closed
  host collector. Exact-commit CI Run `49028232128` accepted the implementation;
  Run `49119570605` revalidated the 517-frame PMM peak, 15-frame / 5-block Buddy
  peak and 58 peak occupied free-block slots. Default production compiles out
  telemetry.
- **R-01E — CI resource report (planned):** publish machine-readable and
  human-readable reports with exact commit, toolchain, build mode, guest RAM,
  profile, units, collection method, cross-checks and known limitations.

**Explicit non-goals**

- Do not change allocator algorithms or capacities.
- Do not resize the Bootstrap or IST stacks.
- Do not change PMM/Buddy ownership, page permissions, HHDM or CR3 behavior.
- Do not claim a minimum-RAM target from the baseline report alone.

**Acceptance**: R-01A through R-01E produce internally consistent reports
whose segment/section/symbol and physical-frame accounting rules are explicit;
ELF file size is not conflated with loaded memory; BSS is not conflated with all
writable segments; workspace capacity is not presented as actual occupancy;
runtime peak is not inferred from QEMU guest capacity; steady-state workload
memory is marked unavailable until a sustained runtime exists; all existing
security and functional gates remain unchanged.

### R-02 — Validate constrained-memory boot and exhaustion behavior (planned)

**Proposed subject**

```text
test(memory): validate constrained-RAM boot and recovery profiles
```

**Scope**

- Add QEMU guest-memory profiles only after the R-01 baseline identifies the
  fixed reservations, firmware/boot requirements and test infrastructure costs.
- Exercise PMM/Buddy admission, metadata-capacity fallback, page-table setup,
  Stack reserves and bounded failure paths at each candidate RAM size.
- Add explicit allocation exhaustion, fragmentation, reservation-pressure and
  reclaim/fallback tests where the current Kernel can meaningfully exercise them.
- Record the smallest fully validated configuration; keep candidate profiles
  separate from supported-device claims until all required workloads pass.

**Explicit non-goals**

- Do not lower safety reserves to make a smaller profile pass.
- Do not alter allocator policy in the same commit that introduces the test
  matrix.
- Do not infer support from a successful boot alone.

**Acceptance**: every profile has exact RAM configuration and diagnostics;
required boot/security/fallback tests pass; failure is bounded and fail-closed;
no minimum-RAM claim is published without complete workload evidence.

### R-03 — Optimize Kernel metadata and paging from measured evidence (planned)

**Proposed subject**

```text
perf(memory): reduce measured kernel metadata and paging overhead
```

**Scope**

- Select one measured dominant contributor from R-01/R-02.
- Compare fixed-capacity, compact and dynamically sized representations where
  appropriate; include alignment, fragmentation, lookup cost and worst-case
  behavior.
- Preserve bounded bootstrap storage, checked arithmetic, explicit ownership,
  zero-before-exposure, PMM fallback and rollback.
- Measure both memory saved and CPU/latency costs on constrained and general
  profiles.

**Explicit non-goals**

- No broad allocator rewrite or multiple simultaneous representation changes.
- No reduction of Stack, emergency or interrupt reserves without separate
  worst-case evidence.
- No weakening of W^X, TLB, alias or reclamation audits.

**Acceptance**: exact before/after measurements; host and freestanding tests;
fault injection and all relevant QEMU profiles; no regression outside the
declared device/workload budget.

### R-04 — Define runtime resource budgets, pressure and fairness (planned)

**Proposed subject**

```text
feat(platform): define hierarchical workload resource budgets
```

**Scope**

- Define versioned contracts for owner, scope, resource dimensions, minimum
  safe working set, target, hard/soft maximum, reserve, enforcement and recovery.
- Add hierarchical quotas and admission control so child workloads and Agents
  cannot bypass parent limits.
- Specify pressure states, ordered reclaim, back-pressure, cancellation,
  suspend/restart and bounded exhaustion errors.
- Add fairness, anti-starvation and trusted priority/deadline rules.

**Dependency**: process/service lifecycle and a local deterministic policy
boundary. Do not claim enforcement until the runtime can enforce and test it.

### R-05 — Add compute, I/O and power efficiency contracts (planned)

**Proposed subject**

```text
feat(platform): add bounded compute and I/O resource policies
```

**Scope**

- Define CPU budgets, fair/weighted scheduling, priority-inversion handling and
  deadline contracts for supported workload classes.
- Bound storage/network queues, retries, buffering and concurrency; specify
  back-pressure and cancellation.
- Measure idle/active power, wakeups, thermal behavior and energy per workload
  where the platform exposes reliable sensors and controls.

**Dependency**: scheduler, storage, network and power-management capabilities.
Do not substitute generic throughput benchmarks for deadline or tail-latency
validation.

### R-06 — Make Intelligence workloads resource-aware (planned)

**Proposed subject**

```text
feat(intelligence): enforce policy-bounded model and agent budgets
```

**Scope**

- Bound model residency, context, retrieval batches, tool output, intermediate
  artifacts and Agent concurrency.
- Let Intelligence propose model/placement/concurrency changes through a
  typed request API; deterministic local policy validates every proposal.
- Apply hysteresis, cooldowns and rate limits; use deterministic fallback when
  telemetry is stale or AI/network services are unavailable.
- Respect data classification, user policy, local quotas and destination-side
  admission for remote/hybrid execution.

**Explicit non-goal**: Intelligence receives no direct Kernel allocator,
page-table, reserve or authorization authority.

### R-07 — Establish cross-device resource validation (planned)

**Proposed subject**

```text
test(platform): benchmark declared device and resource profiles
```

**Scope**

- Maintain separate resource-class and platform-capability matrices.
- Record architecture/ABI, MMU/page-size, CPU topology, IOMMU/DMA, accelerator,
  firmware/boot, storage/network and power/thermal characteristics as relevant.
- Run repeatable RAM, CPU, storage, network, energy and latency workloads.
- Publish only exact device/configuration combinations that pass their
  functional, security, recovery and resource budgets.

**Acceptance**: reproducible artifacts with units, toolchain, device identity,
test conditions and variance; no extrapolation from RAM size alone.

## Kernel foundation

### K-01 — CI telemetry and accepted baseline reconciliation

**Proposed subject**

```text
ci: consolidate QEMU profile telemetry reporting
```

**Suggested body**

```text
Collect each QEMU profile result in a shared RUNNER_TEMP file so the
always-run finalizer can render one consolidated table. Record early failures,
QMP shutdown status, QEMU exit status and skipped profiles. Correct cache-hit
wording and report the exact Rust/Cargo versions. Add renderer and failure-path
regression tests, and reconcile the documented CI #176 baseline. No Kernel
behavior or QEMU acceptance profile changes.
```

**Primary files**: `.github/workflows/ci.yml`, `scripts/test-qemu.sh`,
`scripts/render-qemu-summary.sh`, `tests/test_qemu_summary.py`,
`scripts/check-project-metadata.py`, `README.md`, `CHANGELOG.md`,
`docs/DEVELOPMENT.md`, `docs/ROADMAP.md`, `docs/STATUS.md`.

**Acceptance**: Bash syntax checks; Python tests for recorded, failed, skipped
and early-failure rows; metadata and whitespace checks; workflow YAML/action
validation; all five existing QEMU profiles retained; exact-commit CI. Keep the
single-job topology unless measured timings justify a change.

### K-02A — Phase-specific Bootstrap Stack telemetry

**Proposed subject**

```text
test(boot): validate phase-specific bootstrap stack telemetry
```

**Suggested body**

```text
Name the existing pre-reclaim and pre-CR3 stack checkpoints and add a final
runtime-ready watermark audit after allocator and transition diagnostics.
Validate all three records for exact stack accounting, canary size, minimum
headroom and monotonic high-water usage. Publish per-phase headroom in the QEMU
summary for every acceptance profile. Do not resize the stack or claim usage
reduction in this measurement-only change.
```

**Primary files**: `src/boot/orchestrator/mod.rs`,
`src/arch/x86_64/kernel_image.rs`, `scripts/check-stack-telemetry.py`, `scripts/test-qemu.sh`,
`scripts/render-qemu-summary.sh`, `tests/test_stack_telemetry.py`,
`tests/test_qemu_summary.py`, `docs/STATUS.md`, `docs/ROADMAP.md`.

**Acceptance**: exactly one record for `pre_reclaim`, `pre_cr3_transition` and
`final_runtime_ready`; each record accounts for 65,536 stack bytes including
high-water, headroom and the 256-byte canary; high-water is monotonic and
headroom is non-increasing; every phase retains at least the existing 2 KiB
minimum; all five QEMU profiles and exact-commit CI pass. The existing 6,024
byte pre-reclaim observation remains historical until replaced by fresh CI
artifacts. No stack-size change is allowed in this commit.

### K-02A.2 — Stage-local Bootstrap Stack high-water localization

**Proposed subject**

```text
test(boot): localize bootstrap stack high-water growth
```

**Suggested body**

```text
Add low-overhead stack-watermark checkpoints after candidate page-table pool
initialization, candidate mapping construction, HHDM admission, activation
readiness, page-table lifecycle tests, HHDM NX auditing, allocator setup and
profile-specific CR3 rollback. Include current RSP/depth with each checkpoint.
Extend the QEMU parser to require common phases, accept the CR3-only checkpoint,
and validate ordered monotonic high-water records. Do not change stack size,
page-table capacity, ownership, or allocator behavior.
```

**Primary files**: `src/boot/diagnostics.rs`,
`src/boot/orchestrator/mod.rs`, `scripts/check-stack-telemetry.py`,
`scripts/test-qemu.sh`, `tests/test_stack_telemetry.py`,
`tests/test_boot_diagnostics.py`, `docs/STATUS.md`, `docs/ROADMAP.md`,
`CHANGELOG.md`.

**Acceptance**: all common checkpoints appear exactly once in every QEMU
profile; the CR3-only checkpoint appears exactly once only in that profile;
stack accounting and canary remain exact; current RSP depth never exceeds the
observed high-water depth; high-water is monotonic and headroom non-increasing;
all five QEMU profiles and exact-commit CI pass. This is diagnostic-only and
must not change the 64 KiB stack, 512-frame page-table capacity, or ownership
semantics.

### K-02A.3 — Page-table experiment sub-phase Stack isolation

**Proposed subject**

```text
test(boot): isolate stack growth across page-table experiments
```

**Suggested body**

```text
Add checkpoints after the owned page-table lifecycle test and registered
address-space destruction test, plus immediately before and after the
Buddy-backed page-table experiment. Require the new phases in the ordered
telemetry parser and add regression coverage for phase presence and ordering.
Keep all memory ownership, workspace capacities, the 64 KiB stack and
production CR3 NO-GO behavior unchanged. This is diagnostic-only; it does not
claim a reduction in Stack usage.
```

**Primary files**: `src/boot/orchestrator/mod.rs`,
`scripts/check-stack-telemetry.py`, `tests/test_stack_telemetry.py`,
`docs/STATUS.md`, `docs/ROADMAP.md`, `CHANGELOG.md`.

**Acceptance**: all new checkpoints appear exactly once and in order in all
five QEMU profiles; the existing profile-specific Buddy/CR3 checkpoint
sequences remain valid; stack accounting, current-RSP bounds, canary and
monotonic high-water checks pass; all five QEMU profiles and exact-commit CI
pass. No stack resize, frame-capacity reduction, allocator behavior or
ownership transfer change is permitted in this commit.

### K-02A.4 — Buddy experiment internal Stack localization

**Accepted evidence**: implementation commit `56d4c27` plus status commit
`60a7f86`; exact-commit GitHub Actions CI #181 passed all five QEMU profiles.

**Accepted scope**: add ordered checkpoints inside `buddy_page_table::run`
after backing/HHDM verification, reservation validation, alias audit, NX
preflight/transition, Buddy domain and allocator setup, table-frame lifecycle,
detached mapping lifecycle, workspace release and final accounting. Expose
selected headroom values in the consolidated QEMU summary.

**Accepted observation from CI #184**: the high-water rises 432 bytes during
the outer alias audit, 568 bytes when entering the NX commit frame, and 1,848
bytes at the post-write alias audit. The six earlier NX checkpoints remain
flat. The HHDM NX rollback probe adds 272 bytes at rollback PTE validation and
then the same 1,848-byte alias-audit increase. This localizes the dominant
inner operation to `audit_physical_aliases`, not Snapshot collection, TLB-plan
construction, PTE publication or invalidation.

### K-02A.5 — HHDM NX transaction Stack-phase isolation

**Accepted by exact-commit CI #184** on `3c00f1a`. The CI #183 failure was
caused by strict Rustfmt rejection in `buddy_page_table.rs`; commit `3c00f1a`
corrected the formatting and passed all five QEMU profiles. The earlier macro
relocation remains in the source, but the supplied evidence does not establish
it as the cause of CI #182 or #183.

**Proposed subject**

```text
test(boot): isolate HHDM NX transaction stack phases
```

**Suggested body**

```text
Add ordered stack-watermark checkpoints inside the HHDM NX transaction for
entry, PTE snapshot collection, TLB-plan construction, pre-write revalidation,
PTE publication, TLB invalidation, post-write verification, alias audit and
completion. Add profile-specific checkpoints to the injected rollback probe
for fault injection, PTE-set validation/restoration, TLB invalidation,
translation verification and restored alias-audit verification. Extend the
telemetry parser, QEMU profile records and CI summary with separate commit and
rollback-probe tables. Preserve all PTE, TLB, rollback, ownership and CR3
acceptance behavior; do not resize the stack or transaction workspaces.
```

**Primary files**: `src/arch/x86_64/buddy_page_table.rs`,
`scripts/check-stack-telemetry.py`, `scripts/test-qemu.sh`,
`scripts/render-qemu-summary.sh`, `scripts/check-project-metadata.py`,
`tests/test_stack_telemetry.py`, `tests/test_boot_diagnostics.py`,
`tests/test_qemu_summary.py`, `docs/STATUS.md`, `docs/ROADMAP.md`,
`CHANGELOG.md`.

**Acceptance**: the nine normal-commit checkpoints appear exactly once and in
order in all five QEMU profiles; the complete rollback-probe checkpoint group
appears exactly once only in the HHDM NX rollback profile; the outer rollback
marker agrees with the internal probe group; parser rejects missing, duplicate
and out-of-order phases; QEMU summary renders both groups without shifting
profile fields; PTE restoration, TLB invalidation, alias audit and all existing
acceptance gates remain unchanged; stack accounting and the 2 KiB hard minimum
remain valid; all five QEMU profiles and exact-commit CI pass. This is
diagnostic-only and does not claim reduced Stack usage.

**CI #182/#183 recovery note**: the CI #182 summary did not expose its failing
step. The CI #183 log archive identified strict Rustfmt failure in five match
arm formatting locations in `buddy_page_table.rs`; commit `3c00f1a` corrected
the formatting and exact-commit CI #184 passed. The macro relocation is retained
as a source correctness improvement, but is not recorded as the confirmed
root cause of those CI failures.

### K-02B.1 — Remove redundant physical-alias audit Stack scratch buffer

**Accepted by exact-commit CI #185** on commit `5122930`. The five QEMU
profiles passed and each profile gained 1,056 bytes of final headroom compared
with CI #184. The outer Buddy alias-audit checkpoint no longer increases
high-water; the post-NX audit still adds 792 bytes while nested in the NX
transaction. The 16 KiB target remains unmet.

**Original proposed subject**

```text
perf(boot): remove redundant physical-alias audit stack buffer
```

**Suggested body**

```text
Remove the 128-entry u64 scratch array from audit_physical_aliases. Reuse the
already-required complete alias-inventory scan to identify prior validated
executable aliases that reference the same page-table frame. Preserve duplicate
leaf-slot rejection, writable supervisor HHDM validation, bounded capacity
checks, alias coverage accounting and fail-closed behavior. Do not change the
128-record inventory capacity, PTE/NX transaction, TLB invalidation or rollback.
```

**Primary files**: `src/arch/x86_64/buddy_page_table.rs`,
`tests/test_nx_transaction_source.py`, `docs/STATUS.md`, `docs/ROADMAP.md`,
`CHANGELOG.md`.

**Acceptance (met by CI #185)**: source regression tests prove the
fixed-capacity local u64 array is absent, unique executable table frames are
counted from prior validated records, and duplicate leaf-slot rejection
remains fail-closed. Rustfmt, Clippy, host/freestanding/platform checks,
Kernel/ELF/ISO and all five QEMU profiles passed on the exact commit. CI #185
measured the 1,056-byte final-headroom improvement against CI #184.
Preserve the 64 KiB stack, 256-byte canary, 2 KiB hard minimum, 128-record
alias capacity, 512-frame page-table workspace and production CR3 NO-GO policy.

### K-02A.6 — Early Orchestrator Stack localization

**Proposed subject**

```text
test(boot): localize early orchestrator stack usage
```

**Suggested body**

```text
Add ordered bootstrap-stack checkpoints after CPU initialization, boot-info
capture, active page-table inspector construction, descriptor-table setup and
kernel-image mapping audit. Extend the parser and regression fixtures to require
the early phases before pre-reclaim. Obtain only the linker-defined stack
symbols for early diagnostics; keep full KernelImageLayout validation at its
original boot stage. Preserve all boot, mapping, ownership and failure behavior.
This is a measurement-only change; do not resize the stack or move workspaces.
```

**Primary files**: `src/boot/orchestrator/mod.rs`,
`src/arch/x86_64/kernel_image.rs`, `scripts/check-stack-telemetry.py`,
`tests/test_stack_telemetry.py`, `tests/test_boot_diagnostics.py`,
`docs/STATUS.md`, `docs/ROADMAP.md`, `CHANGELOG.md`.

**Acceptance**: exactly one early checkpoint for each named phase, in boot
order and before `pre_reclaim`, in all five QEMU profiles; parser rejects missing,
duplicate and out-of-order phases; each checkpoint preserves 65,536-byte stack
accounting, the 256-byte canary, current-RSP bounds and the 2 KiB hard minimum.
No stack-size, workspace-capacity, NX, TLB, ownership or CR3 behavior change.
Rustfmt, Clippy, Kernel/ELF/ISO build, all five QEMU profiles and exact-commit CI
must pass. Interpret the first phase with high-water growth as the next refactor
target; do not infer that an unchanged high-water proves low stack use.

**Acceptance (met by CI #187)**: commit `b3bf598` passed Rustfmt, Kernel/ELF/ISO
build and all five QEMU profiles. Standard profiles report 9,728 B after CPU
initialization, 7,896 B after boot-info capture and 6,200 B pre-reclaim; CR3
rollback reports the same phase deltas with 2,720 B more headroom. K-02A.6 is
accepted as a diagnostic milestone, not as a Stack reduction.

### K-02A.7 — CPU, BootInfo/ACPI and pre-reclaim sub-phase telemetry

**Proposed subject**

```text
test(boot): isolate early CPU and boot-info stack phases
```

**Suggested body**

```text
Add ordered Stack checkpoints inside CPU initialization, Limine memory-map and
HHDM capture, normalized region copying, ACPI root-table capture, response
pointer clearing and snapshot publication. Add checkpoints after active
page-table inventory, ownership/HHDM audit, descriptor-state capture, kernel
and runtime reservation groups, reservation-coverage audit and reclaim
contract validation. Require every checkpoint in the telemetry parser and
regression fixtures. Preserve boot order, the 64 KiB stack, ACPI snapshot
ownership, all memory/page-table/NX behavior and failure semantics. This is
measurement-only; do not move storage or resize the stack.
```

**Primary files**: `src/boot/cpu_init.rs`, `src/boot/capture.rs`,
`src/boot/info.rs`, `src/boot/acpi.rs`, `src/boot/orchestrator/mod.rs`,
`scripts/check-stack-telemetry.py`, `tests/test_stack_telemetry.py`,
`docs/STATUS.md`, `docs/ROADMAP.md`, `CHANGELOG.md`.

**Acceptance**: the parser requires every CPU, BootInfo/ACPI and pre-reclaim
checkpoint exactly once and in order; all five QEMU profiles emit the full
sequence; Stack accounting remains 65,536 bytes with a 256-byte canary and
current RSP inside bounds; no profile drops below the 2 KiB hard minimum.
Rustfmt, Clippy, Kernel/ELF/ISO build, all five QEMU profiles and exact-commit
CI must pass. The measurement-only change must not alter ACPI, memory ownership,
page-table, NX, PMM or Buddy behavior.

**CI #188/#189 evidence**: CI #188 on `d70507d` failed strict Rustfmt on six
line-wrapping differences; `8727541` corrected them. CI #189 on `6ef8385` then
passed Rustfmt, Clippy, Kernel/ELF/ISO build, but Normal QEMU failed closed at
`boot_info_memory_map_validated` with 1,576 B usable headroom, 472 B below the
2,048 B minimum. The failure occurs before HHDM validation and ACPI capture;
no ACPI-storage root cause is established. Four other QEMU profiles did not
run. K-02A.7 instrumentation is useful but not accepted as a full runtime gate.

### K-02B — Data-driven Bootstrap Stack usage reduction

**Proposed subject**

```text
fix(boot): reduce measured bootstrap stack usage
```

**Suggested body**

```text
Use accepted K-02A.5/K-02A.6 telemetry, the K-02A.7 sub-phase measurements,
CI #185's measured K-02B.1 reduction and compiler/source analysis to identify
the largest bootstrap stack consumers. If telemetry confirms the ACPI root-table
snapshot as a major source, move its bounded entry storage into a one-shot,
ownership-explicit BSS workspace while preserving pointer-free snapshot
semantics and kernel-image reservation coverage. Refactor other large
temporaries only after their exact phase is identified. Change the stack
reservation only when measured evidence and linker/runtime audits justify it.
Preserve canary and fail-closed overflow diagnostics.
```

**Primary files**: `src/arch/x86_64/entry.rs`,
`src/arch/x86_64/stack.rs`, `linker.ld`, `src/boot/workspaces.rs`,
`src/boot/orchestrator/`, relevant memory-inventory audits, QEMU tests and
`docs/STATUS.md`.

**Acceptance**: demonstrate a measured reduction against the accepted K-02A.5
transaction-localized baseline; target at least 16 KiB final headroom in every required profile, but
do not represent this target as achieved before CI evidence exists. Preserve
stack bounds, canary, memory inventory, writable/NX mapping and failure-path
checks. All five QEMU profiles and exact-commit CI must pass. Do not increase
the stack size merely to hide an unexplained high-water value.

### K-02B.2 — Defer the post-BootInfo Orchestrator frame

**Accepted**: implementation `d523255` and its follow-up were validated by exact-commit CI #193; all five QEMU profiles passed, and the later K-02B.3 BSS workspace move met the 16 KiB engineering headroom target.

**Proposed subject**

```text
refactor(boot): split orchestration after boot info capture
```

**Suggested body**

```text
Keep the initial run() frame limited to workspace acquisition, CPU setup and
Limine BootInfo capture. Move the existing post-capture boot sequence and its
large later-phase locals into an #[inline(never)] run_after_boot_info helper.
Move the BootWorkspaces ownership bundle into that helper without changing its
one-shot acquisition or field ownership. Add a post_boot_info_phase_handoff
watermark checkpoint and require it in the ordered telemetry parser. Preserve
the 64 KiB stack, canary, 2 KiB hard minimum, 512-frame page-table pool,
allocator ownership, ACPI semantics, page-table/NX behavior and fail-closed
checks. This defers the later frame; it does not claim a reduction in the
maximum stack depth until exact-commit QEMU measurements confirm it.
```

**Primary files**: `src/boot/orchestrator/mod.rs`,
`scripts/check-stack-telemetry.py`, `tests/test_stack_telemetry.py`,
`tests/test_boot_phase_split.py`, `docs/STATUS.md`, `docs/ROADMAP.md`,
`CHANGELOG.md`.

**Acceptance**: CI must pass strict Rustfmt, Clippy, Kernel/ELF/ISO build and all
five QEMU profiles. `boot_info_memory_map_validated` and
`post_boot_info_capture` must retain at least 2,048 B headroom; the new
`post_boot_info_phase_handoff` checkpoint must appear exactly once and in
order. The phase split must not increase later high-water beyond the prior
accepted profile baseline without a separately reviewed explanation. Keep the
64 KiB stack and 256-byte canary; do not weaken the 2 KiB hard minimum or change
page-table, PMM, ACPI, NX, TLB, rollback or ownership semantics. The 16 KiB
engineering target remains a separate, unmet goal.

**CI #189 basis**: the Normal profile failed at `boot_info_memory_map_validated`
with RSP offset 1,832 B from stack start, leaving 1,576 B after the 256-byte
canary. The 512-slot `critical_table_frames` and activity arrays are later-phase
locals inside the same monolithic `run()` function. Moving the post-BootInfo
sequence into a non-inlined helper is a source-level hypothesis to defer that
frame until after capture; exact QEMU measurements must confirm the effect.

### K-02B.3 — ACPI root-table snapshot storage (conditional)

Do not implement this merely because `AcpiRootTableSnapshot` contains a
2,048-byte `[u64; 256]`. CI #189 fails before ACPI capture. Proceed only if a
successful BootInfo run shows a material high-water increase at
`boot_info_acpi_root_table_captured` or `boot_info_acpi_snapshot_captured`.
If confirmed, design a one-shot immutable BSS workspace with explicit
reservation coverage and ownership; preserve the pointer-free snapshot API,
entry bound, checksum validation and ACPI-unavailable fallback.

### K-02B.4 — Pre-reclaim frame reduction (conditional)

Proceed only after a successful run emits all pre-reclaim checkpoints and
localizes the remaining high-water increase. Extract or reduce only the
specific frame/workspace shown by telemetry; preserve reservation coverage,
allocator metadata ownership, PMM/Buddy fallback and fail-closed behavior.

### K-03 — Buddy workspace capacity fallback to PMM (Accepted by CI #199)

**Commit subject**

```text
fix(memory): preserve PMM on Buddy capacity fallback
```

**Implementation**

- Distinguish `WorkspaceCapacity` from `WorkspaceLayout` and
  `ArithmeticOverflow`; invalid plans, Buddy preparation errors, manager
  validation failures, claim leaks and ownership failures remain fail-closed.
- Permit PMM restoration only when final pre-commit batch preparation returns
  `WorkspaceCapacity`. Require zero claimed zones and zero claim words, drop
  the claim set, and recover the exact untransferred physical domain.
- Reconstruct PMM with the original memory map, frame size and exact
  reservation source in a separate permanent BSS workspace. Reserve and audit
  that workspace as writable kernel data and include it in the HHDM critical
  mapping/alias inventory.
- Verify the recovered domain accounting snapshot, PMM total frame inventory,
  reservation count, and one real allocation/release probe.
- Add host coverage for free-list and bitmap shortages plus four dedicated
  QEMU fault-injection features for free-block, bitmap, prepared-descriptor and
  committed-descriptor workspaces.

**Primary files**: `src/boot/buddy_handoff.rs`,
`src/boot/orchestrator/mod.rs`, `src/boot/workspaces.rs`,
`crates/zyros-memory-core/src/integration_tests.rs`, `Cargo.toml`,
`.github/workflows/ci.yml`, QEMU scripts, `tests/`, and the current status/ADR
records.

**Accepted by exact-commit CI #199** (`e3b12554bb9ddf8ec9f8f33c99471c391bc8048c`):
all nine profiles pass. The four injected capacity-fallback profiles preserve
frame/reservation accounting, reconstruct PMM, prove a real allocation/release
probe and report `pmm_probe=1 committed=0 restored=1`. Normal Buddy commit and
per-zone inventory remain mandatory; non-capacity errors remain fail-closed.
Final Stack headroom is 47,944–49,224 B in all nine profiles, exceeding both the
16 KiB engineering target and the 2 KiB hard minimum. The 64 KiB Stack,
256-byte canary and all ownership/NX/TLB/rollback checks remain unchanged.

## Hosted architecture and platform

### D-01 — Versioned Device Model contracts

**Proposed subject**

```text
feat(platform): add versioned device model contracts
```

**Suggested body**

```text
Add a hosted zyros-device-model crate for stable opaque NodeId and DeviceId,
Node execution mode, deployment environment, Device descriptors, namespaced
capability descriptors, ownership relationships, and independent health,
availability, trust and lifecycle states. Keep service/action capabilities in
zyros-capabilities and wire-envelope semantics in zyros-device-protocol. Add
versioned serialization, validation and compatibility tests without adding a
Kernel dependency.
```

**Primary files**: `platform/Cargo.toml`, `platform/Cargo.lock`,
`platform/crates/zyros-device-model/`, `platform/crates/zyros-capabilities/`,
`platform/crates/zyros-device-protocol/`, hosted workspace tests,
`docs/DEVICE_MODEL.md`, `docs/STATUS.md`.

**Acceptance**: stable ID semantics; Native/Managed mode separated from
BareMetal/VM/Container/Edge deployment; one authoritative owner per Device in
the initial model; optional namespaced capability extensions; no implicit
trust from discovery; backward-compatible serialization tests; hosted tests,
Clippy, lockfile and dependency audit; no `platform/` dependency from Kernel.

### D-02 — Linux Managed Node read-only prototype

**Proposed subject**

```text
feat(agent): add constrained Linux managed node diagnostics
```

**Suggested body**

```text
Add the first Linux Managed Agent prototype with explicit host privilege
boundaries, enrollment hooks, versioned inventory and heartbeat reporting, and
read-only diagnostics. Do not claim control of the host Kernel. Keep privileged
operations disabled until local authorization, update rollback and audit
contracts are accepted.
```

**Primary files**: new managed-agent workspace/crate, packaging and service
files, hosted Device Model/protocol integration, tests, `docs/SECURITY_MODEL.md`,
`docs/DEVICE_MODEL.md`, `docs/STATUS.md`.

**Acceptance**: least-privilege installation, explicit host API allowlist,
identity enrollment and revocation tests, read-only inventory/heartbeat,
network-loss behavior, signed update and rollback design, audit records, and
Linux integration tests. Windows support is a later separate stage.

## Kernel execution milestones

### K-03A — Keep the ACPI catalog out of by-value BootInfo allocator state (Accepted by CI #199)

**Proposed subject**

```text
perf(boot): move ACPI snapshot into reserved BootInfo BSS
```

**Accepted evidence**

CI #193 final Bootstrap Stack headroom was 21,368–24,280 B. After K-03,
CI #197 final headroom fell to 14,328–24,248 B, missing the 16 KiB engineering
target in eight of nine profiles. The increase was present at
`post_boot_info_phase_handoff`.

`BootInfoSnapshot` had embedded `AcpiDiscovery` by value. Its available
variant contains an `AcpiRsdpSnapshot` with a 256-entry `u64` root-table
catalog (2,048 bytes). Since allocator/domain wrappers own their generic
memory-map source by value, the catalog could be carried through nested
allocator/domain values. CI #199 accepted the BSS move: final headroom is now
47,944–49,224 B in all nine profiles, and QEMU diagnostics report a valid
ACPI RSDT checksum and five entries.

**Implementation**

- Replace the inline `AcpiDiscovery` field in `BootInfoSnapshot` with a
  `&'static AcpiDiscovery` reference.
- Add the ACPI value to the existing one-shot `BootInfoStorage` BSS object
  alongside the normalized memory-region array. Preserve one-shot capture,
  immutable publication and the existing ACPI validation/checksum behavior.
- Extend `BootInfoSnapshot::storage_virtual_range()` to cover the complete
  combined backing object. The existing `BootInfoSnapshot` reservation must
  cover both the memory map and ACPI catalog before PMM initialization.
- Write the ACPI value into BSS only after the Limine response pointers have
  been cleared; publish `BOOT_INFO_CAPTURED` only after both storage components
  are complete.
- Add a compile-time 32-byte `BootInfoSnapshot` size assertion and a source
  regression test for the BSS backing/reservation contract.
- Update the ELF symbol inventory from `BOOT_MEMORY_REGION_STORAGE` to
  `BOOT_INFO_STORAGE`.

**Primary files**: `src/boot/info.rs`, `.github/workflows/ci.yml`,
`tests/test_boot_diagnostics.py`, `docs/STATUS.md`, `docs/ROADMAP.md`,
`docs/PROJECT_COMPLETION.md`, `CHANGELOG.md`, and root `README.md`.

**Accepted by exact-commit CI #199** (`e3b12554bb9ddf8ec9f8f33c99471c391bc8048c`):
strict Rustfmt; 93 Python regressions; project metadata and committed
whitespace; 86-package dependency governance; 88 host memory-core tests and
one compile-fail documentation test; 33 hosted platform tests; both Clippy
jobs; Kernel build; ELF/W^X and ISO; all nine QEMU profiles; BootInfo BSS
reservation coverage; and at least 16,384 B final Stack headroom in every
profile. Final headroom is 47,944–49,224 B. The 64 KiB Stack, 256-byte canary,
2 KiB hard minimum and all ownership, PMM fallback, NX, TLB, rollback and
fail-closed contracts remain intact.

**CI #198 history**: exact commit `814f5da17da0d60d2b7467f7efeb113461e37bf7`
passed 93 Python regressions and metadata/committed-whitespace checks, then
failed strict Rustfmt on one line-wrap difference in `src/boot/info.rs`.
The formatter correction was pushed in CI #199 and the complete candidate was
accepted; #198 itself did not run Cargo, Clippy, Kernel/ELF/ISO or QEMU.

### K-03B — Align the linker BSS output section to 64 KiB (Accepted by CI #201)

**Proposed subject**

```text
fix(linker): align kernel BSS for 64 KiB workspace
```

**Evidence and implementation**

CI #199 exposed a linker warning because `.bss` began at
`0xffffffff8005e000` despite containing `BuddyPageTableTestMemory` with
`#[repr(C, align(65536))]`. The output section was aligned to 64 KiB and a
linker `ASSERT` was added. CI #200 then exposed an audit false negative:
`nm -C` emitted a fully qualified Rust symbol but the audit compared only the
last field. The corrected audit searches the complete demangled line and
independently validates the address.

**Accepted by exact-commit CI #201** (`9d5a441ebb37ab4acf49f706346c121d2136e613`, run
[48388511565](https://github.com/alimousavifard/ZyrOS/actions/runs/48388511565)):
- Buddy pool symbol found at `0xffffffff80230000`, 64 KiB aligned.
- All four PT_LOAD segments checked; no writable+executable segment.
- Kernel build and `0.0.80` ISO creation passed.
- 98 Python regressions, 88 host memory-core tests, one compile-fail
  documentation test, 33 hosted-platform tests and 86 dependency packages
  with zero policy failures passed.
- Both Clippy jobs completed; warnings remain.
- All nine QEMU profiles passed; final Bootstrap Stack headroom was
  47,944–49,224 bytes and the 16 KiB engineering target passed everywhere.

CI #200's demangled-symbol false negative is historical and resolved. K-03B is
closed. Do not remove the linker assertion, ELF symbol check or W^X audit.

### K-04 — Typed Boot Phases

**Milestone objective**

Extract the post-BootInfo bootstrap from the monolithic orchestrator into
private, typed, evidence-carrying phases without changing runtime behavior,
ownership, ordering, failure semantics or diagnostics.

**Baseline inspection**

At the current accepted baseline, `src/boot/orchestrator/mod.rs` contains
7,267 lines. The execution flow is concentrated in `run()` and
`run_after_boot_info()`; the latter still owns Buddy planning/rehearsal,
detached paging and address-space experiments, final PMM-to-Buddy ownership
commit, capacity-only fallback and test-only CR3 rollback/finalization.

K-04 is not one large rewrite. Land each stage as a separate, reviewable
change. Keep the existing 64 KiB Bootstrap Stack, BSS workspace capacities,
PMM/Buddy ownership model and production CR3 **NO-GO** boundary unchanged.

**Accepted prerequisite stages**

1. **K-04A — Captured boot-state handoff (Accepted — CI #203)**

   `CapturedBootState` groups the one-shot `BootWorkspaces`, validated
   `BootInfoSnapshot`, early Stack bounds and Limine base revision. The
   non-inlined `run_after_boot_info` boundary and both BootInfo Stack
   checkpoints remain unchanged.

2. **K-04B1 — Read-only machine inventory extraction (Accepted — CI #205)**

   Direct-map setup, active descriptor mapping audit, Kernel image
   layout/mapping audit, active page-table enumeration/validation and
   ownership/HHDM coverage audits live in `machine_inventory.rs`. The two
   page-table Stack checkpoints remain at their original boundaries; records
   remain borrowed from existing BSS workspace.

3. **K-04B2A — Typed descriptor-state capture (Accepted — CI #207)**

   Descriptor contract validation, IDTR/GDTR and CS/SS/TR/LDTR capture, and
   active TSS inspection live in `descriptor_state.rs`. The helper is
   read-only, non-inlined and fail-closed; the original Stack checkpoint
   remains in the orchestrator.

4. **K-04B2B1 — Typed reservation/reclaim audit evidence (accepted in the
   cumulative CI #216 baseline)**

   `reservation_state.rs` wraps reservation-coverage validation in
   `ReservationCoverageEvidence` and groups reclaim-readiness inputs in
   `ReclaimReadinessInputs`. The one-shot `BootInfoSnapshot` is consumed by
   the readiness audit and returned with `BootloaderReclaimEvidence`.
   Reservation construction remains a separate phase.

5. **K-04B2B2 — Reservation construction extraction (Accepted — CI #216)**

   **Accepted exact commit:**
   `c81ba6ba9e6ca07848ee17c5d63ceb49cd5e2be0`.

   Move writable Kernel image, bootstrap Stack, BootInfo snapshot, active
   page-table, descriptor/TSS and allocator-workspace reservation construction
   into `reservation_build.rs`. Preserve reservation kinds, owners, lifetimes,
   insertion order, nested same-owner overlap, BSS slot backing and all page
   accounting. Return the registry, report counters and snapshot dependency
   range as typed evidence. CI #216 passed the complete workflow and all nine
   QEMU profiles.

**Accepted through K-04E1 (CI Run `49028232128`); K-04E2 is next**

6. **K-04C1 — Reclaim-map and initial PMM preparation (accepted — CI #218)**

   **Accepted exact commit**

   `12202945f9c0137e50004c5bcc29356114d3bcf0`
   (`Format PMM preparation conditions`), accepted by CI #218.

   CI #218 passed 139 Python repository regressions, 88 host memory-core tests
   plus one compile-fail documentation test, 33 hosted-platform tests, the
   86-package dependency license audit, strict Rustfmt, freestanding
   memory-core checks, both Clippy jobs, Kernel build, ELF/W^X and Buddy BSS
   alignment audits, ISO generation and all nine QEMU profiles. Final Stack
   headroom ranged from 48,184 to 49,448 bytes.

   **Original proposed subject**

   ```text
   refactor(boot): extract typed PMM preparation phase
   ```

   **Scope**

   - Add `src/boot/orchestrator/pmm_preparation.rs`.
   - Extract `BootloaderReclaimMap::prepare` into a non-inlined
     `prepare_reclaim_map` function. Consume the unique `BootInfoSnapshot` and
     verified `BootloaderReclaimEvidence`; borrow the existing reservation
     registry; return the reclaim map and its original report together.
   - Extract `PhysicalMemoryDomain::claim_exclusive` and initial
     `PhysicalFrameAllocator::new_with_reservations` into a non-inlined
     `initialize_allocator` function.
   - Return `PmmPreparationEvidence` containing the live PMM and immutable
     reporting counters for frame size, total/usable/reclaimed/reserved frames,
     reservation count and free-storage capacity.
   - Preserve the existing one-shot `PhysicalMemoryDomainOwner`, reservation
     registry borrow, BSS free-storage workspace and all unsafe preconditions.
   - Keep the `[RECLAIM]` serial report before exclusive-domain claim and the
     `[PMM]` report after successful allocator initialization.
   - Preserve the exact failure contexts and debug markers for reclaim-map
     preparation, domain claim, allocator construction and reclaim invariants.

   **Explicit non-goals**

   - Do not extract Buddy zone planning, metadata preflight or reversible
     handoff rehearsal; those are K-04C2 and K-04C3.
   - Do not change Workspace capacities, PMM algorithm/accounting, reservation
     contents, page tables, Stack size, final PMM-to-Buddy commit or fallback.
   - Do not introduce heap allocation, new global state or generic phase
     abstractions.

   **Primary files**: `src/boot/orchestrator/mod.rs`,
   `src/boot/orchestrator/pmm_preparation.rs`,
   `tests/test_pmm_preparation_phase.py`,
   `tests/test_reservation_state_phase.py`,
   `scripts/check-project-metadata.py`, `docs/STATUS.md`, `docs/ROADMAP.md`,
   `CHANGELOG.md`.

   **Acceptance**: accepted by exact-commit CI #218 as recorded above. Preserve
   the ordered reclaim/PMM serial output, all original debug markers, the later
   restored-PMM constructions, frame/reservation accounting, all ownership
   invariants and at least 16,384 bytes final Stack headroom in every profile.

7. **K-04C2 — Buddy zone planning and metadata preflight (accepted — CI #223)**

   **Accepted cumulative source**

   `98d3ece8698d10ffd1974ca984f4a0846a5a701c` (GitHub Actions #223).
   The complete integrated workflow passed, including 158 Python regressions,
   88 host memory-core tests plus one compile-fail Doc Test, 33 hosted-platform
   tests, 86 dependency packages with zero policy failures, strict Rustfmt,
   freestanding checks, both Clippy jobs, Kernel/ELF/W^X/ISO and all nine QEMU
   profiles. Final Stack headroom was 48,616–49,784 bytes.


   **Proposed subject**

   ```text
   refactor(boot): extract typed Buddy planning phase
   ```

   **Scope**

   - Add `src/boot/orchestrator/buddy_planning.rs`.
   - Extract PMM-derived `MemoryMapZonePlanner::summarize`, exact PMM/zone
     frame-count and frame-size parity checks, required claim-word calculation
     and complete fixed-workspace metadata-capacity validation.
   - Return `BuddyPlanningEvidence` with the validated summary, required claim
     words and raw metadata byte budget.
   - Borrow the live PMM and existing reservation registry read-only.
   - Keep `[BUDDY-PLAN]` and `[BUDDY-METADATA]` serial diagnostics, original
     ordering, failure messages and debug markers in the orchestrator.
   - Keep the later reversible handoff and PMM restoration in the orchestrator
     for K-04C3.

   **Explicit non-goals**

   - Do not construct Buddy allocators, issue zone claims or detach the
     physical-memory domain.
   - Do not change maximum Buddy order (18), zone classes (1 and 2), PMM
     accounting, BSS Workspace capacities, page tables, Stack size, final
     ownership commit or capacity fallback.
   - Do not introduce heap allocation, global mutable state or generic phase
     abstractions.

   **Primary files**: `src/boot/orchestrator/mod.rs`,
   `src/boot/orchestrator/buddy_planning.rs`,
   `tests/test_buddy_planning_phase.py`,
   `tests/test_reservation_state_phase.py`, `docs/STATUS.md`,
   `docs/ROADMAP.md`, `CHANGELOG.md`, `README.md`.

   **Acceptance**: all existing and new Python regressions; project metadata,
   repository inventory and whitespace checks; strict Rustfmt; host and
   freestanding memory-core checks; hosted platform tests; both Clippy jobs;
   Kernel build; ELF/W^X and Buddy BSS alignment audit; ISO; all nine QEMU
   profiles. Preserve the PMM-derived zone summary, complete metadata budget,
   exact diagnostic ordering and all existing ownership/Stack invariants.
   Require at least 16,384 bytes final Stack headroom in every profile.

8. **K-04C3 — Reversible Buddy rehearsal (accepted — CI #223)**

   **Proposed subject**

   ```text
   refactor(boot): extract reversible Buddy rehearsal phase
   ```

   **Accepted cumulative source**

   `98d3ece8698d10ffd1974ca984f4a0846a5a701c` (GitHub Actions #223).
   K-04C3 is accepted together with K-04C2 in the integrated source; all nine
   QEMU profiles passed, including reversible rehearsal markers, normal-profile
   Buddy commit/runtime checks and four capacity-fallback PMM-restoration checks.

   **Scope**

   - Add `src/boot/orchestrator/buddy_rehearsal.rs`.
   - Extract the interrupts-disabled/quiescent-PMM precondition, temporary
     `into_handoff_domain` operation, handoff accounting checks, source-derived
     `plan_zones`/`validate_zone_plans`, exact summary parity and runtime
     order-3 availability check.
   - Extract per-zone inventory diagnostics, exclusive claim-set construction,
     duplicate-claim rejection, claim release and zeroed claim-workspace audit.
   - Extract `prepare_buddy_batch_preflight(..., false)`, prepared-manager
     cleanup, reversible claim cleanup, `into_domain_parts`, restored-PMM
     construction over the distinct restored-PMM workspace and exact
     accounting/reservation/frame-size validation.
   - Return `BuddyRehearsalEvidence` containing the restored allocator,
     handoff summary, plan count, reservation count and typed batch outcome.
   - Preserve the capacity-only `WorkspaceCapacity` outcome; all other
     preflight failures remain fail-closed after PMM reconstruction.
   - Preserve `[BUDDY-ZONE-INVENTORY]`, `[BUDDY-ZONE-PLAN]`,
     `[BUDDY-BATCH-PREFLIGHT]` and `[PMM-BUDDY-HANDOFF]` diagnostic order and
     all existing debug markers.
   - Keep the later final handoff, final `prepare_buddy_batch_preflight(...,
     true)`, ownership commit and capacity fallback in the orchestrator.

   **Explicit non-goals**

   - Do not commit Buddy ownership or change the one-way final commit point.
   - Do not change maximum Buddy order (18), zone classes (1 and 2), BSS
     Workspace capacities, PMM algorithm/accounting, page tables, Stack size
     or QEMU profile behavior.
   - Do not introduce heap allocation, generic phase frameworks, global
     mutable state or new unsafe contracts.

   **Primary files**: `src/boot/orchestrator/mod.rs`,
   `src/boot/orchestrator/buddy_rehearsal.rs`,
   `tests/test_buddy_rehearsal_phase.py`,
   `tests/test_pmm_preparation_phase.py`,
   `tests/test_reservation_state_phase.py`,
   `scripts/check-project-metadata.py`, `docs/STATUS.md`, `docs/ROADMAP.md`,
   `CHANGELOG.md`, `README.md`.

   **Acceptance**: accepted in the integrated exact-commit CI #223 source
   above. Preserve reversible claim cleanup, exact PMM accounting,
   capacity-only skip distinction and the final one-way ownership boundary.

9. **K-04D1 — Candidate page-table workspace initialization (accepted — CI #226)**

   **Accepted subject**

   ```text
   fix(boot): return detached page-table workspaces for reclamation
   ```

   **Accepted source**: `f410b55fcdec99f65f7db90e61b1a5573fcea563` (CI #226).

   - `candidate_page_table.rs` owns the non-inlined BSS token-pool
     initialization, 512-frame PMM allocation loop, activity-bitmap reset and
     detached-root constructor.
   - `DetachedPageTable::into_detached_frame_workspaces` consumes the detached
     hierarchy and returns both backing workspaces. Its unsafe contract
     requires the root never to have been activated and no CPU/external code to
     retain or use the hierarchy.
   - The orchestrator retains frame zeroing, PMM release, bitmap reset and
     accounting; the API does not free frames or require the mapping set to be
     empty.
   - CI #226 passed 168 Python regressions, 88 host memory-core tests plus one
     compile-fail Doc Test, 33 hosted-platform tests, 86 dependency packages
     with zero policy failures, strict Rustfmt, freestanding checks, both
     Clippy jobs, Kernel build, ELF/W^X, ISO and all nine QEMU profiles.
   - All nine QEMU profiles exited 0. Final Stack headroom was 48,616–49,784
     bytes. Non-rollback profiles zeroed and returned all 512 table frames;
     CR3 rollback retained the candidate frames while active and passed the
     post-resume retention audit.

10. **K-04D2 — Typed critical mapping inventory (accepted — CI #228)**

    **Accepted exact commit**

    `ddf774b8d63179c9e7e84a96d9330f2d8c2bbd03`
    (`style(boot): format critical mapping inventory inputs`).

    CI #228 passed 178 Python repository regressions, 88 host memory-core tests
    plus one compile-fail documentation test, 33 hosted-platform tests, 86
    dependency packages with zero policy failures, strict Rustfmt, freestanding
    checks, both Clippy jobs, Kernel build, ELF/W^X, Buddy 64 KiB alignment,
    ISO and all nine QEMU profiles. Final Stack headroom was 48,616–49,784
    bytes.

    The accepted `critical_mapping_inventory.rs` phase builds the bounded
    `CriticalMapping` slice from validated linker-image, active-page-table,
    descriptor, BootInfo and allocator-workspace evidence. It preserves
    mapping roles/order, page-level sentinel deduplication, non-allocatable
    active page-table HHDM dependencies, range coverage, capacity checks,
    fail-closed diagnostics and borrowed output. It does not populate mappings
    or mutate paging/allocator state.

11. **K-04D3 — Detached HHDM population and admission (accepted — CI #231)**

    **Accepted exact commit**

    `ff6d7d103142d3b46db93bd5d4e63832c03eb2c7`
    (`style(boot): format candidate HHDM audit diagnostic`).

    **Accepted subject**

    ```text
    style(boot): format candidate HHDM audit diagnostic
    ```

    **Scope**

    - Add `src/boot/orchestrator/candidate_hhdm.rs`.
    - Move the existing `populate_allocatable_hhdm` call, detached 2 MiB
      unmap/remap lifecycle probe, `audit_buddy_hhdm_admission` and
      `audit_candidate_table_frames` sequence into one non-inlined typed phase.
    - Borrow the still-active `PageTableInspector`, detached candidate root,
      immutable allocatable memory-region snapshot, original PMM memory-map
      and reservation sources, frame size, validated Buddy zone summary and
      HHDM offset.
    - Preserve the `populate_allocatable_hhdm` unsafe preconditions: active
      root and source map remain stable; included ranges are the validated
      ordinary-RAM HHDM ranges; the candidate root remains distinct and
      detached.
    - Preserve the 2 MiB first/middle/last translation lifecycle checks,
      unsupported 4 KiB protection rejection for a 2 MiB leaf, exact Buddy
      plan-summary parity, RW/NX/supervisor HHDM audit, and every candidate
      workspace frame's physical translation and permissions.
    - Return typed HHDM audit and candidate-table reachability evidence needed
      by the later read-only activation-readiness phase.
    - Preserve the exact serial/Debugcon diagnostics and the
      `post_candidate_mapping_build` / `post_hhdm_admission` Stack checkpoints.

    **Explicit non-goals**

    - Do not move the preceding HHDM alias-policy audit or critical mapping
      population into this phase.
    - Do not alter the active page table, write CR3, invalidate TLBs, or
      enable production address-space activation.
    - Do not claim Buddy zones, commit allocator ownership, reclaim frames,
      change PMM accounting, alter page permissions outside the existing
      detached-root builder, or add heap allocation.
    - Do not change the fixed 512-frame candidate workspace or mapping policy.

    **Primary files**: `src/boot/orchestrator/mod.rs`,
    `src/boot/orchestrator/candidate_hhdm.rs`,
    `tests/test_candidate_hhdm_phase.py`,
    `tests/test_candidate_page_table_phase.py`,
    `tests/test_critical_mapping_inventory_phase.py`,
    `scripts/check-project-metadata.py`, `README.md`, `CHANGELOG.md`,
    `docs/STATUS.md`, `docs/ROADMAP.md`, `docs/PROJECT_COMPLETION.md`,
    `docs/IMPLEMENTATION_COMMIT_PLAN.md`.

    **Accepted evidence**: CI #231 passed 189 Python repository regressions,
    88 host memory-core tests plus one compile-fail documentation test, 33
    hosted-platform tests, 86 dependency packages with zero policy failures,
    strict Rustfmt, freestanding checks, both Clippy jobs, Kernel build,
    ELF/W^X, ISO and all nine QEMU profiles. Final Stack headroom ranged from
    48,600 to 49,784 bytes. All nine profiles reported successful detached
    HHDM population, 2 MiB lifecycle, complete HHDM audit, Buddy admission and
    candidate-table HHDM audit.

12. **K-04D4 — Activation readiness (accepted — CI #242)**

    Add `src/boot/orchestrator/activation_readiness.rs` and extract the
    read-only activation-readiness evaluation into a non-inlined typed phase.
    Borrow the active page-table inspector, detached candidate root, critical
    mapping inventory and active page-table records; pass previously validated
    CPU, descriptor, TSS, HHDM and candidate-table evidence explicitly.

    Re-capture CPU/descriptor state; verify bootstrap Stack range and
    transition headroom; audit candidate preservation of Stack/IDT/GDT,
    active ring-0 long-mode code descriptor, exception/IST path, candidate and
    rollback-root HHDM reachability, and allocator mapping dependencies.
    Return typed readiness evidence to the orchestrator. Preserve the exact
    expected NO-GO rule: exactly one `RollbackMechanismNotVerified` blocker
    during normal boot.

    Keep original serial/debug diagnostics and the
    `post_activation_readiness` Stack checkpoint in the orchestrator.
    Do not write CR3, invalidate TLBs, activate the candidate root, change
    active mappings/permissions, commit Buddy ownership, reclaim frames or
    weaken the production activation NO-GO boundary.

    **Primary files**: `src/boot/orchestrator/mod.rs`,
    `src/boot/orchestrator/activation_readiness.rs`,
    `tests/test_activation_readiness_phase.py`,
    `tests/test_candidate_hhdm_phase.py`,
    `tests/test_candidate_page_table_phase.py`,
    `tests/test_critical_mapping_inventory_phase.py`,
    `tests/test_reservation_state_phase.py`,
    `scripts/check-project-metadata.py`, `README.md`, `CHANGELOG.md`,
    `docs/STATUS.md`, `docs/ROADMAP.md`, `docs/PROJECT_COMPLETION.md`,
    `docs/IMPLEMENTATION_COMMIT_PLAN.md`.

    **Accepted evidence**: exact-commit CI #242 accepted source
    `eb7ec8ed4101945cfc195fbbf256cf6baf51a504` (run `48826805732`). It passed
    256 Python repository regressions, 88 host memory-core tests plus one
    compile-fail Doc Test, 33 hosted-platform tests, 86 dependency packages
    with zero policy failures, strict Rustfmt, freestanding checks, both Clippy
    jobs, Kernel build, ELF/W^X, ISO and all nine QEMU profiles. The expected
    normal-boot NO-GO blocker remains exactly
    `RollbackMechanismNotVerified`; production CR3 activation is still NO-GO.

13. **K-04E1 — Typed final handoff preflight (accepted — CI Run `49028232128`)**

    Exact accepted source commit:
    `49d77ee7ea1101d40dbfba8665e2a8e073717e26`.

    Extract the read-only final PMM quiescence evidence, six-bit diagnostic
    mask, handoff-domain accounting/frame-size/reservation parity and
    source-derived Buddy inventory validation into
    `final_allocator_handoff.rs`. CI Run `49028232128` passed 303 Python
    regressions, both Memory Core test configurations and Doc Tests, 33
    Hosted Platform tests, the 86-package license audit, Rustfmt, freestanding
    checks, both Clippy jobs, Kernel/ELF/W^X/ISO and all nine QEMU profiles.
    Minimum final Bootstrap Stack headroom was 48,584 bytes.

14. **K-04E2 — One-way Buddy commit and post-commit runtime probes (candidate)**

    **Proposed subject**

    ```text
    refactor(boot): extract one-way Buddy commit and runtime validation
    ```

    **Scope**

    - Add `src/boot/orchestrator/buddy_commit.rs`.
    - Move the infallible prepared-batch commit and ownership diagnostics into
      a non-inlined typed phase.
    - Move post-commit manager accounting, single-frame allocate/release probe,
      multi-order allocation/coalescing stress, committed-zone inventory and
      feature-gated runtime telemetry into the same phase.
    - Return the committed manager to the orchestrator so the original
      handoff-domain and claim-set lifetimes remain explicit.
    - Preserve the rule that no PMM restoration is possible after commit.

    **Explicit non-goals**

    - Do not move capacity-only PMM reconstruction; that remains K-04E3.
    - Do not change Buddy algorithms, capacities, claim semantics, failure
      markers, runtime probes or QEMU profile behavior.
    - Do not activate CR3, enable interrupts, introduce heap allocation or
      publish a system-wide allocator API.

    **Acceptance**: strict Rustfmt; metadata/whitespace and all Python
    regressions; host/freestanding Memory Core checks; Hosted Platform tests;
    both Clippy jobs; Kernel build, ELF/W^X and ISO; all nine QEMU profiles;
    exact ownership/rollback markers; at least 16,384 bytes final Stack
    headroom in every profile.

15. **K-04E3 — Capacity-only PMM reconstruction and fallback (accepted)**

    Accepted at exact source commit
    `8c6e9752d99abb6d9270f9a2f90e013dd956dea3`, CI Run `49092878594`.
    The final claim set is consumed and dropped before the independent atomic
    claim-word audit; PMM reconstruction follows only after both checks.
    All four capacity-fallback QEMU profiles restore PMM and pass a real
    allocation/release probe. Non-capacity failures remain fail-closed.

16. **K-04F1 — Final Stack watermark and terminal dispatch (accepted)**

    Accepted at exact source commit
    `f74fa73b8d601031d04470b73022cfba5b9f294c`, CI Run `49106054451`.
    The final Bootstrap Stack audit, final watermark diagnostics,
    feature-specific IST/exception test dispatch, normal boot completion marker
    and terminal halt are isolated in `terminal_checks.rs`. All nine QEMU
    profiles passed; maximum observed Stack high-water was 16,248 bytes and
    minimum headroom was 49,032 bytes.

17. **K-04F2 — Test-only CR3 rollback and post-resume retention audit (accepted)**

    Accepted at exact source commit
    `d8ca3377e953639b5480c11596c438aa84432b6a`, CI Run `49119570605`.
    All nine QEMU profiles passed, the CR3 post-resume failure mask was zero,
    and the 512 candidate page-table frames remained retained through the
    terminal test halt. Production CR3 activation remains NO-GO.

18. **K-04F3 — Post-resume retention-audit extraction (accepted)**

    Accepted by exact-commit CI Run `49147003699` on commit
    `74d9eb8ffcb7497d8f3e4f59b3454fb0b4a81341`. The read-only audit uses a typed
    immutable context and `PageTableInspector::for_root`; all ten failure-mask
    predicates and all nine QEMU profiles pass with `failure_mask=0`. The 512
    candidate frames remain retained. Production CR3 activation remains NO-GO.

**Acceptance for every K-04 substep**

- Strict Rustfmt; repository inventory/metadata/whitespace checks.
- All Python regressions; host and freestanding memory-core checks; hosted
  platform tests; both Clippy jobs.
- Kernel build, ELF inspection, Buddy 64 KiB symbol audit, W^X and ISO.
- All **nine** QEMU profiles pass (Normal, Exception, IST, CR3 rollback,
  HHDM NX rollback and all four Buddy capacity-fallback profiles).
- Ordered serial/debug markers and Stack checkpoints remain compatible.
- Final Bootstrap Stack headroom remains at least 16,384 bytes in every
  profile; use the latest accepted CI telemetry as the comparison baseline.
- PMM accounting, Buddy ownership, rollback, TLB and alias audits retain their
  current meanings and pass.

Do not combine K-04 with production CR3 activation, APIC/IRQ enablement, SMP,
runtime heap behavior or broad Clippy-warning cleanup.

### K-05 / B2.0B.2 — Modular ACPI MADT/FADT snapshots (`ZYR.02.01.01.003`) — Accepted by exact-commit CI Run `49159012712`

**Acceptance record**

- Exact source commit: `62c5bab0ecb6cb87e54a66773378b3601856c60c`.
- Exact-commit CI Run `49159012712` passed Rustfmt, dependency governance,
  Memory Core/Hosted Platform tests, Clippy, Kernel Release, ELF/W^X, ISO
  and all nine QEMU profiles.
- Normal QEMU validated the RSDT, MADT and FADT snapshots; the parser remains
  read-only and does not activate MMIO, APIC/IOAPIC, interrupts or timers.

**Original commit subject**

```text
feat(acpi): capture bounded MADT and FADT snapshots
```

**Suggested body**

```text
Add independently testable SDT, MADT and FADT parser modules. Validate child
table ranges before dereferencing and checksum the consumed tables. Capture
bounded immutable records into a dedicated BSS workspace. Keep firmware parsing
read-only; do not activate APIC, IOAPIC, MMIO or interrupts.
```

**Module layout**:

- `src/boot/acpi.rs` — RSDP/root discovery, child-table range validation and
  publication of the platform snapshot.
- `src/boot/acpi/sdt.rs` — shared SDT header/length/checksum validation.
- `src/boot/acpi/madt.rs` — x86 local APIC, x2APIC, IOAPIC, ISO and NMI records.
- `src/boot/acpi/fadt.rs` — fixed-feature and legacy/extended PM-timer metadata.

**Primary files**: the four modules above, `src/boot/capture.rs`,
`src/boot/info.rs`, `docs/resource-workspaces.json`, parser contract tests,
`docs/decisions/ADR-042-modular-acpi-table-snapshots.md`, `docs/STATUS.md` and
`docs/WORK_BREAKDOWN_STRUCTURE.md`.

**Acceptance**: malformed and valid synthetic table fixtures; checksum, length,
reserved-field, capacity and address-overflow tests; no firmware pointer or heap
allocation; exact BSS/Stack delta; real QEMU ACPI diagnostics; all nine existing
profiles and exact-commit CI. No APIC/IOAPIC register access, MMIO mapping,
interrupt enablement or production CR3 change. PAT/MMIO, xAPIC/IOAPIC, IRQ
dispatch and hardware timer proof remain separate work packages.

### B2.0C — PAT discovery and detached UC MMIO mapping (`ZYR.02.01.01.004`) — Candidate

**Proposed subject**

```text
feat(mmio): add PAT-aware detached UC page mappings
```

**Scope**

- Detect CPUID.01H:EDX[16] and read IA32_PAT (0x277) only when supported.
- Decode all eight PAT entries; preserve reserved values and select exact UC,
  never assuming a fixed index.
- Decode PWT/PCD/PAT selectors in active and detached page-table inspection.
- Audit the complete active-root alias inventory for the exact physical page;
  reject non-UC, executable, user-accessible or malformed aliases.
- Bind the audit token to the exact physical page and raw PAT snapshot.
- Add a distinct unsafe 4 KiB detached MMIO mapper using the audited UC
  selector. Keep ordinary borrowed-RAM mapping APIs prohibited for MMIO.
- Add a QEMU-only synthetic detached mapping round-trip; never activate the
  candidate root or dereference the synthetic device address.

**Primary files**: `src/arch/x86_64/pat.rs`, `cpu.rs`, `paging_build.rs`,
`paging_inspect.rs`, `buddy_page_table.rs`, `boot/cpu_init.rs`,
`boot/orchestrator/mod.rs`, `scripts/test-qemu.sh`, and focused regression tests.

**Non-goals**: IA32_PAT writes, MTRR changes, active HHDM mutation, real device
register access, APIC/IOAPIC activation, interrupts, timer reads, TLB shootdown,
SMP and Production CR3 activation.

**Acceptance**: 14 focused source regressions; exact-UC and reserved-PAT
fixtures; all eight selector round-trips for 4 KiB and large leaves; PAT-bound
alias audit rejection cases; detached map/translate/unmap PAT retention;
Rustfmt, both Clippy workspaces, Kernel Release, ELF/W^X, ISO, resource
inventory, Stack high-water and all nine QEMU profiles on the exact pushed
commit. The QEMU synthetic token is not a production alias-safety proof.

**Current state**: implementation candidate; local Python suite passes 377
tests. Rustfmt/Cargo/QEMU are unavailable in the current authoring environment;
exact-commit CI remains mandatory.

### K-06 — Runtime memory service and Kernel Heap

**Proposed subject**

```text
feat(memory): add runtime memory service and kernel heap
```

**Suggested body**

```text
Expose a Kernel-owned RuntimeMemory service over the validated physical-frame
backend and introduce a bounded, auditable Kernel Heap. Define allocation,
release, alignment, zeroing, failure and shutdown semantics before consumers
are migrated. Preserve PMM fallback and allocator ownership invariants.
```

**Primary files**: `src/memory/`, `src/arch/x86_64/`,
`crates/zyros-memory-core/`, boot handoff, tests and memory ADRs.

**Acceptance**: allocator contract tests, alignment/zeroing/release tests,
fragmentation and exhaustion tests, no double-free or ownership violation,
QEMU integration, and measured allocation benchmarks. Thread creation must not
precede a safe runtime allocation/stack ownership design.

### K-07 — Kernel Threads and context switching

**Proposed subject**

```text
feat(sched): add kernel threads and context switching
```

**Suggested body**

```text
Introduce Kernel Thread Control Blocks, owned kernel stacks, explicit thread
lifecycle states and a minimal architecture context-switch boundary. Start
with controlled single-core switching and deterministic tests; do not enable
preemptive scheduling until timer, interrupt and reclamation contracts are
proven.
```

**Primary files**: new `src/task/` or `src/sched/` modules,
`src/arch/x86_64/`, RuntimeMemory, interrupt/timer integration and tests.

**Acceptance**: context preservation, stack isolation, lifecycle and
cancellation tests, safe resource reclamation, controlled QEMU switch test,
no reliance on production CR3 activation before its separate gate is met.

### K-08 — Single-core scheduler and timer integration

**Proposed subject**

```text
feat(sched): add single-core scheduler and timer integration
```

**Suggested body**

```text
Add deterministic single-core run queues, scheduling policy, timer-driven
preemption and bounded critical-section rules. Keep exception and hardware IRQ
paths separate. Defer SMP and cross-core TLB shootdown until the single-core
scheduler and interrupt lifecycle are accepted.
```

**Primary files**: scheduler modules, x86-64 timer/IRQ code, thread lifecycle,
QEMU tests, performance benchmarks and `docs/STATUS.md`.

**Acceptance**: fairness and starvation tests, timer accuracy bounds, interrupt
EOI and shutdown tests, preemption safety, no scheduling in forbidden contexts,
QEMU stress runs and latency benchmarks.

### K-09 — Process isolation, User Mode and System Call ABI

**Proposed subject**

```text
feat(process): add isolated user address spaces and syscall ABI
```

**Suggested body**

```text
Add per-process address spaces, privilege-separated user execution, validated
system-call entry/exit and a versioned syscall ABI. Enforce capability checks
at the System API boundary and provide complete process teardown and resource
reclamation. Production address-space activation requires its own security
acceptance evidence.
```

**Primary files**: `src/process/`, `src/memory/address_space.rs`,
`src/arch/x86_64/`, syscall entry code, tests and security documentation.

**Acceptance**: user/kernel isolation tests, invalid pointer and syscall tests,
page-fault containment, process teardown, TLB and reclamation audits, controlled
QEMU user-mode execution and exact-commit CI.

## System platform and product integration

### S-01 — Storage, filesystem, networking and service interfaces

**Proposed subject**

```text
feat(platform): add storage filesystem and network services
```

**Suggested body**

```text
Add versioned System Platform interfaces for block storage, filesystem,
networking and service lifecycle. Start with the smallest supported drivers and
formats needed by the developer preview. Keep hosted Device Fabric contracts
separate from privileged Kernel mechanisms.
```

**Acceptance**: block-device fault tests, filesystem integrity/recovery tests,
network protocol tests, service lifecycle and observability, QEMU integration,
and no dependency from Kernel into hosted `platform/` crates.

### I-01 — Policy-bounded diagnostic Intelligence runtime

**Proposed subject**

```text
feat(intelligence): add policy-bounded diagnostic agent runtime
```

**Suggested body**

```text
Connect the existing model-router and intelligence-profile contracts to a
bounded hosted Agent Runtime. Add diagnostic planning, read-only tools,
classification-aware routing, destination-side policy checks, audit and result
verification. Keep models outside the Kernel trust boundary and require
explicit authorization for every side effect.
```

**Acceptance**: offline/no-provider behavior, provider failure tests, tool
allowlist enforcement, classification and placement tests, prompt/tool output
validation, audit completeness and no privileged Kernel access.

### F-01 — Two-Node Device Management MVP

**Proposed subject**

```text
feat(fabric): add authenticated two-node management MVP
```

**Suggested body**

```text
Connect two enrolled Nodes through versioned authenticated transport and the
hosted Device Registry. Exchange inventory, capabilities and fresh health
observations; execute one low-risk operation through destination-side policy
and record an auditable receipt. Prove safe offline behavior and revocation.
```

**Acceptance**: two-Node integration tests, mutual authentication, expiry and
replay protection, key rotation/revocation, capability authorization, stale
telemetry handling, signed receipts, audit and network-partition recovery.
Native ZyrOS integration waits for the local System API and networking runtime.

## Suggested commit order

1. ARCH-00
2. R-00 (resource-efficiency policy and security guardrails)
3. K-01
4. K-02A
5. K-02A.2 (stage-localize the high-water increase before optimizing)
6. D-01 (hosted Device Model contracts may proceed independently after ARCH-00)
7. K-02B (after K-02A.2 evidence is accepted)
8. K-03 (accepted by CI #199)
9. K-03A (accepted by CI #199)
10. K-03B (accepted by CI #201)
11. R-01D3 (compact Buddy free-block slots; accepted by exact-commit CI #243)
12. R-01D4 (isolate Buddy page-table validation workspaces; accepted by exact-commit CI #245)
13. R-01D5 (runtime PMM/Buddy high-water telemetry; accepted at exact-commit CI Run `49028232128`)
14. K-04A–K-04F (Typed Boot Phases, incremental; K-04F3 accepted by exact-commit CI Run `49147003699`)
15. K-05 / B2.0B.2 (`ZYR.02.01.01.003`)
16. K-06
17. K-07
18. K-08
19. K-09
20. S-01
21. D-02 and I-01 (hosted tracks; may proceed independently after their contracts)
22. F-01 (requires D-01, D-02 and accepted transport/security contracts)

The order is a dependency-aware default, not a rule that independent hosted
work must wait for all Kernel milestones. Each PR must remain independently
reviewable and must not introduce cross-workspace or privilege-boundary
violations.

### K-02B.3 — BSS-backed critical page-table token pool

**Proposed subject**

```text
perf(boot): move critical page-table token pool into BSS
```

**Scope**

- Move the 512 `Option<PhysicalFrame>` candidate-token slots and 512 activity
  flags out of `run_after_boot_info()` local storage into the one-shot
  `BootWorkspaces` BSS inventory.
- Use aligned raw `MaybeUninit<u64>` backing and construct a typed
  `Option<PhysicalFrame<'allocator>>` slice only after the PMM exists. The view
  must be tied to the allocator lifetime; never transmute tokens to
  `PhysicalFrame<'static>`.
- Initialize every token slot to `None`, initialize the activity bitmap to
  `false`, and preserve the existing token-return, zeroing, accounting and
  all-slots-empty checks.
- Add a pre-test stack checkpoint before the synthetic bootloader-reclaim
  contract test and require the matching ordered parser/test fixture entry.

**Acceptance**: all existing Python regressions, strict Rustfmt, both Clippy
jobs, host/freestanding/platform checks, Kernel/ELF/ISO, and all five QEMU
profiles pass on the exact commit. QEMU must report a headroom value at both
`pre_reclaim_contract_test` and `post_reclaim_contract`; no claim of a 16 KiB
headroom improvement is accepted until those measurements support it.

**Follow-up if required**: if the synthetic reclaim test still causes the
largest transient watermark, split its fixture phases or move purely synthetic
cases to a host-side test target. Do not remove the real boot-time reclaim-map
validation or lower the 2 KiB safety threshold.


## B2.1 WP05 — Gate A.1 pure register decoders and GSI topology (Accepted)

**Base:** exact accepted WP04 commit `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`.

**Proposed subject**

```text
feat(apic): add pure APIC register decoders and GSI topology contracts
```

**Scope**

- Add QEMU-validation-only `interrupts::apic_discovery`.
- Decode Local APIC Version bits, integrated version whitelist, maximum LVT
  index and EOI-broadcast-suppression capability.
- Decode IOAPIC ID and Version fields, enforce the current `0x11`/`0x20`
  whitelist and 119 maximum redirection-index policy, capture PCH-only ID
  Scratchpad/Version PRQ bit-15 fields without modifying them, and reconcile
  hardware ID with the MADT-derived resource registry.
- Derive inclusive GSI intervals with checked addition and reject count
  mismatch, missing resources, ID mismatch, overflow and overlap.
- Add allocation-free boot contract tests and source-regression tests. Compile
  and execute the contract only in the eight specialized QEMU profiles; do not
  increase the default Production ELF/BSS or alter Normal Boot.

**Primary files**: `src/arch/x86_64/interrupts.rs`,
`src/arch/x86_64/interrupts/apic_discovery.rs`,
`src/arch/x86_64/interrupts/apic_discovery/contract.rs`,
`src/boot/orchestrator/mod.rs`, `tests/test_apic_discovery_contract.py`,
`docs/WORK_BREAKDOWN_STRUCTURE.md`, `docs/decisions/ADR-048-xapic-ioapic-discovery-safe-initialization.md`,
`docs/STATUS.md`, `docs/PROJECT_COMPLETION.md`, `docs/ROADMAP.md`,
`COMMIT_INFO.md`, `CHANGELOG.md` and `SOURCE_MANIFEST.json`.

**Explicit non-goals**: no MMIO/volatile access, MSR access, active-root mapping,
TLB invalidation, CR3/CR4 changes, interrupt masking/enabling, IOAPIC selector
write, hardware register read/write, IRQ dispatch, timer, SMP or driver work.

**Acceptance**: Rustfmt and exact-commit CI; Python regressions and metadata;
all decoder/GSI boundary and malformed-input contracts pass in eight
specialized QEMU profiles; marker absent from Normal Boot; default Production
ELF/BSS unchanged; all existing nine-profile, dependency, W^X and resource
acceptance gates preserved. Accepted by exact-commit GitHub Actions Run `49338123368` on source commit
`9106d521bcb634758a14c0f17290ef3313dfbbe9`; 411 Python regressions, both
Rustfmt workspaces, dependency governance, Memory Core, Hosted Platform,
Clippy, Kernel Release, ELF/W^X, both ISOs and all nine QEMU profiles passed.

**Next dependency**: WP05 Gate A.2.1 read-only fixed-window preflight, then
Gate A.2.2 active-root mapping and local TLB lifecycle in separate commits. Gate B volatile access cannot
start until Gate A.2 passes and a separate safety review explicitly approves
the first volatile MMIO access.


## WP05 Gate A.2.1 — fixed active-root APIC window preflight

**Base**: exact accepted WP05 Gate A.1 commit
`9106d521bcb634758a14c0f17290ef3313dfbbe9`.

**Proposed subject**

```text
feat(apic): preflight fixed active-root MMIO window
```

**Scope**

- Add feature-gated `interrupts::active_apic_mapping` read-only preflight.
- Reserve fixed 2 MiB-aligned base `0xffff_fe00_0000_0000` for one Local APIC
  and up to eight IOAPIC pages, plus one guard page on each side.
- Validate 4-/5-level canonicality, page count, checked range arithmetic and
  one 2 MiB mapped leaf-table span.
- Inspect all target/guard addresses through `PageTableInspector`; fail closed
  if any translation is present or a page-table walk is malformed.
- Capture `TlbCpuState`, match the inspector root and paging levels, require
  IF=0, and revalidate exact CPU state after the read-only walk.
- Require the new preflight marker in all eight specialized QEMU profiles and
  forbid it in Normal Boot. Also make the QEMU script enforce the existing
  decoder/GSI marker, which was previously logged but not script-gated.
- Add no active PTE mutation, table-frame allocation, TLB plan/invalidation,
  CR3/CR4 write, MSR access, volatile MMIO access, heap or permanent BSS.

**Acceptance**: all Python tests, metadata, both Rustfmt workspaces,
dependency governance, Memory Core, Hosted Platform, Clippy, Kernel Release,
ELF/W^X, both ISOs, resource validation and all nine QEMU profiles pass.
The active-window preflight marker must appear in all eight specialized
profiles and remain absent from Normal Boot. Production ELF/BSS must match
the accepted baseline; minimum Stack headroom must remain at least 32 KiB.

**Next dependency**: Gate A.2.2 active-root transaction. Do not implement
volatile MMIO access or Gate B in this commit.


## WP05 Gate A.2.1 — CI #302 audit correction

**Base**: exact CI #302 source commit
`22d4cc447683b7d50a9f9c4587ef81e35ca2cfbf`.

**Proposed subject**

```text
fix(apic): keep active-window preflight free of MSR reads
```

**Scope**

- Change `TlbCpuState::capture()` to read CR3/CR4 directly and derive
  paging-level state from CR4.LA57; retain CPUID-only PCID/INVPCID feature
  queries. Do not call `PagingCpuState::capture()` from the TLB snapshot,
  because it reads EFER with RDMSR.
- Replace the overbroad `page_table_mutations=0` report with
  `software_pte_writes=0`. The inspector uses read-only volatile loads, while
  hardware may set Accessed bits in HHDM translations; this is covered by
  accepted ADR-031.
- Add Python regression coverage proving the TLB snapshot has no RDMSR path
  and that the QEMU evidence uses the precise software-write label.
- Update ADR-049, STATUS, WBS, ROADMAP, CHANGELOG and COMMIT_INFO. No active
  mapping, allocation, TLB invalidation, volatile MMIO or device-register
  access is introduced.

**Acceptance**: all repository tests, both Rustfmt workspaces, dependency
governance, Memory Core host/freestanding/telemetry, Hosted Platform, both
Clippy jobs, Kernel Release, ELF/W^X, both ISOs, all nine QEMU profiles and
resource reports pass. The active-window marker remains in all eight
specialized profiles and absent from Normal Boot. Production ELF hash and
BSS remain identical to CI #302's production baseline; minimum Stack headroom
remains at least 32 KiB.

**Next dependency**: only after this correction is accepted may Gate A.2.2
active-root mapping and local TLB transaction begin.


## WP05 Gate A.2.2.1 — active-root transaction plan

**Exact base**: CI #303 source commit
`9efdbee84a763d2a56fcccc6be3ec87cad03e063` (Run `49361261614`).

**Proposed subject**

```text
feat(apic): preflight active-root mapping transaction
```

**Scope**

- Add a separate QEMU-feature-only `active_apic_transaction` module.
- Re-inventory active page tables; require exact writable, supervisor-only,
  NX HHDM aliases before considering the hierarchy writable through HHDM.
- Refresh PAT and all APIC physical alias audits; require zero pre-existing
  APIC aliases and exact UC availability.
- Read the target path without writes; reject large parents, malformed or
  unowned child tables, user/non-writable parents and nonzero non-present
  software entries. Verify target leaves and guards remain empty.
- Determine the exact missing intermediate-table count, bounded by
  `levels - 1`; allocate only that many frames from the existing 16-frame
  validation-only Buddy zone, verify RW/Supervisor/NX HHDM access, zero and
  return them without publishing any APIC mapping PTE.
- Build and retain every `include_global=true` page invalidation plan before
  any future mutation; require `InvlpgCurrentPage`. Do not execute TLB ops.
- Keep the active root unchanged, IF clear, and do not touch volatile MMIO.
  Add QEMU marker to all eight specialized profiles and forbid it in Normal.

**Acceptance**: both Rustfmt workspaces, all Python tests, metadata, dependency
license audit, Memory Core host/freestanding/telemetry, Hosted Platform, both
Clippy jobs, Kernel Release, ELF/W^X, both ISOs, all nine QEMU profiles and
resource inventory pass. The active transaction plan marker must be present in
eight specialized profiles and absent from Normal Boot. Buddy zone accounting
must return to all 16 free frames. No production BSS, heap or capacity reduction.

**Next**: A.2.2.2 implements active PTE publication and local INVLPG; A.2.2.3
adds fault injection, rollback, unmap, alias proof and safe reclamation. Gate B
volatile register access remains blocked.


## WP05 Gate A.2.2.2 — active-root APIC mapping publication (ADR-053/054)

**Accepted predecessor**: exact source commit
`7884c82c2aa1e131f5126c80fc27bf79eee622e1`, validated by GitHub Actions Run
`49611166261`. A.2.2.2-01 passed 449 Python regressions, both Rustfmt
workspaces, dependency governance (86 packages, zero policy failures), Memory
Core host/freestanding/telemetry, Hosted Platform (33 tests), both Clippy jobs,
Kernel Release, ELF/W^X, both ISO builds and all nine QEMU profiles. The eight
specialized profiles reported two APIC pages, two guards and four read-only
local INVLPG plans. No active PTE write, TLB invalidation or MMIO dereference
occurred. Production ELF remains 480,304 B and bit-identical to the baseline.

### Commit A2.2.2-01 — include both guard pages in the active TLB plan (Accepted)

**Exact subject**

```text
fix(apic): plan invalidations for target and guard pages
```

**Scope and evidence**

- Extend the bounded TLB plan to `page_count + 2`.
- Plan `include_global=true` local `InvlpgCurrentPage` for every target page,
  the leading guard and the trailing guard.
- Keep the planner read-only: no PTE writes and no TLB instruction execution.
- Extend the QEMU marker/parser to report and verify target, guard and total
  plan counts.
- Exact-commit CI Run `49611166261` passed the complete workflow and all nine
  QEMU profiles. The marker appeared in all eight specialized profiles and
  remained absent from Normal Boot.

### Commit A2.2.2-02a — model exact active-root parent paths and CPU state (accepted by CI Run 49631331514)

**Proposed subject**

```text
refactor(apic): model exact active-root mapping path
```

**Base**: exact source snapshot from Run `49611166261`,
`7884c82c2aa1e131f5126c80fc27bf79eee622e1`; the formatting correction was
validated on exact commit `4b30d24276947e436a1d7b9d401fa5fd74d9c7ef` by Run
`49631331514` (complete workflow passed).

**Primary files**:
`src/arch/x86_64/interrupts/active_apic_transaction.rs`,
`src/arch/x86_64/interrupts/apic_mapping.rs`,
`src/boot/orchestrator/buddy_experiment.rs`,
`scripts/test-qemu.sh`,
`tests/test_apic_active_transaction_plan.py`,
`docs/decisions/ADR-054-active-apic-path-plan.md`,
`docs/STATUS.md`, `docs/ROADMAP.md`, `docs/WORK_BREAKDOWN_STRUCTURE.md`,
`docs/decisions/README.md`, `CHANGELOG.md`, `COMMIT_INFO.md`.

**Scope**

- Replace the count-only target path walk with a fixed-capacity path plan
  supporting four parent levels (five-level paging).
- Record each parent table physical address, architectural level, entry index
  and raw entry; identify the first missing parent and ordered missing table
  levels (`level - 1` down to 1).
- Inspect the leading guard's preceding 2 MiB path independently; verify
  target leaves and trailing guard remain exactly zero when their leaf table
  exists.
- Capture and validate `PagingCpuState` before and after the read-only walk,
  including CR0.WP and EFER.NXE; require root, levels and physical width to
  match the active inspector.
- Re-read IA32_APIC_BASE using the retained BSP CPUID feature snapshot and
  require it to match the validated MADT candidate before and after inspection.
- Extend the serial marker and QEMU parser with exact parent-slot, missing-
  level, leaf-index, NXE and APIC-base evidence.
- No frame allocation/zeroing/release, PTE write, INVLPG execution, CR3/CR4
  write, MSR write, MMIO dereference, heap or permanent BSS.

**Acceptance — accepted by exact-commit CI Run `49631331514`**: 451 repository
Python regressions, Project Metadata, both Rustfmt workspaces, dependency
governance (86 packages, zero policy failures), Memory Core, Hosted Platform,
both Clippy jobs, Kernel Release, ELF/W^X, both ISO builds, resource reports and
all nine QEMU profiles passed. The marker appeared in all eight specialized
profiles and remained absent from Normal Boot. The QEMU parser verified exact
target/guard leaf indices, first missing parent and suffix count, full
paging/NXE state and APIC-base stability; `software_pte_writes=0` and
`tlb_invalidations=0`. Stack headroom remained 41,544 B; Production ELF stayed
bit-identical and permanent BSS did not grow.

### Commit A2.2.2-02b — construct the private APIC page-table suffix offline (current local candidate)

**Proposed subject**

```text
feat(apic): build audited UC mapping subtree offline
```

**Base**: accepted exact source commit
`4b30d24276947e436a1d7b9d401fa5fd74d9c7ef` (Run `49631331514`).

**Primary files**:
`src/arch/x86_64/interrupts/active_apic_transaction.rs`,
`src/arch/x86_64/buddy_page_table.rs`,
`src/boot/orchestrator/buddy_experiment.rs`, `scripts/test-qemu.sh`,
`tests/test_apic_active_transaction_plan.py`,
`docs/decisions/ADR-055-offline-apic-subtree-construction.md`,
`docs/STATUS.md`, `docs/ROADMAP.md`, `docs/WORK_BREAKDOWN_STRUCTURE.md`,
`docs/decisions/README.md`, `CHANGELOG.md`.

**Scope**

- Refresh the complete active-table inventory, HHDM NX audit, PAT and physical
  alias evidence after Buddy allocation. Capture full paging state and current
  IA32_APIC_BASE; require IF=0, BSP-only operation and NXE.
- Allocate exactly the missing table frames from the bounded 16-frame Buddy
  validation zone; retain every exact ownership token through construction and
  the complete audit.
- Verify each frame's identity HHDM translation and RW/Supervisor/NX
  permissions; reject duplicate/active-table aliases and require all 512
  entries in every frame to be zero before construction.
- Build the ordered private suffix (`L-1` down to level 1) using writes only
  through token-backed frame windows. Populate only exact-UC 4 KiB APIC leaves
  using the fresh PAT selector; never hardcode index 3.
- Audit all 512 entries of every new table, both guard slots and every unused
  entry. Re-run the complete active plan and require unchanged parent paths,
  PAT, APIC base and CPU paging state.
- Clear every offline frame before returning its token to Buddy, including
  after a failed build/audit. If cleanup itself fails, fail closed without
  releasing that token.
- Do not publish any active parent/leaf PTE, execute INVLPG, change CR3/CR4,
  write an MSR or dereference MMIO.

**Local validation**: 452 repository Python regressions, 10 focused APIC tests,
Python source compilation and `bash -n scripts/test-qemu.sh` passed. Rustfmt,
Cargo/rustc, Kernel build, ELF/W^X, ISO and QEMU are unavailable in the local
packaging environment. This candidate is **not accepted** until exact-commit
CI passes all gates, all nine QEMU profiles, the 32 KiB Stack reserve and
Production ELF/BSS constraints.

### Commit A2.2.2-02c — publish and verify the active-root APIC mappings

**Proposed subject**

```text
feat(apic): publish audited UC mappings in active root
```

**Scope**

- Re-capture CPU, PAT, APIC-base, active table inventory, target/guard path and
  complete APIC physical-alias evidence immediately before mutation.
- Rebuild fresh `page_count + 2` local INVLPG plans; do not reuse the 02a plan.
- Execute target-plus-guard invalidations before publication.
- Atomically publish only the first missing parent pointer or exact-zero target
  leaves, preserving A/D semantics and publishing a fully initialized subtree.
- Execute local invalidations again; verify every target translation is exact
  4 KiB UC, RW/Supervisor/NX and non-global; verify both guards remain unmapped.
- Re-inventory active tables and all aliases of newly linked table frames.
- Never dereference APIC virtual addresses or access APIC/IOAPIC registers.

**Acceptance**: exact-commit full CI; all nine QEMU profiles; mapping marker in
all eight specialized profiles and absent in Normal Boot; zero MMIO accesses;
minimum 32 KiB Stack headroom; Production ELF unchanged and no permanent BSS.

### Commit A2.2.3-01 — validate partial rollback, unmap and safe reclamation

**Proposed subject**

```text
test(apic): verify active mapping rollback and reclamation
```

**Scope**

- Inject failures after partial parent/leaf publication and after partial local
  invalidation.
- Restore only transaction-owned entries and preserve hardware A/D semantics.
- Revalidate IF, CR3, CR4, paging features, PAT and APIC-base state.
- Unmap target leaves, invalidate all target and guard pages, verify no target
  or guard translation remains, and perform a fresh complete alias audit.
- Detach only newly created empty intermediate tables; invalidate before
  returning their frames to the issuing Buddy manager.
- Prove exact Buddy ownership-token return and expected zone quiescence. If
  rollback is uncertain, fail-stop and retain possibly reachable frames.

**Acceptance**: deterministic fault-injection markers in all eight specialized
profiles; exact PTE/translation restoration; target and guard invalidations;
post-unmap zero-alias proof; no frame reclaimed while reachable; Buddy ownership
and Stack budgets pass.

**Non-goals for A.2.2.2/A.2.2.3**: no APIC/IOAPIC register access, volatile MMIO,
interrupt enablement, IRQ routing, timer, IPI, AP startup, SMP shootdown or
Production CR3 activation. Gate B retains its separate first-volatile-access
review.
