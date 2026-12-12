# ADR-040: Isolate Buddy page-table validation workspaces from the default kernel

- **Status:** Accepted — exact-commit CI #245.
- **Decision date:** 2026-12-12
- **Baseline:** CI #243, source `2e46d1aff65e8a6ae9b89e308859f51499923207`,
  GitHub Actions run `48840697858`.
- **Accepted source:** `7105d702bce882df36d9ffe6b4a3526e351ce9d2`.
- **Acceptance:** GitHub Actions run `48979417619` / CI #245 succeeded in
  1m 29s and passed all nine QEMU profiles.
- **Related:** ADR-022, ADR-023, ADR-024, ADR-025, ADR-026, ADR-039.

## Context

The CI #243 static workspace inventory still includes two one-shot
Buddy-backed page-table validation objects in the default Kernel ELF:

- `BUDDY_PAGE_TABLE_TEST_MEMORY`: 131,072 bytes (128 KiB), 64 KiB aligned.
- `BUDDY_PHYSICAL_ALIAS_STORAGE`: 8,192 bytes (8 KiB).

Together they reserve 139,264 bytes (136 KiB) before accounting for the
experiment's code and alignment effects. The orchestrator invokes the
experiment during the ordinary default boot sequence even though the pool is
reserved exclusively for the experiment and is not part of the normal PMM
allocatable inventory.

The experiment is valuable and must remain in CI. It exercises a real
Buddy-backed detached page-table lifecycle, audits aliases for its reserved
16-frame test zone, performs the scoped HHDM NX transaction, and supports
rollback fault injection. Its HHDM mutation is limited to the experiment's
own reserved test-zone pages; it is not a global HHDM W^X remediation.

## Decision

Introduce the explicit Cargo feature `qemu-buddy-page-table-test`.

- Gate the `arch::x86_64::buddy_page_table` module and its orchestrator call
  behind this feature.
- Leave the default feature set empty. The default kernel build and normal
  bootable ISO must not compile or reserve the one-shot experiment workspaces.
- Make all eight specialized QEMU test features depend on
  `qemu-buddy-page-table-test`. These profiles continue to run the complete
  experiment, including HHDM NX commit and the dedicated rollback probe where
  applicable.
- Keep the normal QEMU profile as the default, non-validation build. It must
  prove that the experiment markers, alias records and validation-only stack
  checkpoints are absent.
- Make the ELF audit distinguish a default ELF (test pool absent) from a
  validation ELF (test pool present and 64 KiB aligned).
- Mark the two static workspace registry entries as requiring the validation
  feature. Produce separate production and validation ELF/workspace inventory
  artifacts.
- Keep cross-profile runtime accounting explicit: the normal profile must omit
  the validation-only alias inventory, while each specialized validation
  profile must report and reconcile it.

## Expected resource effect

The default build omits the 136 KiB of named static test workspaces (128 KiB
backing pool plus 8 KiB alias inventory) and the experiment's linked code. CI
#245 measured the actual `.bss`, NOBITS, PT_LOAD and ELF-file deltas rather than
assuming they equal the named symbol sum. The validation build retains both
objects with their exact registered sizes and alignment.

This decision does not change the 65,536 Buddy free-block slots, Buddy bitmap,
descriptor capacities, PMM fallback storage, allocator algorithms or physical
ownership rules. The additional PMM frames, if confirmed by the new ELF
inventory, must still fit every source-derived Buddy metadata requirement
without truncation.

## Safety constraints

- No Buddy allocator, PMM handoff, split/merge, frame ownership or reclamation
  behavior changes.
- No normal-boot path may reference the validation module or its static
  workspaces when the feature is disabled.
- The full validation experiment remains mandatory in all eight specialized
  QEMU profiles; HHDM NX rollback remains mandatory in its dedicated profile.
- Validation profiles must fail CI if the feature is not compiled or any
  expected alias/NX/stack checkpoint is missing.
- The normal profile must fail CI if any validation-only marker or static
  symbol appears.
- No capacity truncation, weaker corruption detection, or altered fallback.
- No claim of global HHDM W^X remediation, production CR3 activation, SMP
  readiness, or stable OS release.

## Acceptance evidence — CI #245

The exact accepted commit produced the following separate inventories:

| Metric | Default production ELF | QEMU validation ELF |
|---|---:|---:|
| ELF file | 444,920 bytes | 548,736 bytes |
| PT_LOAD memory union | 1,803,327 bytes | 1,998,431 bytes |
| Allocated NOBITS | 1,421,312 bytes | 1,609,728 bytes |
| Registered static objects | 21 | 23 |
| Tracked static symbol bytes | 1,416,872 bytes | 1,556,136 bytes |

The default image excludes 136 KiB of named validation workspaces. Its NOBITS
section is 184 KiB smaller than the validation image; the additional 48 KiB
beyond the named 136 KiB is linker/alignment/unlabelled storage and is not
claimed as independently reclaimable. The normal profile and all eight
specialized profiles passed, preserving the full experiment in validation.

## Acceptance criteria for CI #245

1. Default ELF contains neither `BUDDY_PAGE_TABLE_TEST_MEMORY` nor
   `BUDDY_PHYSICAL_ALIAS_STORAGE`; production static inventory excludes both.
2. Validation ELF contains both symbols at their registered sizes, with the
   test pool 64 KiB aligned; validation inventory includes both objects.
3. All eight specialized QEMU profiles execute the complete Buddy page-table
   experiment. The HHDM NX rollback profile verifies the full rollback.
4. The normal QEMU profile boots and passes without experiment markers,
   alias diagnostics or validation-only stack checkpoints.
5. Stack high-water and physical-memory collectors accept the split profiles
   without fabricating zero occupancy for an absent workspace.
6. PMM/Buddy frame reconciliation, all four capacity fallbacks and the
   65,536-slot capacity remain unchanged.
7. Strict Rustfmt, all Python regressions, both Cargo workspaces, both Clippy
   jobs, dependency/license checks, both ELF inventories, ISO creation and all
   nine QEMU profiles pass on the exact pushed commit. All seven criteria were
   satisfied by CI #245.

No production CR3 activation or further workspace-capacity reduction is
authorized by this ADR.
