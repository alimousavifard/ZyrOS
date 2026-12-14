# ADR-043: Read-Only PAT Discovery and Audited Detached UC MMIO Mappings

- **Status:** Accepted for read-only PAT discovery and detached UC MMIO mapping by exact-commit CI Run `49213185875` (`ae285068c3d1fa332235ec52b9c89e31d2761151`). Real-device access and live active-root alias integration remain out of scope.
- **Date:** 2026-12-14
- **WBS:** `ZYR.02.01.01.004` (legacy milestone `B2.0C`)
- **Related:** ADR-024, ADR-034, ADR-038, ADR-042, ENGINEERING_STANDARDS.md

## Context

The accepted ACPI MADT/FADT snapshots identify interrupt-controller and timer
resources, but safe device access also requires correct x86 cache attributes.
The current page-table builder deliberately rejects MMIO through its ordinary
borrowed-RAM mapping API and does not preserve PWT/PCD/PAT selectors. Treating
a device page as ordinary WB RAM or creating a cache-inconsistent alias can
produce undefined device behavior.

ZyrOS needs a narrow, auditable path that discovers the active PAT layout,
selects an exact UC entry, inventories existing aliases, and constructs a
non-executable supervisor mapping without prematurely activating a candidate
CR3 or touching device registers.

## Decision

Separate the PAT and MMIO responsibilities as follows:

- `arch::x86_64::cpu` reports CPUID.01H:EDX[16] as the PAT capability.
- `arch::x86_64::pat` reads IA32_PAT (MSR `0x277`) only after the feature check,
  decodes all eight entries, preserves reserved encodings as non-selectable,
  and selects an exact UC entry. It never writes IA32_PAT.
- `PageTableInspector` reports the decoded PAT selector for 4 KiB and large
  leaves. For 4 KiB leaves PAT is bit 7; for 2 MiB/1 GiB leaves PAT is bit 12.
- `PatSnapshot::audit_mmio_page_aliases` accepts only a complete active-root
  alias inventory for the requested 4 KiB physical page. Existing overlapping
  aliases must already resolve to exact UC and must be supervisor-only and NX.
  A non-UC, executable, user-accessible, malformed or incomplete inventory
  fails closed.
- The returned `MmioAliasAudit` is bound to the exact physical page and raw
  PAT snapshot. A different physical page or PAT layout cannot reuse it.
- `DetachedPageTable::map_mmio_4k` accepts only a non-executable 4 KiB mapping
  with the matching PAT snapshot and alias-audit token. It encodes PWT/PCD/PAT
  in the leaf, retains the mapping inside a detached hierarchy, and does not
  activate CR3 or invalidate active TLBs.
- The ordinary borrowed-RAM mapping APIs remain explicitly prohibited for
  MMIO and device memory.

## Explicit non-goals

This increment does not write IA32_PAT, change MTRRs, map or access real device
registers, activate a candidate CR3, perform TLB invalidation, change HHDM
mappings, enable APIC/IOAPIC, mask PIC/LINT, enable interrupts, read hardware
timers, start APs, or authorize Production CR3 activation.

The QEMU Buddy page-table experiment uses a feature-gated synthetic audit token
only to verify detached PTE encoding and map/translate/unmap behavior. Its
candidate root is never activated and the synthetic device physical address is
never dereferenced. This fixture is not an alias-safety proof and cannot
authorize a production mapping.

## Consequences

### Positive

- PAT selection is based on the actual processor layout rather than assuming a
  fixed UC index.
- Reserved PAT encodings are visible but never selected.
- Existing cache aliases are checked before an MMIO audit token is issued.
- PAT selectors are visible in both active and detached page-table inspection.
- MMIO mapping is distinct from ordinary RAM mapping and remains detached.
- The QEMU validation path verifies that PAT bits survive translation and
  unmapping without touching device hardware.

### Costs and risks

- The current API supports only 4 KiB MMIO leaves.
- The caller must prove the physical range is a reserved device resource and
  supply a complete alias inventory from the active root.
- A conflicting WB/WT/WC/UC- alias blocks the mapping; this increment does not
  mutate existing HHDM aliases to resolve the conflict.
- The current synthetic QEMU fixture validates PTE construction only. It does
  not exercise a live active-root alias inventory. A future real-device
  activation stage must add a physical-resource registry, live alias inventory,
  cache-type reconciliation, active-root transaction and rollback/TLB protocol.
- `PageTableInspector::collect_physical_aliases` fails with
  `PhysicalAliasStorageFull` when its fixed output storage cannot hold every
  alias. A caller must treat this as an incomplete inventory and must never
  pass a truncated prefix to `audit_mmio_page_aliases`.
- No minimum-RAM or hardware-compatibility claim follows from this work.

## Acceptance criteria

1. CPUID PAT feature detection is tested and logged.
2. IA32_PAT is read only after CPUID.PAT is confirmed; no WRMSR is introduced.
3. All eight PAT entries decode correctly, including reserved values and
   non-default layouts; no exact UC entry means no MMIO token.
4. PWT/PCD/PAT selectors round-trip for 4 KiB and large leaves.
5. Active and detached inspectors expose the correct PAT index; bit 7 in a
   4 KiB leaf is treated as PAT, not PS.
6. Alias auditing rejects non-UC, executable, user-accessible, malformed and
   incomplete records, and binds the token to the physical page and PAT value.
7. Detached MMIO mapping is 4 KiB, supervisor-only, NX, exact-UC and cannot be
   called through ordinary-RAM mapping APIs.
8. QEMU-only integration verifies map, translation, PAT selector retention,
   unmap and empty-workspace restoration without activating CR3 or dereferencing
   the synthetic device address.
9. Existing nine QEMU profiles, ELF/W^X, resource inventory, Stack headroom and
   exact-commit CI pass. Production CR3 remains NO-GO.

## References

- Intel 64 and IA-32 Architectures Software Developer's Manual, paging,
  PAT, IA32_PAT MSR and memory-type aliasing sections.
- AMD64 Architecture Programmer's Manual, system programming and PAT.
- ACPI Specification 6.6 for firmware-discovered device resource context.
- ISO/IEC/IEEE 42010:2022 for architecture decision traceability.


## Exact-commit acceptance — CI Run `49213185875`

- Accepted source commit: `ae285068c3d1fa332235ec52b9c89e31d2761151`.
- 378 Python repository regressions passed; Host Memory Core passed 89 tests
  plus one compile-fail documentation test; QEMU telemetry Memory Core passed
  90 plus one compile-fail documentation test; Hosted Platform passed 33 tests.
- Dependency governance inspected 86 packages with zero policy failures.
  Both Rustfmt workspaces, both Clippy jobs, Kernel Release, ELF/W^X, resource
  inventory and ISO passed.
- All nine QEMU profiles passed. PAT policy contract passed 9/9; the detached
  UC MMIO round-trip passed 8/8 applicable specialized profiles.
- Normal QEMU captured PAT value `0x0000010500070406` and selected exact-UC
  index 3. The synthetic MMIO test verified PAT selector retention, mapping
  permissions, translation, unmapping and empty-workspace restoration.
- The QEMU fixture deliberately does not authorize or perform live device
  access. Production CR3, APIC/IOAPIC activation, interrupt enablement and
  real MMIO access remain NO-GO.
