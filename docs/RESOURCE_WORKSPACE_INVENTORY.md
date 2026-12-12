# ZyrOS static resource workspace inventory

- **Status:** accepted 23-object static inventory; R-01D2A and R-01D3
  revalidated by exact-commit CI #243; R-01D4 feature split pending CI #244.
- **Latest accepted source:** `2e46d1aff65e8a6ae9b89e308859f51499923207`.
- **Latest accepted run:** GitHub Actions `48840697858`.
- **Original registry baseline:** CI #235
  (`47a99f74d80e5cbf7d418b902d67923e8789158e`).

## Scope

This inventory attributes significant static kernel BSS/data objects to their
owner, purpose, capacity, lifecycle, criticality and review priority. It is
generated from the exact release ELF symbol table and the curated registry in
`resource-workspaces.json`.

The report is intentionally read-only. It does not change Kernel behavior,
allocator capacity, page-table ownership, stack size or reclamation policy.

## Accepted static inventory — CI #243

CI #243 revalidated the curated 23-object registry after R-01D3 compacted
`BuddyFreeBlockSlot`.

| Metric | CI #243 value |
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

## Highest-priority review candidates

1. **Buddy free-block slots — 1 MiB.** 65,536 × 16-byte slots now account for
   1,048,576 bytes. The current 256 MiB QEMU topology requires 64,898 slots,
   leaving 638 slots (99.03% utilization). The capacity must not be reduced
   without worst-case bounds across different memory maps and a tested
   deterministic PMM fallback.
2. **Buddy page-table test pool and alias inventory — 136 KiB.** The #243
   default ELF still includes a 128 KiB one-shot integration backing pool and
   an 8 KiB alias-audit workspace. R-01D4 ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md))
   moves both behind `qemu-buddy-page-table-test`, retaining them in all eight
   specialized QEMU validation profiles while excluding them from the default
   build. This is a candidate until exact-commit CI #244 verifies both ELFs.
3. **Prepared and committed Buddy descriptors — 128 KiB combined.** CI #243
   requires 9,600 bytes for each buffer in the normal profile. Measure peak
   counts and prove any safe post-commit release point before changing them.
4. **BootInfo and reservation snapshots — approximately 66 KiB combined.**
   Measure actual memory-map, ACPI and reservation counts before considering
   smaller capacities.
5. **Bootstrap and IST stacks — 80 KiB combined.** Keep their current sizes
   until nested exception, rollback and worst-case boot paths have dedicated
   high-water evidence.

## Runtime observations remain partial

The symbol table reports reserved static capacity, not how many entries are
occupied. R-01C and R-01D2A add read-only observations where existing
diagnostics already expose counts or preflight requirements. They still do not
provide complete temporal peak occupancy. R-01D1 reports Bootstrap Stack
high-water evidence across all nine profiles. Remaining measurements include:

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
