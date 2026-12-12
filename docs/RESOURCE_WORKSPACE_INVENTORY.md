# ZyrOS static resource workspace inventory

- **Status:** accepted production/validation inventory split; R-01D4 accepted
  by exact-commit CI #245.
- **Latest accepted source:** `7105d702bce882df36d9ffe6b4a3526e351ce9d2`.
- **Latest accepted run:** GitHub Actions `48979417619`.
- **Original registry baseline:** CI #235
  (`47a99f74d80e5cbf7d418b902d67923e8789158e`).

## Scope

This inventory attributes significant static kernel BSS/data objects to their
owner, purpose, capacity, lifecycle, criticality and review priority. It is
generated from the exact release ELF symbol table and the curated registry in
`resource-workspaces.json`.

The report is intentionally read-only. It does not change Kernel behavior,
allocator capacity, page-table ownership, stack size or reclamation policy.

## Accepted static inventories — CI #245

CI #245 measured separate default production and QEMU validation inventories
after R-01D4 isolated the Buddy page-table experiment. The validation image
retains the 23-object registry; the default production image has 21 objects.

| Metric | Validation ELF, CI #245 |
|---|---:|
| Registered static objects | 23 |
| Tracked symbol bytes | 1,556,136 |
| Allocator metadata category | 1,228,304 bytes |
| Boot-validation category | 139,264 bytes |
| Architecture core category | 94,320 bytes |
| Boot metadata category | 94,248 bytes |
| Named BSS symbol bytes | 1,556,038 |
| Initialized-data symbol bytes | 112 |
| Allocated NOBITS sections | 1,609,728 bytes |
| NOBITS not covered by named BSS symbols | 53,690 bytes |
| Named BSS symbol coverage | 96.66% |
| Registered symbol overlap | 0 bytes |

These figures are separate views and must not be added to ELF PT_LOAD or
section totals. Named-symbol capacity is not live occupancy.

The default production inventory contains 21 registered objects and
1,416,872 tracked symbol bytes, with 1,421,312 allocated NOBITS bytes. The
validation inventory adds the 128 KiB Buddy test pool and 8 KiB alias inventory
for 23 objects and 1,556,136 tracked symbol bytes. The actual NOBITS difference
is 184 KiB; it is not assumed to equal the named 136 KiB workspace sum.

## Highest-priority review candidates

1. **Buddy free-block slots — 1 MiB.** 65,536 × 16-byte slots now account for
   1,048,576 bytes. The CI #245 normal 256 MiB QEMU profile requires 64,952
   slots, leaving 584 slots (99.11% utilization). The capacity must not be reduced
   without worst-case bounds across different memory maps and a tested
   deterministic PMM fallback.
2. **Buddy page-table test pool and alias inventory — 136 KiB.** R-01D4
   ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md)) was
   accepted by CI #245. Both objects are absent from the default production
   ELF and retained in all eight specialized QEMU validation profiles.
3. **Prepared and committed Buddy descriptors — 128 KiB combined.** CI #245
   measures the current per-profile requirement from the exact allocator type
   sizes; QEMU-only telemetry increases validation descriptor requirements.
   Measure peak counts and prove any safe post-commit release point before
   changing them.
4. **BootInfo and reservation snapshots — approximately 66 KiB combined.**
   Measure actual memory-map, ACPI and reservation counts before considering
   smaller capacities.
5. **Bootstrap and IST stacks — 80 KiB combined.** Keep their current sizes
   until nested exception, rollback and worst-case boot paths have dedicated
   high-water evidence.

## Runtime observations remain partial

The symbol table reports reserved static capacity, not how many entries are
occupied. R-01C and R-01D2A add observations where existing diagnostics expose
counts or preflight requirements. R-01D5 adds a separate QEMU-only temporal
PMM/Buddy high-water report; its exact-commit acceptance is pending. R-01D1
reports Bootstrap Stack high-water evidence across all nine profiles.
Remaining measurements include:

- Buddy free-block metadata occupancy and peak fragmentation beyond the
  current source-derived slot requirement;
- PMM free, restored and fallback workspace high-water across normal and
  capacity-fallback profiles;
- reservation, critical mapping/page and page-table token high-water across
  all profiles;
- stack high-water under nested exception, interrupt and rollback paths beyond
  the current nine QEMU profiles;
- unique reservation-byte union where a safe, allocation-free audit can be
  added.

Counters must not allocate, introduce unbounded logging, or change ownership
semantics. Where occupancy cannot be observed safely, it remains `unknown`.

See [RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md](RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md)
for the R-01C physical-memory baseline and reconciliation equations.

The cross-profile report is
[RESOURCE_CROSS_PROFILE_WORKSPACES.md](RESOURCE_CROSS_PROFILE_WORKSPACES.md).
It aggregates existing diagnostics from all nine QEMU profiles and keeps
reservation snapshots, source-derived Buddy requirements, preflight descriptor
bytes, candidate-token counts and quiescent PMM snapshots semantically
separate. It does not add Kernel counters or turn these observations into
temporal high-water claims.

## CI enforcement

`scripts/resource_workspace_inventory.py`:

- matches every selected registry entry to exactly one sized BSS/data symbol;
- checks capacity × element size against the linked symbol size;
- rejects overlapping registered symbol ranges;
- rejects unregistered BSS/data symbols at or above 4 KiB;
- supports `required_features` entries and a repeatable `--feature` selector;
- emits JSON and Markdown into the selected resource-footprint directory.

R-01D4 produces separate inventories:
- default production-configuration ELF: validation-only entries are excluded
  and their symbols must be absent;
- QEMU validation ELF: the feature is enabled and both validation objects are
  required and size/alignment checked.

This is an accounting guardrail, not a minimum-RAM claim or a memory-pressure
test.
